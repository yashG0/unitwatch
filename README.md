# ⚙️ UnitWatch

[![Rust](https://img.shields.io/badge/Rust-Edition%202021-orange?logo=rust)](https://www.rust-lang.org/)
[![GTK4](https://img.shields.io/badge/GTK-4-4A86CF?logo=gtk)](https://gtk.org/)
[![Libadwaita](https://img.shields.io/badge/Libadwaita-1.6-1C71D8?logo=gnome)](https://gnome.pages.gitlab.gnome.org/libadwaita/)
[![Build System](https://img.shields.io/badge/Build-Meson%20%2B%20Cargo-2EC27E)](https://mesonbuild.com/)
[![License](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](COPYING)

**Inspect systemd units, monitor cgroup v2 metrics, stream live journal logs, and control service lifecycles safely.**

**UnitWatch** (`me.yashgaurkar.UnitWatch`) is a native GNOME desktop utility built with **Rust**, **GTK4**, and **Libadwaita**. Designed around GNOME's adaptive human interface guidelines, it gives you instant visibility into user and system units, real-time `journalctl` output, cgroup v2 resource usage, and guarded lifecycle actions without reaching for five different terminal commands.

---

## ✨ Key Features

* 🔀 **User & System Scope Switching:** Switch effortlessly between `--user` session units and system-wide units right from the sidebar header bar.
* 🗂️ **Smart Bucketing & Categorization:**
  * Groups units cleanly into **Failed**, **Active**, and **Inactive** sections with color-coded status pills (`unit-pill-error`, `unit-pill-success`, `unit-pill-accent`).
  * Filter by **Services** vs. **All**, narrow down by domain category (*Session & Desktop*, *System & Daemons*, *Services*, *Sockets & Timers*, *Storage & Devices*, *Other Units*), or search in real time across unit names, sub-categories, and descriptions.
* 📊 **Unit & Cgroup v2 Inspector:** Inspect active/sub-state, category hierarchy, unit file path, cgroup path, `MainPID`, current cgroup memory usage, and cumulative CPU time in a split-view inspector.
* 📜 **Live Journal Viewer:**
  * Loads recent `journalctl` logs per unit with clear severity tags (`ERR`, `WARN`, `NOT`, `INFO`, `DBG`).
  * Filter by minimum log severity or keyword search, clear the buffer anytime, or toggle **Follow** (`journalctl -f`) for continuous streaming.
* 🛡️ **Guarded Lifecycle Controls:** Run **Start**, **Stop**, **Restart**, and **Reload** actions with critical-unit guards and `AdwAlertDialog` confirmations on destructive operations (`Stop`, `Restart`).

---

## 🏗️ Architecture

UnitWatch separates headless `systemctl` / `journalctl` / cgroup v2 logic from the GTK4 + Libadwaita desktop shell:

```mermaid
flowchart LR
    subgraph Desktop["🖥️ GNOME Frontend (src/)"]
        App["AdwApplication\n(Actions & Shortcuts)"]
        Win["AdwApplicationWindow\n(Split View, Filters, Inspector, Logs)"]
    end

    subgraph Core["🦀 unitwatch-core (crates/core)"]
        Units["Unit Lister & Classifier\n(Scope, Category, Bucket)"]
        Inspect["Property & Cgroup v2 Reader\n(PID, Memory, CPU, Paths)"]
        Journal["Journal Reader & Follower\n(Severity & Text Filters)"]
        Actions["Guarded Lifecycle Runner\n(Critical Unit Check + systemctl)"]
    end

    subgraph System["🐧 systemd & Linux Kernel"]
        Systemctl["systemctl (--user / system)"]
        Journalctl["journalctl"]
        Cgroup["sysfs / cgroup v2"]
    end

    App --> Win
    Win <--> Units
    Win <--> Inspect
    Win <--> Journal
    Win --> Actions
    Units --> Systemctl
    Inspect --> Systemctl
    Inspect --> Cgroup
    Journal --> Journalctl
    Actions --> Systemctl
```

---

## 📁 Project Layout

```text
unitwatch/
├── Cargo.toml           # Cargo workspace root
├── meson.build          # Top-level Meson build orchestrator
├── crates/
│   └── core/            # unitwatch-core: systemd, journal, cgroup & guard logic
├── data/                # .desktop entry, AppStream metainfo, GSettings schema & icons
├── po/                  # Gettext translations
└── src/                 # GTK4 + Libadwaita app, composite UI XML & window controller
```

---

## 🔐 Safety & Permissions

| Area | Behavior |
| :--- | :--- |
| **User Scope (`--user`)** | Manages and inspects your user session units without elevated privileges. |
| **System Scope** | Reads unit state, cgroup v2 stats, and journal logs (subject to permissions); lifecycle changes invoke `systemctl` and integrate with system/PolicyKit authentication as needed. |
| **Critical Unit Guard** | Destructive actions (`Stop`, `Restart`) on protected critical units are blocked and require explicit confirmation via `AdwAlertDialog`. |

---

## 🚀 Building & Installation

### Prerequisites
* **Rust** (Edition 2021, `cargo` & `rustc`)
* **Meson** (`>= 1.0`) & **Ninja**
* **GTK 4** & **Libadwaita** (`>= 1.6`)
* **systemd** (`systemctl` and `journalctl`)

### Build & Install with Meson

```fish
git clone https://github.com/yashgaurkar/unitwatch.git
cd unitwatch
meson setup _build --prefix=/usr/local
meson compile -C _build
sudo meson install -C _build
```

### Run Core Tests & Launch

```fish
cargo test -p unitwatch-core
unitwatch
```

---

## 📄 License

UnitWatch is free and open-source software licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See [COPYING](COPYING) for the full license text.
