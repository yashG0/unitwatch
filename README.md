# UnitWatch

**Native GNOME systemd unit monitor, journal log viewer, and guarded lifecycle controller built with Rust, GTK4, and Libadwaita.**

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)
![GTK4](https://img.shields.io/badge/GTK-4-4A86CF?logo=gtk)
![libadwaita](https://img.shields.io/badge/libadwaita-1.6-1C71D8?logo=gnome)
![Meson](https://img.shields.io/badge/Build-Meson-00A499?logo=meson)
![Version](https://img.shields.io/badge/Version-1.0.0-brightgreen)
![License](https://img.shields.io/badge/License-GPL--3.0--or--later-blue)

<p align="center">
  <img src="src/icons/scalable/apps/me.yashgaurkar.UnitWatch.svg" width="112" alt="UnitWatch Logo"/>
</p>

---

## ✨ Features

* **User & System Scope Switching:** Toggle between `--user` session units and system-wide units from the sidebar header bar, with automatic cleanup of active log follow streams when switching scopes or units.
* **Search, Grouping & Categorization:** Group units into **Failed**, **Active**, and **Inactive** sections with status pills, filter by **Services** vs. **All**, narrow down by domain category, or search across unit names, descriptions, and sub-categories.
* **Unit & Cgroup v2 Details:** Inspect active/sub-state, category and sub-category, `MainPID`, unit file path, cgroup v2 path, current memory usage, and cumulative CPU usage in the inspector pane.
* **Timestamped Journal Viewer & Live Follow:** View recent `journalctl` entries (`--all`) with local `HH:MM:SS` timestamps, severity tags (`ERR`, `WARN`, `NOT`, `INFO`, `DBG`), severity/keyword filtering, a bounded log buffer (`5,000` entries), and incremental live streaming (`journalctl -f`) with immediate child-process termination on stop.
* **Guarded Lifecycle Controls:** Run **Start**, **Stop**, **Restart**, and **Reload** actions with critical-unit guards and `AdwAlertDialog` confirmations on destructive operations (`Stop`, `Restart`).

---

## 🏗️ Architecture

```text
unitwatch/
├── Cargo.toml                  # Cargo workspace root (v1.0.0)
├── meson.build                 # Top-level Meson build & install (v1.0.0)
├── crates/
│   └── core/                   # unitwatch-core: systemctl, journalctl, cgroup & guard logic
├── data/                       # .desktop entry, AppStream metainfo, GSettings schema & icons
├── po/                         # Gettext translations
└── src/
    ├── main.rs                 # Entry point
    ├── application.rs          # AdwApplication, GActions & About dialog
    ├── window.rs               # UnitwatchWindow state, selection guards, log ring buffer & actions
    ├── window.ui               # GTK4 + Libadwaita composite UI template
    ├── unitwatch.gresource.xml # Embedded UI templates & custom app icon
    └── icons/scalable/apps/
        └── me.yashgaurkar.UnitWatch.svg
```

---

## 🔐 Safety & Permissions

| Area | Behavior |
| :--- | :--- |
| **User Scope (`--user`)** | Inspects and manages user-session systemd units and journal logs without elevated privileges. |
| **System Scope** | Reads system unit state, cgroup v2 metrics, and journal logs; lifecycle actions invoke `systemctl` subject to system permissions. |
| **Critical Unit Guard** | Blocks destructive actions (`Stop`, `Restart`) on protected critical units and prompts for confirmation via `AdwAlertDialog` on destructive actions. |

---

## 🚀 Building, Testing & Installation

### Prerequisites

* **Rust** (Edition 2021, `cargo` & `rustc`)
* **Meson** (`>= 1.0`) & **Ninja**
* **GTK 4** & **Libadwaita** (`>= 1.6`)
* **systemd** (`systemctl` and `journalctl`)

### Build & Install (`fish`)

```fish
git clone https://github.com/yashG0/unitwatch.git
cd unitwatch
cargo test -p unitwatch-core
meson setup _build --prefix=/usr/local
meson compile -C _build
sudo meson install -C _build
```

---

## 📄 License

Licensed under the **GNU General Public License v3.0 or later** (`GPL-3.0-or-later`). See [COPYING](COPYING) for details.