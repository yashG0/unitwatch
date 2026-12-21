/* main.rs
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

mod application;
mod config;
mod window;

use self::application::UnitwatchApplication;
use self::window::UnitwatchWindow;

use config::{GETTEXT_PACKAGE, LOCALEDIR, PKGDATADIR, VERSION};
use gettextrs::{bind_textdomain_codeset, bindtextdomain, textdomain};
use gtk::prelude::*;
use gtk::{gio, glib};

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = unitwatch_cli::maybe_run(&args, VERSION, "unitwatch") {
        return glib::ExitCode::from(i32::from(code));
    }

    let appdir = std::env::var_os("APPDIR").map(std::path::PathBuf::from);
    let localedir = appdir
        .as_ref()
        .map(|d| d.join("usr/share/locale"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| std::path::PathBuf::from(LOCALEDIR));
    let pkgdatadir = appdir
        .as_ref()
        .map(|d| d.join("usr/share/unitwatch"))
        .filter(|p| p.join("unitwatch.gresource").exists())
        .unwrap_or_else(|| std::path::PathBuf::from(PKGDATADIR));

    // Set up gettext translations
    bindtextdomain(GETTEXT_PACKAGE, localedir).expect("Unable to bind the text domain");
    bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8")
        .expect("Unable to set the text domain encoding");
    textdomain(GETTEXT_PACKAGE).expect("Unable to switch to the text domain");

    // Load resources
    let resources = gio::Resource::load(pkgdatadir.join("unitwatch.gresource"))
        .expect("Could not load resources");
    gio::resources_register(&resources);

    // Create a new GtkApplication. The application manages our main loop,
    // application windows, integration with the window manager/compositor, and
    // desktop features such as file opening and single-instance applications.
    let app =
        UnitwatchApplication::new("me.yashgaurkar.UnitWatch", &gio::ApplicationFlags::empty());

    // Run the application. This function will block until the application
    // exits. Upon return, we have our exit code to return to the shell. (This
    // is the code you see when you do `echo $?` after running a command in a
    // terminal.
    app.run()
}
