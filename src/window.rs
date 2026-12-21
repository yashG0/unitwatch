/* window.rs
 *
 * Copyright 2026 Yash Gaurkar
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU General Public License for more details.
 *
 * You should have received a copy of the GNU General Public License
 * along with this program.  If not, see <https://www.gnu.org/licenses/>.
 *
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use unitwatch_core::{
    fetch_recent_journal, inspect_unit, is_critical_unit, kill_shared_child, list_units,
    matches_journal_filter, run_unit_action, stream_journal_follow, JournalEntry, LogSeverity,
    SharedChild, SystemdUnitEntry, UnitAction, UnitCategory, UnitGroupBucket, UnitScope,
};

const MAX_JOURNAL_ENTRIES: usize = 5_000;

const ACCENT_PILL_CSS: &str = r#"
.unit-pill {
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 0.78em;
    font-weight: 700;
}
.unit-pill-error {
    background-color: color-mix(in srgb, @error_bg_color 18%, transparent);
    color: @error_color;
}
.follow-active {
    background-color: @accent_bg_color;
    color: @accent_fg_color;
}
.protected-note {
    color: @warning_color;
}
.theme-selector {
    margin: 6px 12px 4px;
}
.theme-selector-btn {
    min-width: 38px;
    min-height: 38px;
    padding: 0;
    border-radius: 999px;
}
.theme-selector-btn:checked {
    background-color: @accent_bg_color;
    color: @accent_fg_color;
}
"#;

#[derive(Clone, PartialEq, Eq)]
struct ActiveLogFilter {
    min_severity: Option<LogSeverity>,
    query: String,
}

fn install_accent_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(ACCENT_PILL_CSS);
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn format_timestamp_hms(realtime_usec: Option<u64>) -> String {
    let Some(usec) = realtime_usec else {
        return "--:--:--".to_string();
    };
    let secs = (usec / 1_000_000) as i64;
    glib::DateTime::from_unix_local(secs)
        .ok()
        .and_then(|dt| dt.format("%H:%M:%S").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "--:--:--".to_string())
}

fn format_journal_line(entry: &JournalEntry) -> String {
    let ts = format_timestamp_hms(entry.realtime_usec);
    let sev = match entry.severity {
        LogSeverity::Error => "ERR ",
        LogSeverity::Warning => "WARN",
        LogSeverity::Notice => "NOT ",
        LogSeverity::Info => "INFO",
        LogSeverity::Debug => "DBG ",
    };
    let pid_str = entry.pid.map(|p| format!("[{p}]")).unwrap_or_default();
    let comm_str = entry
        .comm
        .as_deref()
        .map(|c| format!(" {c}"))
        .unwrap_or_default();
    format!("{ts} [{sev}]{pid_str}{comm_str}: {}", entry.message)
}

fn format_dbus_transient_title(unit_name: &str) -> Option<String> {
    let rest = unit_name.strip_prefix("dbus-:")?;
    let after_bus_id = match rest.split_once('-') {
        Some((prefix, tail)) if prefix.contains('.') && !tail.is_empty() => tail,
        _ => rest,
    };
    let readable = after_bus_id
        .strip_suffix(".service")
        .unwrap_or(after_bus_id);
    if readable.is_empty() {
        None
    } else {
        Some(readable.to_string())
    }
}

fn format_journal_error_message(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let is_permission = lower.contains("permission denied")
        || lower.contains("insufficient permissions")
        || lower.contains("not in the systemd-journal")
        || lower.contains("not allowed");
    if is_permission {
        format!(
            "Permission denied while reading journal logs. Add your user to the 'systemd-journal' group (or run with sufficient permissions) to view these logs.\n\nDetails: {raw}"
        )
    } else {
        format!("Failed to read journal logs: {raw}")
    }
}

fn build_theme_selector() -> gtk::Box {
    let container = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk::Align::Center)
        .css_classes(["theme-selector"])
        .build();

    let system_btn = gtk::ToggleButton::builder()
        .icon_name("preferences-desktop-appearance-symbolic")
        .tooltip_text("Follow System")
        .action_name("app.color-scheme")
        .action_target(&"system".to_variant())
        .css_classes(["theme-selector-btn"])
        .build();

    let light_btn = gtk::ToggleButton::builder()
        .icon_name("display-brightness-symbolic")
        .tooltip_text("Light")
        .action_name("app.color-scheme")
        .action_target(&"light".to_variant())
        .css_classes(["theme-selector-btn"])
        .build();

    let dark_btn = gtk::ToggleButton::builder()
        .icon_name("weather-clear-night-symbolic")
        .tooltip_text("Dark")
        .action_name("app.color-scheme")
        .action_target(&"dark".to_variant())
        .css_classes(["theme-selector-btn"])
        .build();

    container.append(&system_btn);
    container.append(&light_btn);
    container.append(&dark_btn);
    container
}

fn push_bounded_entry(ring: &mut VecDeque<JournalEntry>, entry: JournalEntry) {
    if ring.len() >= MAX_JOURNAL_ENTRIES {
        ring.pop_front();
    }
    ring.push_back(entry);
}

mod imp {
    use super::*;

    #[derive(gtk::CompositeTemplate)]
    #[template(resource = "/me/yashgaurkar/UnitWatch/window.ui")]
    pub struct UnitwatchWindow {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub scope_user_btn: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub scope_system_btn: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub refresh_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub unit_search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub kind_services_btn: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub kind_all_btn: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub category_dropdown: TemplateChild<gtk::DropDown>,
        #[template_child]
        pub failed_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub active_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub inactive_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub transient_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub transient_expander: TemplateChild<adw::ExpanderRow>,
        #[template_child]
        pub primary_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub inspector_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub inspector_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub meta_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub state_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub description_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub main_pid_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub memory_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub cpu_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub unit_file_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub copy_unit_file_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub cgroup_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub copy_cgroup_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub start_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub stop_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub restart_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub reload_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub protected_note_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub log_follow_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub severity_dropdown: TemplateChild<gtk::DropDown>,
        #[template_child]
        pub log_search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub log_clear_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub log_view: TemplateChild<gtk::TextView>,

        pub units: RefCell<Vec<SystemdUnitEntry>>,
        pub failed_rows: RefCell<Vec<adw::ActionRow>>,
        pub active_rows: RefCell<Vec<adw::ActionRow>>,
        pub inactive_rows: RefCell<Vec<adw::ActionRow>>,
        pub transient_rows: RefCell<Vec<adw::ActionRow>>,
        pub selected_unit: RefCell<Option<String>>,
        pub selected_state: RefCell<Option<String>>,
        pub selected_can_reload: Cell<bool>,
        pub action_in_progress: Cell<bool>,
        pub selection_seq: Cell<u64>,
        pub entries: RefCell<VecDeque<JournalEntry>>,
        pub log_error: RefCell<Option<String>>,
        pub pending_entries: Arc<Mutex<Vec<JournalEntry>>>,
        pub follow_stop_flag: RefCell<Option<Arc<AtomicBool>>>,
        pub follow_child: SharedChild,
        pub rendered_filter: RefCell<Option<ActiveLogFilter>>,
        pub drain_timer: RefCell<Option<glib::SourceId>>,
    }

    impl Default for UnitwatchWindow {
        fn default() -> Self {
            Self {
                toast_overlay: TemplateChild::default(),
                scope_user_btn: TemplateChild::default(),
                scope_system_btn: TemplateChild::default(),
                refresh_button: TemplateChild::default(),
                unit_search_entry: TemplateChild::default(),
                kind_services_btn: TemplateChild::default(),
                kind_all_btn: TemplateChild::default(),
                category_dropdown: TemplateChild::default(),
                failed_group: TemplateChild::default(),
                active_group: TemplateChild::default(),
                inactive_group: TemplateChild::default(),
                transient_group: TemplateChild::default(),
                transient_expander: TemplateChild::default(),
                primary_menu_button: TemplateChild::default(),
                inspector_title: TemplateChild::default(),
                inspector_stack: TemplateChild::default(),
                meta_group: TemplateChild::default(),
                state_row: TemplateChild::default(),
                description_row: TemplateChild::default(),
                main_pid_row: TemplateChild::default(),
                memory_row: TemplateChild::default(),
                cpu_row: TemplateChild::default(),
                unit_file_row: TemplateChild::default(),
                copy_unit_file_button: TemplateChild::default(),
                cgroup_row: TemplateChild::default(),
                copy_cgroup_button: TemplateChild::default(),
                start_button: TemplateChild::default(),
                stop_button: TemplateChild::default(),
                restart_button: TemplateChild::default(),
                reload_button: TemplateChild::default(),
                protected_note_box: TemplateChild::default(),
                log_follow_toggle: TemplateChild::default(),
                severity_dropdown: TemplateChild::default(),
                log_search_entry: TemplateChild::default(),
                log_clear_button: TemplateChild::default(),
                log_view: TemplateChild::default(),
                units: RefCell::new(Vec::new()),
                failed_rows: RefCell::new(Vec::new()),
                active_rows: RefCell::new(Vec::new()),
                inactive_rows: RefCell::new(Vec::new()),
                transient_rows: RefCell::new(Vec::new()),
                selected_unit: RefCell::new(None),
                selected_state: RefCell::new(None),
                selected_can_reload: Cell::new(false),
                action_in_progress: Cell::new(false),
                selection_seq: Cell::new(0),
                entries: RefCell::new(VecDeque::new()),
                log_error: RefCell::new(None),
                pending_entries: Arc::new(Mutex::new(Vec::new())),
                follow_stop_flag: RefCell::new(None),
                follow_child: Arc::new(Mutex::new(None)),
                rendered_filter: RefCell::new(None),
                drain_timer: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for UnitwatchWindow {
        const NAME: &'static str = "UnitwatchWindow";
        type Type = super::UnitwatchWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for UnitwatchWindow {
        fn constructed(&self) {
            self.parent_constructed();
            install_accent_css();
            let obj = self.obj();
            self.inspector_stack.set_visible_child_name("empty");
            if let Some(popover) = self
                .primary_menu_button
                .popover()
                .and_then(|p| p.downcast::<gtk::PopoverMenu>().ok())
            {
                popover.add_child(&build_theme_selector(), "theme");
                let btn_weak = self.primary_menu_button.downgrade();
                popover.connect_visible_notify(move |pop| {
                    if let Some(btn) = btn_weak.upgrade() {
                        if pop.is_visible() {
                            btn.set_tooltip_text(None);
                        } else {
                            btn.set_tooltip_text(Some("Main Menu"));
                        }
                    }
                });
            }
            obj.sync_action_buttons(None, UnitScope::User);

            let categories = gtk::StringList::new(&[
                "All Categories",
                "Session & Desktop",
                "System & Daemons",
                "Services",
                "Sockets & Timers",
                "Storage & Devices",
                "Other Units",
            ]);
            self.category_dropdown.set_model(Some(&categories));
            self.category_dropdown.set_selected(0);

            let severities = gtk::StringList::new(&[
                "All Severities",
                "Error Only",
                "Warning and Above",
                "Notice and Above",
                "Info and Above",
            ]);
            self.severity_dropdown.set_model(Some(&severities));
            self.severity_dropdown.set_selected(0);

            self.refresh_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.reload_units();
                }
            ));

            for btn in [&*self.scope_user_btn, &*self.scope_system_btn] {
                btn.connect_toggled(glib::clone!(
                    #[weak]
                    obj,
                    move |b| {
                        if b.is_active() {
                            obj.stop_following();
                            obj.imp().log_follow_toggle.set_active(false);
                            *obj.imp().selected_unit.borrow_mut() = None;
                            *obj.imp().selected_state.borrow_mut() = None;
                            obj.imp().selected_can_reload.set(false);
                            obj.imp().action_in_progress.set(false);
                            obj.imp()
                                .selection_seq
                                .set(obj.imp().selection_seq.get() + 1);
                            obj.imp().inspector_stack.set_visible_child_name("empty");
                            obj.imp().inspector_title.set_title("UnitWatch");
                            obj.imp().inspector_title.set_subtitle("");
                            obj.sync_action_buttons(None, obj.current_scope());
                            obj.reload_units();
                        }
                    }
                ));
            }

            self.unit_search_entry.connect_search_changed(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.render_unit_groups();
                }
            ));

            for btn in [&*self.kind_services_btn, &*self.kind_all_btn] {
                btn.connect_toggled(glib::clone!(
                    #[weak]
                    obj,
                    move |b| {
                        if b.is_active() {
                            obj.render_unit_groups();
                        }
                    }
                ));
            }

            self.category_dropdown.connect_selected_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.render_unit_groups();
                }
            ));

            self.start_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.trigger_unit_action(UnitAction::Start);
                }
            ));

            self.stop_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.trigger_unit_action(UnitAction::Stop);
                }
            ));

            self.restart_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.trigger_unit_action(UnitAction::Restart);
                }
            ));

            self.reload_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.trigger_unit_action(UnitAction::Reload);
                }
            ));

            self.log_follow_toggle.connect_toggled(glib::clone!(
                #[weak]
                obj,
                move |btn| {
                    if btn.is_active() {
                        btn.add_css_class("follow-active");
                        obj.start_following();
                    } else {
                        btn.remove_css_class("follow-active");
                        obj.stop_following();
                    }
                }
            ));

            self.severity_dropdown.connect_selected_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    *obj.imp().rendered_filter.borrow_mut() = None;
                    obj.render_filtered_logs(false);
                }
            ));

            self.log_search_entry.connect_search_changed(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    *obj.imp().rendered_filter.borrow_mut() = None;
                    obj.render_filtered_logs(false);
                }
            ));

            self.copy_unit_file_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    if let Some(text) = obj.imp().unit_file_row.subtitle() {
                        obj.copy_to_clipboard(&text, "Copied unit file path");
                    }
                }
            ));

            self.copy_cgroup_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    if let Some(text) = obj.imp().cgroup_row.subtitle() {
                        obj.copy_to_clipboard(&text, "Copied cgroup path");
                    }
                }
            ));

            self.log_clear_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.imp().entries.borrow_mut().clear();
                    *obj.imp().log_error.borrow_mut() = None;
                    if let Ok(mut queue) = obj.imp().pending_entries.lock() {
                        queue.clear();
                    }
                    *obj.imp().rendered_filter.borrow_mut() = None;
                    obj.render_filtered_logs(false);
                }
            ));

            obj.start_drain_timer();
            obj.reload_units();
        }

        fn dispose(&self) {
            if let Some(flag) = self.follow_stop_flag.borrow_mut().take() {
                flag.store(true, Ordering::Relaxed);
            }
            kill_shared_child(&self.follow_child);
            if let Some(source_id) = self.drain_timer.borrow_mut().take() {
                source_id.remove();
            }
        }
    }

    impl WidgetImpl for UnitwatchWindow {}
    impl WindowImpl for UnitwatchWindow {}
    impl ApplicationWindowImpl for UnitwatchWindow {}
    impl AdwApplicationWindowImpl for UnitwatchWindow {}
}

glib::wrapper! {
    pub struct UnitwatchWindow(ObjectSubclass<imp::UnitwatchWindow>)
        @extends gtk::Widget, gtk::Window, gtk::ApplicationWindow, adw::ApplicationWindow,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl UnitwatchWindow {
    pub fn new<P: IsA<gtk::Application>>(application: &P) -> Self {
        glib::Object::builder()
            .property("application", application)
            .build()
    }

    fn current_scope(&self) -> UnitScope {
        if self.imp().scope_system_btn.is_active() {
            UnitScope::System
        } else {
            UnitScope::User
        }
    }

    fn selected_category(&self) -> Option<UnitCategory> {
        match self.imp().category_dropdown.selected() {
            1 => Some(UnitCategory::SessionDesktop),
            2 => Some(UnitCategory::SystemDaemons),
            3 => Some(UnitCategory::Services),
            4 => Some(UnitCategory::SocketsTimers),
            5 => Some(UnitCategory::StorageDevices),
            6 => Some(UnitCategory::OtherUnits),
            _ => None,
        }
    }

    fn active_log_filter(&self) -> ActiveLogFilter {
        let min_severity = match self.imp().severity_dropdown.selected() {
            1 => Some(LogSeverity::Error),
            2 => Some(LogSeverity::Warning),
            3 => Some(LogSeverity::Notice),
            4 => Some(LogSeverity::Info),
            _ => None,
        };
        ActiveLogFilter {
            min_severity,
            query: self.imp().log_search_entry.text().to_string(),
        }
    }

    fn sync_action_buttons(&self, unit_name: Option<&str>, scope: UnitScope) {
        let imp = self.imp();
        let Some(name) = unit_name else {
            imp.start_button.set_visible(false);
            imp.stop_button.set_visible(false);
            imp.restart_button.set_visible(false);
            imp.reload_button.set_visible(false);
            imp.start_button.set_sensitive(false);
            imp.stop_button.set_sensitive(false);
            imp.restart_button.set_sensitive(false);
            imp.reload_button.set_sensitive(false);
            imp.protected_note_box.set_visible(false);
            return;
        };

        let active_state = imp
            .selected_state
            .borrow()
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_active = matches!(
            active_state.as_str(),
            "active" | "reloading" | "deactivating"
        );
        let is_transitioning = matches!(
            active_state.as_str(),
            "activating" | "deactivating" | "reloading"
        );
        let busy = imp.action_in_progress.get() || is_transitioning;
        let critical = is_critical_unit(name, scope);

        if is_active {
            imp.start_button.set_visible(false);
            imp.start_button.set_sensitive(false);
            imp.stop_button.set_visible(true);
            imp.restart_button.set_visible(true);
            imp.stop_button.set_sensitive(!busy && !critical);
            imp.restart_button.set_sensitive(!busy && !critical);
            let show_reload = imp.selected_can_reload.get();
            imp.reload_button.set_visible(show_reload);
            imp.reload_button.set_sensitive(show_reload && !busy);
        } else {
            imp.start_button.set_visible(true);
            imp.start_button.set_sensitive(!busy);
            imp.stop_button.set_visible(false);
            imp.restart_button.set_visible(false);
            imp.reload_button.set_visible(false);
            imp.stop_button.set_sensitive(false);
            imp.restart_button.set_sensitive(false);
            imp.reload_button.set_sensitive(false);
        }

        let guard_tooltip = if critical {
            Some("Protected critical unit")
        } else {
            None
        };
        imp.stop_button.set_tooltip_text(guard_tooltip);
        imp.restart_button.set_tooltip_text(guard_tooltip);
        imp.protected_note_box.set_visible(critical);
    }

    fn trigger_unit_action(&self, action: UnitAction) {
        let Some(unit_name) = self.imp().selected_unit.borrow().clone() else {
            return;
        };
        let scope = self.current_scope();

        if action.is_destructive() && is_critical_unit(&unit_name, scope) {
            self.imp().toast_overlay.add_toast(adw::Toast::new(&format!(
                "Refusing to {} critical unit '{unit_name}'",
                action.subcommand()
            )));
            return;
        }

        if action.is_destructive() {
            let dialog = adw::AlertDialog::builder()
                .heading(&format!("{} {}?", action.label(), unit_name))
                .body(&format!(
                    "Run systemctl {} on '{}' in {:?} scope?",
                    action.subcommand(),
                    unit_name,
                    scope
                ))
                .build();
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("confirm", action.label());
            dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");

            let window = self.clone();
            dialog.connect_response(None, move |_, resp| {
                if resp == "confirm" {
                    window.execute_unit_action(scope, unit_name.clone(), action);
                }
            });
            dialog.present(Some(self));
        } else {
            self.execute_unit_action(scope, unit_name, action);
        }
    }

    fn execute_unit_action(&self, scope: UnitScope, unit_name: String, action: UnitAction) {
        self.imp().action_in_progress.set(true);
        self.sync_action_buttons(Some(&unit_name), scope);

        let window = self.clone();
        let target = unit_name.clone();
        let handle = gio::spawn_blocking(move || run_unit_action(scope, &target, action));

        glib::spawn_future_local(async move {
            let Ok(res) = handle.await else {
                window.imp().action_in_progress.set(false);
                let current = window.imp().selected_unit.borrow().clone();
                window.sync_action_buttons(current.as_deref(), window.current_scope());
                return;
            };
            let imp = window.imp();
            imp.action_in_progress.set(false);
            match res {
                Ok(msg) => {
                    imp.toast_overlay.add_toast(adw::Toast::new(&msg));
                    window.reload_units();
                    window.select_unit(&unit_name);
                }
                Err(err) => {
                    let current = imp.selected_unit.borrow().clone();
                    window.sync_action_buttons(current.as_deref(), window.current_scope());
                    imp.toast_overlay.add_toast(adw::Toast::new(&err));
                }
            }
        });
    }

    fn stop_following(&self) {
        if let Some(flag) = self.imp().follow_stop_flag.borrow_mut().take() {
            flag.store(true, Ordering::Relaxed);
        }
        kill_shared_child(&self.imp().follow_child);
    }

    fn start_following(&self) {
        self.stop_following();

        let Some(unit_name) = self.imp().selected_unit.borrow().clone() else {
            self.imp().log_follow_toggle.set_active(false);
            self.imp()
                .toast_overlay
                .add_toast(adw::Toast::new("Select a unit first to stream live logs"));
            return;
        };

        let scope = self.current_scope();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_future = stop_flag.clone();
        *self.imp().follow_stop_flag.borrow_mut() = Some(stop_flag.clone());

        let child_slot = self.imp().follow_child.clone();
        let child_worker = child_slot.clone();
        let pending = self.imp().pending_entries.clone();
        let window = self.clone();

        let handle = gio::spawn_blocking(move || {
            stream_journal_follow(scope, &unit_name, 0, stop_flag, child_worker, |entry| {
                if let Ok(mut queue) = pending.lock() {
                    if queue.len() >= MAX_JOURNAL_ENTRIES {
                        queue.remove(0);
                    }
                    queue.push(entry);
                }
            })
        });

        glib::spawn_future_local(async move {
            let Ok(res) = handle.await else {
                return;
            };
            let is_current = window
                .imp()
                .follow_stop_flag
                .borrow()
                .as_ref()
                .map(|active| Arc::ptr_eq(active, &stop_for_future))
                .unwrap_or(false);
            if !is_current {
                return;
            }
            if let Err(err) = res {
                window.imp().log_follow_toggle.set_active(false);
                window
                    .imp()
                    .toast_overlay
                    .add_toast(adw::Toast::new(&format!("Log stream ended: {err}")));
            }
        });
    }

    fn start_drain_timer(&self) {
        let window = self.clone();
        let source_id = glib::timeout_add_local(Duration::from_millis(250), move || {
            let drained: Vec<JournalEntry> = {
                let mut queue = window
                    .imp()
                    .pending_entries
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *queue)
            };

            if !drained.is_empty() {
                let was_empty = window.imp().entries.borrow().is_empty();
                let had_error = window.imp().log_error.borrow_mut().take().is_some();
                {
                    let mut ring = window.imp().entries.borrow_mut();
                    for item in &drained {
                        push_bounded_entry(&mut ring, item.clone());
                    }
                }
                let follow_active = window.imp().log_follow_toggle.is_active();
                if was_empty || had_error {
                    *window.imp().rendered_filter.borrow_mut() = None;
                    window.render_filtered_logs(follow_active);
                } else {
                    window.append_filtered_logs(&drained, follow_active);
                }
            }

            glib::ControlFlow::Continue
        });
        *self.imp().drain_timer.borrow_mut() = Some(source_id);
    }

    fn render_filtered_logs(&self, scroll_to_end: bool) {
        let imp = self.imp();
        let filter = self.active_log_filter();

        let text = if let Some(err) = imp.log_error.borrow().as_deref() {
            format_journal_error_message(err)
        } else {
            let entries = imp.entries.borrow();
            if entries.is_empty() {
                "No log entries for this unit.".to_string()
            } else {
                let lines: Vec<String> = entries
                    .iter()
                    .filter(|e| matches_journal_filter(e, filter.min_severity, &filter.query))
                    .map(format_journal_line)
                    .collect();

                if lines.is_empty() {
                    "No entries match your filters.".to_string()
                } else {
                    lines.join("\n")
                }
            }
        };

        let buffer = imp.log_view.buffer();
        buffer.set_text(&text);
        *imp.rendered_filter.borrow_mut() = Some(filter);

        if scroll_to_end {
            let mut end_iter = buffer.end_iter();
            imp.log_view
                .scroll_to_iter(&mut end_iter, 0.0, false, 0.0, 1.0);
        }
    }

    fn append_filtered_logs(&self, new_entries: &[JournalEntry], scroll_to_end: bool) {
        if new_entries.is_empty() {
            return;
        }
        let filter = self.active_log_filter();
        let prev = self.imp().rendered_filter.borrow().clone();
        if prev.as_ref() != Some(&filter) {
            self.render_filtered_logs(scroll_to_end);
            return;
        }

        let buffer = self.imp().log_view.buffer();
        let mut appended = false;
        for entry in new_entries {
            if matches_journal_filter(entry, filter.min_severity, &filter.query) {
                let mut end_iter = buffer.end_iter();
                let prefix = if buffer.char_count() > 0 { "\n" } else { "" };
                let line = format!("{prefix}{}", format_journal_line(entry));
                buffer.insert(&mut end_iter, &line);
                appended = true;
            }
        }

        if appended && scroll_to_end {
            let mut end_iter = buffer.end_iter();
            self.imp()
                .log_view
                .scroll_to_iter(&mut end_iter, 0.0, false, 0.0, 1.0);
        }
    }

    fn reload_units(&self) {
        let scope = self.current_scope();
        let window = self.clone();
        let handle = gio::spawn_blocking(move || list_units(scope));

        glib::spawn_future_local(async move {
            let Ok(result) = handle.await else {
                return;
            };
            let imp = window.imp();
            match result {
                Ok(entries) => {
                    *imp.units.borrow_mut() = entries;
                    window.render_unit_groups();
                }
                Err(err) => {
                    imp.toast_overlay
                        .add_toast(adw::Toast::new(&format!("Failed to list units: {err}")));
                }
            }
        });
    }

    fn render_unit_groups(&self) {
        let imp = self.imp();
        let scope = self.current_scope();
        let query = imp.unit_search_entry.text().trim().to_lowercase();
        let services_only = imp.kind_services_btn.is_active();
        let selected_cat = self.selected_category();

        for row in imp.failed_rows.borrow_mut().drain(..) {
            imp.failed_group.remove(&row);
        }
        for row in imp.active_rows.borrow_mut().drain(..) {
            imp.active_group.remove(&row);
        }
        for row in imp.inactive_rows.borrow_mut().drain(..) {
            imp.inactive_group.remove(&row);
        }
        for row in imp.transient_rows.borrow_mut().drain(..) {
            imp.transient_expander.remove(&row);
        }

        let units = imp.units.borrow();
        let mut failed_n = 0usize;
        let mut active_n = 0usize;
        let mut inactive_n = 0usize;
        let mut transient_n = 0usize;

        for entry in units.iter() {
            let category = UnitCategory::classify(&entry.unit, scope);
            let subcat = UnitCategory::subcategory(&entry.unit);
            let transient_title = format_dbus_transient_title(&entry.unit);

            if services_only && selected_cat.is_none() && !entry.unit.ends_with(".service") {
                continue;
            }
            if let Some(cat) = selected_cat {
                if category != cat {
                    continue;
                }
            }
            if !query.is_empty()
                && !entry.unit.to_lowercase().contains(&query)
                && !transient_title
                    .as_deref()
                    .map(|t| t.to_lowercase().contains(&query))
                    .unwrap_or(false)
                && !entry.description.to_lowercase().contains(&query)
                && !subcat.to_lowercase().contains(&query)
                && !category.label().to_lowercase().contains(&query)
            {
                continue;
            }

            let display_title = transient_title.as_deref().unwrap_or(&entry.unit);
            let subtitle_text = if transient_title.is_some() {
                subcat.to_string()
            } else {
                format!("{} • {}", subcat, entry.description)
            };

            let row = adw::ActionRow::builder()
                .title(display_title)
                .title_lines(1)
                .subtitle(subtitle_text)
                .subtitle_lines(1)
                .tooltip_text(&entry.unit)
                .use_markup(false)
                .activatable(true)
                .build();

            if entry.bucket() == UnitGroupBucket::Failed {
                let badge = gtk::Label::new(Some("Failed"));
                badge.add_css_class("unit-pill");
                badge.add_css_class("unit-pill-error");
                badge.set_valign(gtk::Align::Center);
                row.add_suffix(&badge);
            }

            let unit_name = entry.unit.clone();
            let window = self.clone();
            row.connect_activated(move |_| {
                window.select_unit(&unit_name);
            });

            let is_transient =
                transient_title.is_some() && entry.bucket() != UnitGroupBucket::Failed;
            if is_transient {
                transient_n += 1;
                imp.transient_expander.add_row(&row);
                imp.transient_rows.borrow_mut().push(row);
            } else {
                match entry.bucket() {
                    UnitGroupBucket::Failed => {
                        failed_n += 1;
                        imp.failed_group.add(&row);
                        imp.failed_rows.borrow_mut().push(row);
                    }
                    UnitGroupBucket::Active => {
                        active_n += 1;
                        imp.active_group.add(&row);
                        imp.active_rows.borrow_mut().push(row);
                    }
                    UnitGroupBucket::Inactive => {
                        inactive_n += 1;
                        imp.inactive_group.add(&row);
                        imp.inactive_rows.borrow_mut().push(row);
                    }
                }
            }
        }

        imp.failed_group.set_visible(failed_n > 0);
        imp.active_group.set_visible(active_n > 0);
        imp.inactive_group.set_visible(inactive_n > 0);
        imp.transient_group.set_visible(transient_n > 0);

        imp.failed_group.set_title(&format!("Failed · {failed_n}"));
        imp.active_group.set_title(&format!("Active · {active_n}"));
        imp.inactive_group
            .set_title(&format!("Inactive · {inactive_n}"));
        imp.transient_expander
            .set_title(&format!("Transient D-Bus · {transient_n}"));
        if !query.is_empty() && transient_n > 0 {
            imp.transient_expander.set_expanded(true);
        } else if query.is_empty() {
            imp.transient_expander.set_expanded(false);
        }
        imp.failed_group.set_description(None);
        imp.active_group.set_description(None);
        imp.inactive_group.set_description(None);
    }

    fn copy_to_clipboard(&self, text: &str, toast_msg: &str) {
        if let Some(display) = gdk::Display::default() {
            display.clipboard().set_text(text);
            self.imp()
                .toast_overlay
                .add_toast(adw::Toast::new(toast_msg));
        }
    }

    fn clear_inspector_rows(&self) {
        let imp = self.imp();
        imp.state_row.set_subtitle("—");
        imp.description_row.set_visible(false);
        imp.main_pid_row.set_visible(false);
        imp.memory_row.set_visible(false);
        imp.cpu_row.set_visible(false);
        imp.unit_file_row.set_visible(false);
        imp.cgroup_row.set_visible(false);
    }

    fn select_unit(&self, unit_name: &str) {
        let was_following = self.imp().log_follow_toggle.is_active();
        self.stop_following();
        self.imp().log_follow_toggle.set_active(false);
        self.imp().inspector_stack.set_visible_child_name("details");

        let seq = self.imp().selection_seq.get() + 1;
        self.imp().selection_seq.set(seq);

        let scope = self.current_scope();
        let target = unit_name.to_string();
        let cached_entry = self
            .imp()
            .units
            .borrow()
            .iter()
            .find(|u| u.unit == target)
            .map(|u| (u.active.clone(), u.sub.clone()));
        *self.imp().selected_unit.borrow_mut() = Some(target.clone());
        *self.imp().selected_state.borrow_mut() = cached_entry.as_ref().map(|(a, _)| a.clone());
        self.imp().selected_can_reload.set(false);
        self.imp().inspector_title.set_title(&target);
        if let Some((active, sub)) = cached_entry {
            self.imp()
                .inspector_title
                .set_subtitle(&format!("{active} ({sub})"));
        } else {
            self.imp().inspector_title.set_subtitle("");
        }
        self.imp().meta_group.set_title("Details");
        *self.imp().log_error.borrow_mut() = None;
        self.clear_inspector_rows();
        self.sync_action_buttons(Some(&target), scope);

        let category = UnitCategory::classify(&target, scope);
        let subcat = UnitCategory::subcategory(&target);
        let target_for_task = target.clone();
        let window = self.clone();

        let handle = gio::spawn_blocking(move || {
            let details = inspect_unit(scope, &target_for_task);
            let logs = fetch_recent_journal(scope, &target_for_task, 150);
            (details, logs)
        });

        glib::spawn_future_local(async move {
            let Ok((details_res, logs_res)) = handle.await else {
                return;
            };
            let imp = window.imp();
            if imp.selection_seq.get() != seq
                || imp.selected_unit.borrow().as_deref() != Some(target.as_str())
            {
                return;
            }

            match details_res {
                Ok((props, cgroup)) => {
                    *imp.selected_state.borrow_mut() = Some(props.active_state.clone());
                    imp.selected_can_reload.set(props.can_reload);
                    imp.inspector_title.set_title(&target);
                    imp.inspector_title
                        .set_subtitle(&format!("{} ({})", props.active_state, props.sub_state));
                    window.sync_action_buttons(Some(&target), scope);

                    let state_display = format!(
                        "{} ({}) · {} › {}",
                        props.active_state,
                        props.sub_state,
                        category.label(),
                        subcat
                    );
                    imp.state_row.set_subtitle(&state_display);

                    let desc = props.description.trim();
                    imp.description_row.set_visible(!desc.is_empty());
                    if !desc.is_empty() {
                        imp.description_row.set_subtitle(desc);
                    }

                    let is_stopped = matches!(
                        props.active_state.to_ascii_lowercase().as_str(),
                        "inactive" | "failed"
                    );
                    let show_pid = !is_stopped && props.main_pid > 0;
                    imp.main_pid_row.set_visible(show_pid);
                    if show_pid {
                        imp.main_pid_row.set_subtitle(&props.main_pid.to_string());
                    }

                    let mem_opt = if is_stopped {
                        None
                    } else {
                        cgroup.memory_current_bytes
                    };
                    imp.memory_row.set_visible(mem_opt.is_some());
                    if let Some(bytes) = mem_opt {
                        imp.memory_row.set_subtitle(&format_bytes(bytes));
                    }

                    let cpu_opt = if is_stopped {
                        None
                    } else {
                        cgroup.cpu_usage_usec
                    };
                    imp.cpu_row.set_visible(cpu_opt.is_some());
                    if let Some(usec) = cpu_opt {
                        let cpu_text = if usec >= 1_000_000 {
                            format!("{:.2} s", usec as f64 / 1_000_000.0)
                        } else {
                            format!("{:.1} ms", usec as f64 / 1000.0)
                        };
                        imp.cpu_row.set_subtitle(&cpu_text);
                    }

                    if let Some(path) = props.fragment_path {
                        imp.unit_file_row.set_subtitle(&path.display().to_string());
                        imp.unit_file_row.set_visible(true);
                    } else {
                        imp.unit_file_row.set_visible(false);
                    }

                    let cg = props.control_group.trim();
                    imp.cgroup_row.set_visible(!cg.is_empty());
                    if !cg.is_empty() {
                        imp.cgroup_row.set_subtitle(cg);
                    }
                }
                Err(err) => {
                    imp.toast_overlay
                        .add_toast(adw::Toast::new(&format!("Inspect failed: {err}")));
                }
            }

            match logs_res {
                Ok(entries) => {
                    *imp.log_error.borrow_mut() = None;
                    let mut ring = imp.entries.borrow_mut();
                    ring.clear();
                    for item in entries {
                        push_bounded_entry(&mut ring, item);
                    }
                    drop(ring);
                    *imp.rendered_filter.borrow_mut() = None;
                    window.render_filtered_logs(false);
                }
                Err(err) => {
                    imp.entries.borrow_mut().clear();
                    *imp.log_error.borrow_mut() = Some(err);
                    *imp.rendered_filter.borrow_mut() = None;
                    window.render_filtered_logs(false);
                }
            }

            if was_following {
                window.imp().log_follow_toggle.set_active(true);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{format_dbus_transient_title, format_journal_error_message};

    #[test]
    fn formats_transient_dbus_titles() {
        assert_eq!(
            format_dbus_transient_title("dbus-:1.2-org.gnome.Nautilus@0.service").as_deref(),
            Some("org.gnome.Nautilus@0")
        );
        assert_eq!(
            format_dbus_transient_title("dbus-:1.13-org.a11y.atspi.Registry@0.service").as_deref(),
            Some("org.a11y.atspi.Registry@0")
        );
        assert_eq!(
            format_dbus_transient_title("dbus-:1.2-org.freedesktop.portal.Desktop.service")
                .as_deref(),
            Some("org.freedesktop.portal.Desktop")
        );
        assert_eq!(format_dbus_transient_title("pipewire.service"), None);
    }

    #[test]
    fn formats_journal_errors_with_permission_hint() {
        let perm = format_journal_error_message(
            "Hint: You are currently not seeing messages from other users. Permission denied",
        );
        assert!(perm.contains("systemd-journal"));
        assert!(perm.contains("Permission denied"));

        let other = format_journal_error_message("journalctl exited with status 1");
        assert!(other.contains("Failed to read journal logs"));
        assert!(!other.contains("systemd-journal"));
    }
}
