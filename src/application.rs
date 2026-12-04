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

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gio, glib};

use crate::config::VERSION;
use crate::UnitwatchWindow;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct UnitwatchApplication {}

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
            obj.setup_gactions();
            obj.set_accels_for_action("app.quit", &["<control>q"]);
        }
    }

    impl ApplicationImpl for UnitwatchApplication {
        fn activate(&self) {
            let application = self.obj();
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

    fn setup_gactions(&self) {
        let quit_action = gio::ActionEntry::builder("quit")
            .activate(move |app: &Self, _, _| app.quit())
            .build();
        let about_action = gio::ActionEntry::builder("about")
            .activate(move |app: &Self, _, _| app.show_about())
            .build();
        self.add_action_entries([quit_action, about_action]);

        let dark_mode_action =
            gio::SimpleAction::new_stateful("dark-mode", None, &false.to_variant());
        dark_mode_action.connect_activate(|action, _| {
            let current = action
                .state()
                .and_then(|v| v.get::<bool>())
                .unwrap_or(false);
            let next = !current;
            action.set_state(&next.to_variant());

            let scheme = if next {
                adw::ColorScheme::ForceDark
            } else {
                adw::ColorScheme::Default
            };

            adw::StyleManager::default().set_color_scheme(scheme);
            if let Some(display) = gtk::gdk::Display::default() {
                adw::StyleManager::for_display(&display).set_color_scheme(scheme);
            }
        });
        self.add_action(&dark_mode_action);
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
