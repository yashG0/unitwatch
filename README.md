# UnitWatch

**UnitWatch** (`me.yashgaurkar.UnitWatch`) is a modern, native GNOME desktop application for inspecting systemd units, monitoring cgroup v2 resource metrics, streaming live journal logs, and safely managing service lifecycles. Built with **Rust**, **GTK4**, and **Libadwaita**.

---

## Features

- **User & System Scope Switching:** Seamlessly toggle between `--user` session units and system-wide units from the sidebar header bar.
- **Smart Grouping & Categorization:**
  - Automatically organizes units into **Failed**, **Active**, and **Inactive** groups with status pill badges.
  - Filter by unit type (**Services** vs. **All**), domain category (*Session & Desktop*, *System & Daemons*, *Services*, *Sockets & Timers*, *Storage & Devices*, *Other Units*), or real-time search across unit names, sub-categories, and descriptions.
- **Detailed Unit & Cgroup v2 Inspector:**
  - View active/sub-state, category classification, unit file path, cgroup path, `MainPID`, current cgroup memory usage, and cumulative CPU time.
- **Interactive Journal Log Viewer:**
  - Fetches recent `journalctl` entries per unit with severity level badges (`ERR`, `WARN`, `NOT`, `INFO`, `DBG`).
  - Filter logs by minimum severity or text search, clear the log buffer, or toggle **Follow** (`journalctl -f`) for live streaming.
- **Guarded Lifecycle Controls:**
  - Execute **Start**, **Stop**, **Restart**, and **Reload** actions directly from the inspector.
  - Built-in safeguards block destructive operations on critical system/session units and present confirmation dialogs (`AdwAlertDialog`) before running `Stop` or `Restart`.

---

## Architecture

UnitWatch is structured as a Cargo workspace integrated with the Meson build system:

```text
unitwatch/
├── crates/
│   └── core/          # unitwatch-core: systemctl & journalctl parsing, cgroup v2 inspection, unit classification, and guarded lifecycle helpers
├── data/              # Desktop entry, AppStream metadata, GSettings schema, and application icons
├── po/                # Gettext localization files
└── src/               # GTK4 / Libadwaita frontend (UnitwatchApplication, UnitwatchWindow, composite UI templates)
```

---

## Requirements

- **Rust toolchain** (Edition 2021, `cargo`, `rustc`)
- **Meson** (`>= 1.0`) and **Ninja**
- **GTK 4** (`>= 4.12`)
- **Libadwaita** (`>= 1.6`)
- **systemd** (`systemctl` and `journalctl` available in `PATH`)

---

## Building & Installation

Clone the repository and compile using Meson:

```bash
git clone https://github.com/yashgaurkar/unitwatch.git
cd unitwatch
meson setup _build --prefix=/usr/local
meson compile -C _build
sudo meson install -C _build
```

To run the core unit tests:

```bash
cargo test -p unitwatch-core
```

To launch the application after installation:

```bash
unitwatch
```

---

## Safety & Permissions

- **User Scope:** Operates on your user's systemd manager (`systemctl --user`) without elevated privileges.
- **System Scope:** Inspecting system units and reading logs works for standard users (subject to `systemd-journal` group membership); lifecycle actions on system units authenticate via PolicyKit (`polkit`) when required by `systemctl`.
- **Critical Unit Protection:** Essential units (such as display managers, D-Bus brokers, and core system targets) are automatically protected against accidental `Stop` or `Restart` actions.

---

## License

UnitWatch is free software licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See the [COPYING](COPYING) file for details.