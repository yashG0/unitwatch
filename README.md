<div align="center">
  <img src="data/icons/hicolor/scalable/apps/me.yashgaurkar.UnitWatch.svg" alt="UnitWatch Logo" width="96" height="96" />
  <h1>UnitWatch</h1>
  <p><strong>A native GNOME utility for inspecting systemd units, streaming journal logs, and managing service lifecycles.</strong></p>

  <p>
    <a href="https://github.com/yashG0/unitwatch/releases"><img src="https://img.shields.io/badge/release-v1.2.2-1c9c8f" alt="Release v1.2.2" /></a>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-Edition%202021-orange?logo=rust" alt="Rust Edition 2021" /></a>
    <a href="https://gtk.org/"><img src="https://img.shields.io/badge/GTK-4-4A86CF?logo=gtk" alt="GTK 4" /></a>
    <a href="https://gnome.pages.gitlab.gnome.org/libadwaita/"><img src="https://img.shields.io/badge/Libadwaita-1.6-1C71D8?logo=gnome" alt="Libadwaita 1.6" /></a>
    <a href="https://mesonbuild.com/"><img src="https://img.shields.io/badge/Build-Meson%20%2B%20Cargo-2EC27E" alt="Meson + Cargo" /></a>
    <a href="COPYING"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later" /></a>
  </p>

  <p>
    <a href="#screenshots">Screenshots</a> ·
    <a href="#features">Features</a> ·
    <a href="#cli-usage">CLI</a> ·
    <a href="#installation">Installation</a> ·
    <a href="#architecture">Architecture</a> ·
    <a href="#scope--permissions">Permissions</a> ·
    <a href="#license">License</a>
  </p>
</div>

**UnitWatch** (`me.yashgaurkar.UnitWatch`) is a fast, native desktop application built with **Rust**, **GTK 4**, and **Libadwaita**. It brings together `--user` and system unit browsing, point-in-time cgroup v2 resource snapshots, live `journalctl` log streaming, and guarded `systemctl` controls inside an adaptive split-view interface.

---

## Screenshots

<p align="center">
  <img src="assets/ss/inspector.png" alt="UnitWatch inspecting pipewire.service with cgroup v2 metrics and journal logs" width="90%" />
</p>

| Search & Inactive State | Adaptive Unit Browser | About Dialog |
| :---: | :---: | :---: |
| <img src="assets/ss/search.png" alt="Searching for podman.service in UnitWatch" width="100%" /> | <img src="assets/ss/browser.png" alt="UnitWatch adaptive split-view browser" width="100%" /> | <img src="assets/ss/about.png" alt="UnitWatch About dialog" width="100%" /> |

---

## Features

- **User & System Scope Switching** — Toggle between `--user` session units and system-wide units from the sidebar header bar.
- **Categorized Unit Browser** — Groups units into **Failed**, **Active**, and **Inactive** buckets with status pills, **Services** vs. **All** filtering, domain categories (*Session & Desktop*, *System & Daemons*, *Services*, *Sockets & Timers*, *Storage & Devices*, *Other Units*), and instant search across names, sub-categories, and descriptions.
- **Unit & Cgroup v2 Inspector** — Displays active/sub-state, category hierarchy, unit file path, cgroup path, `MainPID`, current cgroup memory (`memory.current`), and cumulative CPU time (`cpu.stat`) on selection.
- **Live Journal Viewer** — Loads recent `journalctl --all -o json` entries with local `HH:MM:SS` timestamps, severity tags (`ERR`, `WARN`, `NOT`, `INFO`, `DBG`), process name, and PID. Supports minimum severity filtering, text search, buffer clear, and **Follow** (`journalctl -f`) backed by a 5,000-entry bounded buffer with clean child-process shutdown.
- **Guarded Lifecycle Controls** — Execute **Start**, **Stop**, **Restart**, and **Reload** actions. Destructive actions (**Stop** / **Restart**) require confirmation via `AdwAlertDialog` and are disabled and refused for units on the built-in critical-unit list.
- **Headless CLI Mode** — Use `unitwatch` straight from your terminal (`list`, `inspect`, `logs`, `start`, `stop`, `restart`, `reload`) with `--system`, `--json`, `-f` live streaming, severity filtering, and TTY-aware colors—no GUI required.
- **Flatpak & AppImage Ready** — Automatically detects Flatpak (`/.flatpak-info`) to route host commands via `flatpak-spawn --host`, and honors `APPDIR` for relocatable AppImage resources and locales.

