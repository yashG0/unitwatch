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

use std::cell::RefCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use unitwatch_core::{
    fetch_recent_journal, inspect_unit, list_units, SystemdUnitEntry, UnitGroupBucket, UnitScope,
};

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

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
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
        pub failed_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub active_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub inactive_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub meta_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub state_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub pid_cgroup_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub fragment_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub log_view: TemplateChild<gtk::TextView>,

        pub units: RefCell<Vec<SystemdUnitEntry>>,
        pub failed_rows: RefCell<Vec<adw::ActionRow>>,
        pub active_rows: RefCell<Vec<adw::ActionRow>>,
        pub inactive_rows: RefCell<Vec<adw::ActionRow>>,
        pub selected_unit: RefCell<Option<String>>,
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
            let obj = self.obj();

            self.refresh_button.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.reload_units();
                }
            ));

            self.scope_user_btn.connect_toggled(glib::clone!(
                #[weak]
                obj,
                move |btn| {
                    if btn.is_active() {
                        obj.reload_units();
                    }
                }
            ));

            self.scope_system_btn.connect_toggled(glib::clone!(
                #[weak]
                obj,
                move |btn| {
                    if btn.is_active() {
                        obj.reload_units();
                    }
                }
            ));

            self.unit_search_entry.connect_search_changed(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.render_unit_groups();
                }
            ));

            obj.reload_units();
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
        let query = imp.unit_search_entry.text().trim().to_lowercase();

        for row in imp.failed_rows.borrow_mut().drain(..) {
            imp.failed_group.remove(&row);
        }
        for row in imp.active_rows.borrow_mut().drain(..) {
            imp.active_group.remove(&row);
        }
        for row in imp.inactive_rows.borrow_mut().drain(..) {
            imp.inactive_group.remove(&row);
        }

        let units = imp.units.borrow();
        let mut failed_n = 0usize;
        let mut active_n = 0usize;
        let mut inactive_n = 0usize;

        for entry in units.iter() {
            if !query.is_empty()
                && !entry.unit.to_lowercase().contains(&query)
                && !entry.description.to_lowercase().contains(&query)
            {
                continue;
            }

            let row = adw::ActionRow::builder()
                .title(&glib::markup_escape_text(&entry.unit))
                .subtitle(&glib::markup_escape_text(&format!(
                    "{} ({}) • {}",
                    entry.active, entry.sub, entry.description
                )))
                .activatable(true)
                .build();

            let unit_name = entry.unit.clone();
            let window = self.clone();
            row.connect_activated(move |_| {
                window.select_unit(&unit_name);
            });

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

        imp.failed_group.set_description(Some(&format!("{failed_n} failed")));
        imp.active_group.set_description(Some(&format!("{active_n} active")));
        imp.inactive_group
            .set_description(Some(&format!("{inactive_n} inactive")));
    }

    fn select_unit(&self, unit_name: &str) {
        *self.imp().selected_unit.borrow_mut() = Some(unit_name.to_string());
        self.imp().meta_group.set_title(unit_name);

        let scope = self.current_scope();
        let target = unit_name.to_string();
        let window = self.clone();

        let handle = gio::spawn_blocking(move || {
            let details = inspect_unit(scope, &target);
            let logs = fetch_recent_journal(scope, &target, 100);
            (details, logs)
        });

        glib::spawn_future_local(async move {
            let Ok((details_res, logs_res)) = handle.await else {
                return;
            };
            let imp = window.imp();

            match details_res {
                Ok((props, cgroup)) => {
                    imp.state_row.set_subtitle(&format!(
                        "{} / {} — {}",
                        props.active_state, props.sub_state, props.description
                    ));
                    let mem = cgroup
                        .memory_current_bytes
                        .map(format_bytes)
                        .unwrap_or_else(|| "n/a".to_string());
                    let cpu_ms = cgroup
                        .cpu_usage_usec
                        .map(|u| format!("{:.1} ms", u as f64 / 1000.0))
                        .unwrap_or_else(|| "n/a".to_string());
                    imp.pid_cgroup_row.set_subtitle(&format!(
                        "MainPID {} • Memory {} • CPU {}",
                        props.main_pid, mem, cpu_ms
                    ));
                    let frag = props
                        .fragment_path
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "(none)".to_string());
                    let cg = if props.control_group.is_empty() {
                        "(none)"
                    } else {
                        &props.control_group
                    };
                    imp.fragment_row
                        .set_subtitle(&format!("Unit file: {frag} • Cgroup: {cg}"));
                }
                Err(err) => {
                    imp.toast_overlay
                        .add_toast(adw::Toast::new(&format!("Inspect failed: {err}")));
                }
            }

            match logs_res {
                Ok(entries) => {
                    let text = if entries.is_empty() {
                        "(No recent journal entries found for this unit)".to_string()
                    } else {
                        entries
                            .into_iter()
                            .map(|e| {
                                let sev = match e.severity {
                                    unitwatch_core::LogSeverity::Error => "ERR ",
                                    unitwatch_core::LogSeverity::Warning => "WARN",
                                    unitwatch_core::LogSeverity::Notice => "NOT ",
                                    unitwatch_core::LogSeverity::Info => "INFO",
                                    unitwatch_core::LogSeverity::Debug => "DBG ",
                                };
                                let pid_str = e
                                    .pid
                                    .map(|p| format!("[{p}]"))
                                    .unwrap_or_default();
                                format!("[{sev}]{pid_str} {}", e.message)
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    imp.log_view.buffer().set_text(&text);
                }
                Err(err) => {
                    imp.log_view
                        .buffer()
                        .set_text(&format!("Failed to read journalctl logs: {err}"));
                }
            }
        });
    }
}
