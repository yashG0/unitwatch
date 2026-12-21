/* cli.rs
 *
 * Headless CLI mode for UnitWatch.
 *
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use std::io::{self, IsTerminal, Write};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use gtk::glib;
use unitwatch_core::{
    fetch_recent_journal, inspect_unit, is_critical_unit, list_units, matches_journal_filter,
    run_unit_action, serialize_inspect_json, serialize_journal_entry_jsonl, serialize_journal_json,
    serialize_units_json, stream_journal_follow, JournalEntry, LogSeverity, SystemdUnitEntry,
    UnitAction, UnitCategory, UnitGroupBucket, UnitScope,
};

use crate::config::VERSION;

pub fn maybe_run(args: &[String]) -> Option<glib::ExitCode> {
    let first = args.get(1)?.as_str();
    let code = match first {
        "-h" | "--help" | "help" => {
            print_help();
            glib::ExitCode::SUCCESS
        }
        "-V" | "--version" | "version" => {
            println!("unitwatch {VERSION}");
            glib::ExitCode::SUCCESS
        }
        "list" => run_list(&args[2..]),
        "inspect" => run_inspect(&args[2..]),
        "logs" => run_logs(&args[2..]),
        "start" => run_action(UnitAction::Start, &args[2..]),
        "stop" => run_action(UnitAction::Stop, &args[2..]),
        "restart" => run_action(UnitAction::Restart, &args[2..]),
        "reload" => run_action(UnitAction::Reload, &args[2..]),
        _ => return None,
    };
    Some(code)
}

fn use_color() -> bool {
    io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
}

fn colorize(text: &str, ansi: &str, color: bool) -> String {
    if color {
        format!("\x1b[{ansi}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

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

fn format_cpu_usec(usec: u64) -> String {
    let ms = usec as f64 / 1000.0;
    if ms >= 1000.0 {
        format!("{:.2} s", ms / 1000.0)
    } else {
        format!("{ms:.1} ms")
    }
}

fn format_timestamp_hms(realtime_usec: Option<u64>) -> String {
    let Some(usec) = realtime_usec else {
        return "--:--:--".to_string();
    };
    let secs = (usec / 1_000_000) as i64;
    glib::DateTime::from_unix_local(secs)
        .ok()
        .and_then(|dt| dt.format("%H:%M:%S").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "--:--:--".to_string())
}

fn parse_severity(raw: &str) -> Result<LogSeverity, String> {
    match raw.to_ascii_lowercase().as_str() {
        "err" | "error" | "3" => Ok(LogSeverity::Error),
        "warn" | "warning" | "4" => Ok(LogSeverity::Warning),
        "notice" | "not" | "5" => Ok(LogSeverity::Notice),
        "info" | "6" => Ok(LogSeverity::Info),
        "debug" | "dbg" | "7" => Ok(LogSeverity::Debug),
        other => Err(format!(
            "invalid log level '{other}' (expected err, warn, notice, info, or debug)"
        )),
    }
}

fn usage_error(msg: &str) -> glib::ExitCode {
    eprintln!("error: {msg}\nRun 'unitwatch --help' for usage.");
    glib::ExitCode::from(2)
}

fn runtime_error(msg: &str) -> glib::ExitCode {
    eprintln!("error: {msg}");
    glib::ExitCode::FAILURE
}

fn print_help() {
    println!(
        "\
UnitWatch {VERSION} — Inspect systemd units, journal logs, and manage services

USAGE:
  unitwatch                         Launch the GTK 4 / Libadwaita GUI
  unitwatch list [OPTIONS]          List systemd units
  unitwatch inspect <UNIT> [OPTS]   Show state, PID, cgroup v2 metrics, and paths
  unitwatch logs <UNIT> [OPTIONS]   Show recent or live journalctl entries
  unitwatch start <UNIT> [OPTIONS]  Start a unit
  unitwatch stop <UNIT> [OPTIONS]   Stop a unit (refused for critical units)
  unitwatch restart <UNIT> [OPTS]   Restart a unit (refused for critical units)
  unitwatch reload <UNIT> [OPTIONS] Reload a unit
  unitwatch --help                  Print this help message
  unitwatch --version               Print version information

COMMON OPTIONS:
  --user                            Target user session units (default)
  --system                          Target system-wide units
  --json                            Emit machine-readable JSON output

LIST OPTIONS:
  --services                        Show only .service units
  --failed | --active | --inactive  Filter by status bucket
  --category <NAME>                 Filter by category substring
  --search <QUERY>                  Filter by unit name, sub-category, or description

LOGS OPTIONS:
  -n, --lines <COUNT>               Number of recent entries (default: 50)
  -f, --follow                      Stream new entries live (journalctl -f)
  --level <LEVEL>                   Minimum severity: err, warn, notice, info, debug
  --search <QUERY>                  Filter log message, process name, or PID

EXAMPLES:
  unitwatch list --failed --system
  unitwatch list --services --search pipewire
  unitwatch inspect pipewire.service --json
  unitwatch logs pipewire.service -n 25 --level warn
  unitwatch logs nginx.service --system -f
  unitwatch restart ollama.service"
    );
}

fn run_list(args: &[String]) -> glib::ExitCode {
    let mut scope = UnitScope::User;
    let mut services_only = false;
    let mut bucket_filter: Option<UnitGroupBucket> = None;
    let mut category_query: Option<String> = None;
    let mut search_query = String::new();
    let mut json_output = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--system" => scope = UnitScope::System,
            "--user" => scope = UnitScope::User,
            "--services" => services_only = true,
            "--all" => services_only = false,
            "--failed" => bucket_filter = Some(UnitGroupBucket::Failed),
            "--active" => bucket_filter = Some(UnitGroupBucket::Active),
            "--inactive" => bucket_filter = Some(UnitGroupBucket::Inactive),
            "--json" => json_output = true,
            "--category" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_error("missing value for --category");
                };
                category_query = Some(val.to_lowercase());
            }
            "--search" | "-s" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_error("missing value for --search");
                };
                search_query = val.to_lowercase();
            }
            "-h" | "--help" => {
                print_help();
                return glib::ExitCode::SUCCESS;
            }
            other => return usage_error(&format!("unknown option '{other}' for 'list'")),
        }
        i += 1;
    }

    let units = match list_units(scope) {
        Ok(u) => u,
        Err(e) => return runtime_error(&e),
    };

    let mut filtered: Vec<SystemdUnitEntry> = units
        .into_iter()
        .filter(|u| {
            if services_only && !u.unit.ends_with(".service") {
                return false;
            }
            if let Some(bucket) = bucket_filter {
                if u.bucket() != bucket {
                    return false;
                }
            }
            if let Some(cat) = &category_query {
                if !UnitCategory::classify(&u.unit, scope)
                    .label()
                    .to_lowercase()
                    .contains(cat)
                {
                    return false;
                }
            }
            if !search_query.is_empty() {
                let sub = UnitCategory::subcategory(&u.unit).to_lowercase();
                let matches = u.unit.to_lowercase().contains(&search_query)
                    || u.description.to_lowercase().contains(&search_query)
                    || sub.contains(&search_query);
                if !matches {
                    return false;
                }
            }
            true
        })
        .collect();

    filtered.sort_by(|a, b| a.unit.cmp(&b.unit));

    if json_output {
        return match serialize_units_json(&filtered) {
            Ok(out) => {
                println!("{out}");
                glib::ExitCode::SUCCESS
            }
            Err(e) => runtime_error(&format!("failed to serialize units: {e}")),
        };
    }

    let color = use_color();
    if filtered.is_empty() {
        println!("No matching units.");
        return glib::ExitCode::SUCCESS;
    }

    let groups = [
        (UnitGroupBucket::Failed, "Failed"),
        (UnitGroupBucket::Active, "Active"),
        (UnitGroupBucket::Inactive, "Inactive"),
    ];

    let mut first_group = true;
    for (bucket, label) in groups {
        let items: Vec<&SystemdUnitEntry> =
            filtered.iter().filter(|u| u.bucket() == bucket).collect();
        if items.is_empty() {
            continue;
        }
        if !first_group {
            println!();
        }
        first_group = false;

        let heading = format!("{label} ({})", items.len());
        let heading_styled = match bucket {
            UnitGroupBucket::Failed => colorize(&heading, "1;31", color),
            UnitGroupBucket::Active => colorize(&heading, "1;32", color),
            UnitGroupBucket::Inactive => colorize(&heading, "1;90", color),
        };
        println!("{heading_styled}");

        for unit in items {
            let badge = match bucket {
                UnitGroupBucket::Failed => colorize("FAILED  ", "31", color),
                UnitGroupBucket::Active => colorize("ACTIVE  ", "32", color),
                UnitGroupBucket::Inactive => colorize("INACTIVE", "90", color),
            };
            let cat = UnitCategory::subcategory(&unit.unit);
            println!("  {badge}  {:<42}  {}", unit.unit, colorize(cat, "2", color));
        }
    }

    glib::ExitCode::SUCCESS
}

fn run_inspect(args: &[String]) -> glib::ExitCode {
    let mut scope = UnitScope::User;
    let mut json_output = false;
    let mut unit_name: Option<String> = None;

    for arg in args {
        match arg.as_str() {
            "--system" => scope = UnitScope::System,
            "--user" => scope = UnitScope::User,
            "--json" => json_output = true,
            "-h" | "--help" => {
                print_help();
                return glib::ExitCode::SUCCESS;
            }
            s if s.starts_with('-') => {
                return usage_error(&format!("unknown option '{s}' for 'inspect'"));
            }
            s => {
                if unit_name.is_some() {
                    return usage_error("expected a single <UNIT> argument");
                }
                unit_name = Some(s.to_string());
            }
        }
    }

    let Some(unit) = unit_name else {
        return usage_error("missing required <UNIT> argument for 'inspect'");
    };

    let (props, cgroup) = match inspect_unit(scope, &unit) {
        Ok(res) => res,
        Err(e) => return runtime_error(&e),
    };

    if json_output {
        return match serialize_inspect_json(scope, &unit, &props, &cgroup) {
            Ok(out) => {
                println!("{out}");
                glib::ExitCode::SUCCESS
            }
            Err(e) => runtime_error(&format!("failed to serialize unit properties: {e}")),
        };
    }

    let color = use_color();
    let scope_label = match scope {
        UnitScope::User => "user",
        UnitScope::System => "system",
    };
    let cat = UnitCategory::classify(&unit, scope).label();
    let subcat = UnitCategory::subcategory(&unit);
    let state_raw = format!("{} ({})", props.active_state, props.sub_state);
    let state = if props.active_state.eq_ignore_ascii_case("failed") {
        colorize(&state_raw, "31", color)
    } else if props.active_state.eq_ignore_ascii_case("active") {
        colorize(&state_raw, "32", color)
    } else {
        colorize(&state_raw, "90", color)
    };
    let mem = cgroup
        .memory_current_bytes
        .map(format_bytes)
        .unwrap_or_else(|| "n/a".to_string());
    let cpu = cgroup
        .cpu_usage_usec
        .map(format_cpu_usec)
        .unwrap_or_else(|| "n/a".to_string());
    let fragment = props
        .fragment_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "(none)".to_string());
    let cgroup_path = if props.control_group.is_empty() {
        "(none)"
    } else {
        &props.control_group
    };
    let protected = if is_critical_unit(&unit, scope) {
        colorize("yes (Stop/Restart guarded)", "33", color)
    } else {
        "no".to_string()
    };

    println!("{}", colorize(&unit, "1", color));
    println!("  {:<14} {}", "Scope:", scope_label);
    println!("  {:<14} {}", "State:", state);
    println!("  {:<14} {} > {}", "Category:", cat, subcat);
    if !props.description.is_empty() {
        println!("  {:<14} {}", "Description:", props.description);
    }
    println!("  {:<14} {}", "MainPID:", props.main_pid);
    println!("  {:<14} {}", "Memory:", mem);
    println!("  {:<14} {}", "CPU Time:", cpu);
    println!("  {:<14} {}", "Unit File:", fragment);
    println!("  {:<14} {}", "Cgroup:", cgroup_path);
    println!("  {:<14} {}", "Protected:", protected);

    glib::ExitCode::SUCCESS
}

fn print_journal_entry(entry: &JournalEntry, color: bool) {
    let ts = format_timestamp_hms(entry.realtime_usec);
    let sev = match entry.severity {
        LogSeverity::Error => colorize("ERR ", "1;31", color),
        LogSeverity::Warning => colorize("WARN", "1;33", color),
        LogSeverity::Notice => colorize("NOT ", "36", color),
        LogSeverity::Info => colorize("INFO", "32", color),
        LogSeverity::Debug => colorize("DBG ", "90", color),
    };
    let pid = entry
        .pid
        .map(|p| colorize(&format!("[{p}]"), "2", color))
        .unwrap_or_default();
    let comm = entry
        .comm
        .as_deref()
        .map(|c| format!(" {c}"))
        .unwrap_or_default();
    println!("{} [{sev}]{pid}{comm}: {}", colorize(&ts, "2", color), entry.message);
}

fn run_logs(args: &[String]) -> glib::ExitCode {
    let mut scope = UnitScope::User;
    let mut limit: usize = 50;
    let mut follow = false;
    let mut min_severity: Option<LogSeverity> = None;
    let mut query = String::new();
    let mut json_output = false;
    let mut unit_name: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--system" => scope = UnitScope::System,
            "--user" => scope = UnitScope::User,
            "-f" | "--follow" => follow = true,
            "--json" => json_output = true,
            "-n" | "--lines" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_error("missing value for --lines");
                };
                match val.parse::<usize>() {
                    Ok(n) => limit = n,
                    Err(_) => return usage_error(&format!("invalid line count '{val}'")),
                }
            }
            "--level" | "--severity" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_error("missing value for --level");
                };
                match parse_severity(val) {
                    Ok(s) => min_severity = Some(s),
                    Err(e) => return usage_error(&e),
                }
            }
            "--search" | "-s" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_error("missing value for --search");
                };
                query = val.to_string();
            }
            "-h" | "--help" => {
                print_help();
                return glib::ExitCode::SUCCESS;
            }
            s if s.starts_with('-') => {
                return usage_error(&format!("unknown option '{s}' for 'logs'"));
            }
            s => {
                if unit_name.is_some() {
                    return usage_error("expected a single <UNIT> argument");
                }
                unit_name = Some(s.to_string());
            }
        }
        i += 1;
    }

    let Some(unit) = unit_name else {
        return usage_error("missing required <UNIT> argument for 'logs'");
    };

    let color = use_color();

    if limit > 0 {
        let entries = match fetch_recent_journal(scope, &unit, limit) {
            Ok(e) => e,
            Err(e) => return runtime_error(&e),
        };
        let filtered: Vec<JournalEntry> = entries
            .into_iter()
            .filter(|e| matches_journal_filter(e, min_severity, &query))
            .collect();

        if json_output {
            if follow {
                for entry in &filtered {
                    if let Ok(line) = serialize_journal_entry_jsonl(entry) {
                        println!("{line}");
                    }
                }
            } else {
                match serialize_journal_json(&filtered) {
                    Ok(out) => println!("{out}"),
                    Err(e) => return runtime_error(&format!("failed to serialize logs: {e}")),
                }
            }
        } else if filtered.is_empty() && !follow {
            println!("(No matching journal entries)");
        } else {
            for entry in &filtered {
                print_journal_entry(entry, color);
            }
        }
    }

    if follow {
        let _ = io::stdout().flush();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let child_slot = Arc::new(Mutex::new(None));
        if let Err(e) = stream_journal_follow(scope, &unit, stop_flag, child_slot, |entry| {
            if !matches_journal_filter(&entry, min_severity, &query) {
                return;
            }
            if json_output {
                if let Ok(line) = serialize_journal_entry_jsonl(&entry) {
                    println!("{line}");
                }
            } else {
                print_journal_entry(&entry, color);
            }
            let _ = io::stdout().flush();
        }) {
            return runtime_error(&e);
        }
    }

    glib::ExitCode::SUCCESS
}

fn run_action(action: UnitAction, args: &[String]) -> glib::ExitCode {
    let mut scope = UnitScope::User;
    let mut unit_name: Option<String> = None;

    for arg in args {
        match arg.as_str() {
            "--system" => scope = UnitScope::System,
            "--user" => scope = UnitScope::User,
            "-h" | "--help" => {
                print_help();
                return glib::ExitCode::SUCCESS;
            }
            s if s.starts_with('-') => {
                return usage_error(&format!("unknown option '{s}' for '{}'", action.subcommand()));
            }
            s => {
                if unit_name.is_some() {
                    return usage_error("expected a single <UNIT> argument");
                }
                unit_name = Some(s.to_string());
            }
        }
    }

    let Some(unit) = unit_name else {
        return usage_error(&format!(
            "missing required <UNIT> argument for '{}'",
            action.subcommand()
        ));
    };

    match run_unit_action(scope, &unit, action) {
        Ok(msg) => {
            println!("{msg}");
            glib::ExitCode::SUCCESS
        }
        Err(e) => runtime_error(&e),
    }
}