---

## CLI Usage

Run `unitwatch` with no arguments to launch the GUI, or invoke subcommands directly from a terminal, SSH session, or script:

```bash
unitwatch list [OPTIONS]          # List systemd units (bucketed by state)
unitwatch inspect <UNIT> [OPTS]   # State, PID, cgroup v2 metrics, paths & guard status
unitwatch logs <UNIT> [OPTIONS]   # Recent or live journalctl entries
unitwatch start <UNIT> [OPTIONS]  # Start a unit
unitwatch stop <UNIT> [OPTIONS]   # Stop a unit (blocked for critical units)
unitwatch restart <UNIT> [OPTS]   # Restart a unit (blocked for critical units)
unitwatch reload <UNIT> [OPTIONS] # Reload a unit
```

### Common Flags

| Flag | Commands | Description |
| :--- | :--- | :--- |
| `--user` / `--system` | all | Target user session units (default) or system-wide units |
| `--json` | `list`, `inspect`, `logs` | Emit machine-readable JSON (JSONL when combined with `logs -f`) |
| `--services` / `--all` | `list` | Filter to `.service` units or show all unit types |
| `--failed` / `--active` / `--inactive` | `list` | Filter by status bucket |
| `--category <NAME>` | `list` | Filter by domain category substring |
| `--search <QUERY>` | `list`, `logs` | Filter units or log messages, process names, and PIDs |
| `-n, --lines <COUNT>` | `logs` | Number of recent entries to fetch (default: `50`) |
| `-f, --follow` | `logs` | Stream new log entries live (`journalctl -f`) |
| `--level <LEVEL>` | `logs` | Minimum severity: `err`, `warn`, `notice`, `info`, or `debug` |

### Examples

```bash
# List failed system units
unitwatch list --system --failed

# Search user services and emit JSON for scripting
unitwatch list --services --search pipewire --json

# Inspect state, cgroup v2 memory/CPU, and critical-unit guard status
unitwatch inspect pipewire.service

# Show the last 25 warnings or errors, or follow logs live
unitwatch logs pipewire.service -n 25 --level warn
unitwatch logs nginx.service --system -f

# Guarded lifecycle actions (critical units are refused with exit code 1)
unitwatch restart ollama.service
```

> **Exit codes:** `0` on success, `1` on runtime or critical-unit guard refusal, `2` on invalid CLI arguments. Set `NO_COLOR=1` to disable ANSI colors when needed.
> **Flatpak CLI:** `flatpak run me.yashgaurkar.UnitWatch list --failed --system` works out of the box via `flatpak-spawn --host`.

---

## Installation

### Prebuilt Releases

