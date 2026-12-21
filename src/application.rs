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

fn color_scheme_index(value: &str) -> u32 {
    match value {
        "light" => 1,
        "dark" => 2,
        _ => 0,
    }
}

fn color_scheme_from_index(index: u32) -> &'static str {
    match index {
        1 => "light",
        2 => "dark",
        _ => "system",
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

        let choices = gtk::StringList::new(&["Follow System", "Light", "Dark"]);
        let combo_row = adw::ComboRow::builder()
            .title("Color Scheme")
            .subtitle("Applies immediately across the app")
            .model(&choices)
            .selected(color_scheme_index(&self.current_color_scheme()))
            .build();

        let app_weak = self.downgrade();
        combo_row.connect_selected_notify(move |row| {
            let next = color_scheme_from_index(row.selected());
            if let Some(app) = app_weak.upgrade() {
                app.activate_action("color-scheme", Some(&next.to_variant()));
            }
        });

        group.add(&combo_row);
        page.add(&group);

        let dialog = adw::PreferencesDialog::builder()
            .title("Preferences")
            .build();
        dialog.add(&page);
        dialog.present(Some(&window));
    }

    fn show_about(&self) {
        let window = self.active_window().unwrap();
        let about = adw::AboutDialog::builder()
            .application_name("Unitwatch")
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
