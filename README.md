<div align="center">
  <img src="data/icons/hicolor/scalable/apps/me.yashgaurkar.UnitWatch.svg" alt="UnitWatch Logo" width="96" height="96" />
  <h1>UnitWatch</h1>
  <p><strong>A native GNOME utility for inspecting systemd units, viewing journal logs, and managing service lifecycles.</strong></p>

  <p>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-Edition%202021-orange?logo=rust" alt="Rust Edition 2021" /></a>
    <a href="https://gtk.org/"><img src="https://img.shields.io/badge/GTK-4-4A86CF?logo=gtk" alt="GTK 4" /></a>
    <a href="https://gnome.pages.gitlab.gnome.org/libadwaita/"><img src="https://img.shields.io/badge/Libadwaita-1.6-1C71D8?logo=gnome" alt="Libadwaita 1.6" /></a>
    <a href="https://mesonbuild.com/"><img src="https://img.shields.io/badge/Build-Meson%20%2B%20Cargo-2EC27E" alt="Meson + Cargo" /></a>
    <a href="COPYING"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later" /></a>
  </p>
</div>

**UnitWatch** (`me.yashgaurkar.UnitWatch`) is a native desktop application built with **Rust**, **GTK4**, and **Libadwaita**. It combines `--user` and system unit browsing, point-in-time cgroup v2 resource snapshots, live `journalctl` log streaming, and guarded `systemctl` actions in a single adaptive split-view interface.

---

## ✨ Features

- **User & System Scope Switching:** Switch between `--user` session units and system-wide units from the sidebar header bar.
- **Bucketed & Categorized Unit Browser:**
  - Groups units into **Failed**, **Active**, and **Inactive** sections with status pills.
  - Filter by **Services** vs. **All** (when *All Categories* is selected), narrow by domain category (*Session & Desktop*, *System & Daemons*, *Services*, *Sockets & Timers*, *Storage & Devices*, *Other Units*), or search across unit names, sub-categories, and descriptions.
- **Unit & Cgroup v2 Snapshot Inspector:** Inspect active/sub-state, category hierarchy, unit file path, cgroup path, `MainPID`, current cgroup memory (`memory.current`), and cumulative CPU time (`cpu.stat`) on selection.
- **Live Journal Viewer:**
  - Fetches recent `journalctl --all -o json` entries per unit with local `HH:MM:SS` timestamps, severity tags (`ERR`, `WARN`, `NOT`, `INFO`, `DBG`), process name, and PID.
  - Filter by minimum severity or text query, clear the buffer, or toggle **Follow** (`journalctl -f`) backed by a 5,000-entry bounded buffer and clean child-process termination.
- **Guarded Lifecycle Controls:**
  - Run **Start**, **Stop**, **Restart**, and **Reload** actions on standard units.
  - **Stop** and **Restart** on units in the built-in protected list are disabled in the UI and refused by `unitwatch-core`; other **Stop** and **Restart** actions require confirmation via `AdwAlertDialog`.

---

## 🏗️ Architecture

UnitWatch separates headless `systemctl`, `journalctl`, and `/sys/fs/cgroup` logic (`unitwatch-core`) from the GTK4 / Libadwaita UI (`src/`):

```mermaid
flowchart LR
    subgraph UI["🖥️ GTK4 + Libadwaita Frontend (src/)"]
        App["AdwApplication\n(me.yashgaurkar.UnitWatch)"]
        Win["UnitwatchWindow\n(Sidebar Filters, Inspector, Logs)"]
    end

    subgraph Core["🦀 unitwatch-core (crates/core)"]
        Units["Unit Lister & Classifier\n(Scope, Bucket, Category)"]
        Inspect["Property & Cgroup Reader\n(PID, Memory, CPU, Fragment)"]
        Journal["Journal Reader & Follower\n(--all JSON, Severity & Text Filters)"]
        Actions["Guarded Lifecycle Runner\n(Protected List + systemctl)"]
    end

    subgraph OS["🐧 systemd & Linux Kernel"]
        Systemctl["systemctl (--user / system)"]
        Journalctl["journalctl"]
        Cgroup["/sys/fs/cgroup"]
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

## 📁 Project Structure

```text
unitwatch/
├── Cargo.toml           # Cargo workspace root
├── meson.build          # Meson build orchestrator
├── crates/
│   └── core/            # unitwatch-core: systemctl, journalctl, cgroup v2 & guards
├── data/                # .desktop entry, AppStream metainfo, GSettings schema & icons
├── po/                  # Gettext translations
└── src/                 # GTK4 + Libadwaita app, composite UI XML & window controller
```

---

## 🔐 Scope & Permissions

| Area | Behavior |
| :--- | :--- |
| **User Scope (`--user`)** | Inspects and manages your user session units without elevated privileges. |
| **System Scope** | Reads unit state, cgroup v2 snapshots, and journal logs (subject to user group permissions such as `systemd-journal`). Lifecycle actions in system scope run `systemctl` as your user and succeed only if your session is authorized. |
| **Critical Unit Guard** | `Stop` and `Restart` on units in a built-in protected list are disabled and refused. Other `Stop` and `Restart` actions require confirmation via `AdwAlertDialog`. |

---

## ⚠️ Known Limitations

- **Local Flatpak Support:** Builds and runs locally via `flatpak-builder` using `flatpak-spawn --host` for `systemctl`/`journalctl` and read-only `/sys/fs/cgroup` access. Flathub publishing (offline vendored Cargo sources) is not yet configured.
- **Point-in-Time Cgroup Metrics:** Memory and cumulative CPU time are read once when a unit is selected rather than polled continuously.
- **Name-Based Unit Protection & Categorization:** Protected critical units and domain categories are matched by unit name rather than `RefuseManualStop` or systemd slice properties.

---

## 🚀 Building & Installation

### Prerequisites

- **Rust** (`cargo` & `rustc`, Edition 2021)
- **Meson** (`>= 1.0`) & **Ninja**
- **GTK 4** & **Libadwaita** (`>= 1.6`)
- **systemd** (`systemctl` and `journalctl`)

### Build & Install

```fish
git clone https://github.com/yashG0/unitwatch.git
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

### Local Flatpak Build & Install

Requires `flatpak-builder`, `org.gnome.Platform//51`, `org.gnome.Sdk//51`, and `org.freedesktop.Sdk.Extension.rust-stable//26.08`.

```bash
flatpak-builder --user --install --force-clean /tmp/unitwatch-flatpak-build me.yashgaurkar.UnitWatch.json
flatpak run me.yashgaurkar.UnitWatch
```

---

## 📄 License

UnitWatch is free and open-source software licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See [COPYING](COPYING) for details.