Download the latest binaries from [GitHub Releases](https://github.com/yashG0/unitwatch/releases).

#### Standalone CLI *(Servers / Headless)*

A tiny **~830 KB** binary (`unitwatch-cli`) with **zero GTK, GLib, Wayland, or X11 dependencies**—ideal for cloud VMs, containers, and SSH boxes.

```bash
chmod +x unitwatch-cli-v1.2.2-x86_64
sudo mv unitwatch-cli-v1.2.2-x86_64 /usr/local/bin/unitwatch-cli
unitwatch-cli list --system --failed
```

Or compile just the CLI from source:

```bash
cargo build --release -p unitwatch-cli
```

#### Flatpak Bundle *(Desktop — Recommended)*

Requires the `org.gnome.Platform//51` runtime (Flatpak will prompt to install it if missing).

```bash
flatpak install --user UnitWatch-v1.2.2-x86_64.flatpak
flatpak run me.yashgaurkar.UnitWatch
```

#### AppImage

> **Note:** The AppImage bundles UnitWatch, its GResource, GSettings schemas, and icon, and expects **GTK 4** and **Libadwaita** to be available on the host system. On distributions without compatible system libraries, use the Flatpak bundle.

```bash
chmod +x UnitWatch-v1.2.2-x86_64.AppImage
./UnitWatch-v1.2.2-x86_64.AppImage
```

---

### Build from Source

#### Prerequisites

- **Rust** (`cargo` & `rustc`, Edition 2021)
- **Meson** (`>= 1.0`) & **Ninja**
- **GTK 4** & **Libadwaita** (`>= 1.6`)
- **systemd** (`systemctl` and `journalctl`)

#### Native Build & Install (Meson)

```bash
git clone https://github.com/yashG0/unitwatch.git
cd unitwatch
meson setup _build --prefix=/usr/local
meson compile -C _build
sudo meson install -C _build
unitwatch
```

#### Build a Local Flatpak Bundle

Requires `flatpak-builder`, `org.gnome.Platform//51`, `org.gnome.Sdk//51`, and `org.freedesktop.Sdk.Extension.rust-stable//26.08`.

```bash
flatpak-builder --user --force-clean --repo=/tmp/unitwatch-flatpak-repo /tmp/unitwatch-flatpak-build me.yashgaurkar.UnitWatch.json
flatpak build-bundle /tmp/unitwatch-flatpak-repo dist/UnitWatch-v1.2.2-x86_64.flatpak me.yashgaurkar.UnitWatch
```

#### Run Tests

```bash
cargo test --workspace
```

---

## Architecture

UnitWatch separates headless `systemctl`, `journalctl`, and `/sys/fs/cgroup` logic (`unitwatch-core`) from the GTK 4 / Libadwaita frontend (`src/`):

```mermaid
flowchart LR
    subgraph UI["GTK 4 + Libadwaita Frontend (src/)"]
        App["AdwApplication\n(me.yashgaurkar.UnitWatch)"]
        Win["UnitwatchWindow\n(Filters, Inspector, Logs)"]
    end

    subgraph Core["unitwatch-core (crates/core)"]
        Units["Unit Lister & Classifier\n(Scope, Bucket, Category)"]
        Inspect["Property & Cgroup Reader\n(PID, Memory, CPU, Fragment)"]
        Journal["Journal Reader & Follower\n(--all JSON, Severity & Text Filters)"]
        Actions["Guarded Lifecycle Runner\n(Protected List + systemctl)"]
    end

    subgraph OS["systemd & Linux Kernel"]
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

### Project Structure

```text
unitwatch/
├── Cargo.toml                    # Cargo workspace root
├── meson.build                   # Meson build orchestrator
├── me.yashgaurkar.UnitWatch.json # Flatpak manifest
├── crates/
│   ├── cli/                      # unitwatch-cli: zero-GUI headless server binary
│   └── core/                     # unitwatch-core: systemctl, journalctl, cgroup v2 & guards
├── data/                         # .desktop entry, AppStream metainfo, GSettings schema & icons
├── po/                           # Gettext translations
└── src/                          # GTK 4 + Libadwaita app & window controller
```

---

## Scope & Permissions

| Area | Behavior |
| :--- | :--- |
| **User Scope (`--user`)** | Inspects and manages your session units without elevated privileges. |
| **System Scope** | Reads unit state, cgroup v2 snapshots, and journal logs subject to host permissions (e.g., `systemd-journal`). Lifecycle actions run `systemctl` as your user and succeed only if authorized. |
| **Flatpak Sandbox** | Requests `--talk-name=org.freedesktop.Flatpak` (to run host `systemctl` / `journalctl` via `flatpak-spawn --watch-bus --host`) and `--filesystem=/sys/fs/cgroup:ro` (for cgroup v2 metrics). **Because `--talk-name=org.freedesktop.Flatpak` allows running arbitrary host commands, the Flatpak sandbox provides little isolation.** |
| **Critical Unit Guard** | **Stop** and **Restart** on protected services and sockets (resolved to canonical unit IDs; globs rejected) are disabled in the UI and refused by `unitwatch-core`. This is a **name-based safety rail, not a security boundary**—stopping a slice or target can still affect protected services. |

---

## Known Limitations

- **Flathub Publishing:** The Flatpak manifest builds cleanly locally, but offline vendored Cargo sources (`cargo-sources.json`) for Flathub are not yet configured.
- **AppImage Dependencies:** The AppImage does not bundle GTK 4 / Libadwaita shared libraries; use the Flatpak bundle if host libraries differ.
- **Point-in-Time Cgroup Metrics:** Memory and cumulative CPU time are read once when a unit is selected rather than polled continuously.
- **GUI Follow Gap:** The GUI loads recent log history and starts **Follow** (`journalctl -f`) as two separate processes, so lines emitted between them can be missed. (The CLI `logs -f` command uses a single `journalctl -n <limit> -f` process.)
- **Name-Based Unit Protection & Categorization:** Critical units and domain categories are matched by canonical unit name rather than `RefuseManualStop` or systemd slice properties. Stopping a slice or target can still affect protected services.

---

## License

UnitWatch is free and open-source software licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See [COPYING](COPYING) for details.
