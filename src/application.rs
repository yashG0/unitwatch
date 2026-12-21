/* application.rs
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
use gettextrs::gettext;
use gtk::{gio, glib};

use crate::config::VERSION;
use crate::UnitwatchWindow;

const APP_ID: &str = "me.yashgaurkar.UnitWatch";

fn parse_color_scheme(value: &str) -> adw::ColorScheme {
    match value {
        "light" => adw::ColorScheme::ForceLight,
        "dark" => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    }
}

fn apply_color_scheme(value: &str) {
    let scheme = parse_color_scheme(value);
    adw::StyleManager::default().set_color_scheme(scheme);
    if let Some(display) = gtk::gdk::Display::default() {
        adw::StyleManager::for_display(&display).set_color_scheme(scheme);
    }
}

fn load_settings() -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup(APP_ID, true)?;
    Some(gio::Settings::new(APP_ID))
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct UnitwatchApplication {
        pub settings: RefCell<Option<gio::Settings>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for UnitwatchApplication {
        const NAME: &'static str = "UnitwatchApplication";
        type Type = super::UnitwatchApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for UnitwatchApplication {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            *self.settings.borrow_mut() = load_settings();
            obj.setup_gactions();
            obj.set_accels_for_action("app.quit", &["<control>q"]);
            obj.set_accels_for_action("app.preferences", &["<control>comma"]);
        }
    }

    impl ApplicationImpl for UnitwatchApplication {
        fn activate(&self) {
            let application = self.obj();
            apply_color_scheme(&application.current_color_scheme());
            let window = application.active_window().unwrap_or_else(|| {
                let window = UnitwatchWindow::new(&*application);
                window.upcast()
            });

            window.present();
        }
    }

    impl GtkApplicationImpl for UnitwatchApplication {}
    impl AdwApplicationImpl for UnitwatchApplication {}
}

glib::wrapper! {
    pub struct UnitwatchApplication(ObjectSubclass<imp::UnitwatchApplication>)
        @extends gio::Application, gtk::Application, adw::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl UnitwatchApplication {
    pub fn new(application_id: &str, flags: &gio::ApplicationFlags) -> Self {
        glib::Object::builder()
            .property("application-id", application_id)
            .property("flags", flags)
            .property("resource-base-path", "/me/yashgaurkar/UnitWatch")
            .build()
    }

    fn current_color_scheme(&self) -> String {
        self.imp()
            .settings
            .borrow()
            .as_ref()
            .map(|s| s.string("color-scheme").to_string())
            .unwrap_or_else(|| "system".to_string())
    }

    fn setup_gactions(&self) {
        let quit_action = gio::ActionEntry::builder("quit")
            .activate(move |app: &Self, _, _| app.quit())
            .build();
        let preferences_action = gio::ActionEntry::builder("preferences")
            .activate(move |app: &Self, _, _| app.show_preferences())
            .build();
        let about_action = gio::ActionEntry::builder("about")
            .activate(move |app: &Self, _, _| app.show_about())
            .build();
        self.add_action_entries([quit_action, preferences_action, about_action]);

        let initial_scheme = self.current_color_scheme();

        let color_scheme_action = gio::SimpleAction::new_stateful(
            "color-scheme",
            Some(glib::VariantTy::STRING),
            &initial_scheme.to_variant(),
        );
        let app_weak = self.downgrade();
        color_scheme_action.connect_activate(move |action, param| {
            let Some(raw) = param.and_then(|v| v.get::<String>()) else {
                return;
            };
            let normalized = match raw.as_str() {
                "light" => "light",
                "dark" => "dark",
                _ => "system",
            };
            action.set_state(&normalized.to_variant());
            apply_color_scheme(normalized);
            if let Some(app) = app_weak.upgrade() {
                if let Some(settings) = app.imp().settings.borrow().as_ref() {
                    let _ = settings.set_string("color-scheme", normalized);
                }
            }
        });
        self.add_action(&color_scheme_action);
    }

    fn show_preferences(&self) {
        let Some(window) = self.active_window() else {
            return;
        };

        let page = adw::PreferencesPage::builder().title("Appearance").build();
        let group = adw::PreferencesGroup::builder()
            .title("Appearance")
            .description("Choose how UnitWatch follows your desktop theme.")
            .build();

        let scheme_row = adw::ActionRow::builder()
            .title("Color Scheme")
            .subtitle("Applies immediately across the app")
            .build();

        let toggle_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .valign(gtk::Align::Center)
            .css_classes(["linked"])
            .build();

        let system_btn = gtk::ToggleButton::builder()
            .label("System")
            .tooltip_text("Follow System")
            .action_name("app.color-scheme")
            .action_target(&"system".to_variant())
            .build();
        let light_btn = gtk::ToggleButton::builder()
            .label("Light")
            .tooltip_text("Light Theme")
            .action_name("app.color-scheme")
            .action_target(&"light".to_variant())
            .build();
        let dark_btn = gtk::ToggleButton::builder()
            .label("Dark")
            .tooltip_text("Dark Theme")
            .action_name("app.color-scheme")
            .action_target(&"dark".to_variant())
            .build();

        toggle_box.append(&system_btn);
        toggle_box.append(&light_btn);
        toggle_box.append(&dark_btn);
        scheme_row.add_suffix(&toggle_box);
        group.add(&scheme_row);
        page.add(&group);

        let dialog = adw::PreferencesDialog::builder()
            .title("Preferences")
            .content_width(480)
            .content_height(240)
            .build();
        dialog.add(&page);
        dialog.present(Some(&window));
    }

    fn show_about(&self) {
        let window = self.active_window().unwrap();
        let about = adw::AboutDialog::builder()
            .application_name("UnitWatch")
            .application_icon("me.yashgaurkar.UnitWatch")
            .developer_name("Yash Gaurkar")
            .version(VERSION)
            .developers(vec!["Yash Gaurkar"])
            // Translators: Replace "translator-credits" with your name/username, and optionally an email or URL.
            .translator_credits(&gettext("translator-credits"))
            .copyright("© 2026 Yash Gaurkar")
            .build();

        about.present(Some(&window));
    }
}
