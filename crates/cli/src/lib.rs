/* lib.rs
 *
 * Zero-GUI headless CLI for UnitWatch.
 *
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use unitwatch_core::{
    fetch_recent_journal, inspect_unit, is_critical_unit, list_units, matches_journal_filter,
    run_unit_action, serialize_inspect_json, serialize_journal_entry_jsonl, serialize_journal_json,
    serialize_units_json, stream_journal_follow, JournalEntry, LogSeverity, SystemdUnitEntry,
    UnitAction, UnitCategory, UnitGroupBucket, UnitScope,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteStatus {
    Ok,
    BrokenPipe,
    Error,
}

impl WriteStatus {
    fn exit_code(self) -> u8 {
        match self {
            Self::Ok | Self::BrokenPipe => 0,
            Self::Error => 1,
        }
    }
}

fn write_stdout_line(line: &str) -> WriteStatus {
    let mut out = io::stdout().lock();
    match writeln!(out, "{line}") {
        Ok(()) => WriteStatus::Ok,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => WriteStatus::BrokenPipe,
        Err(e) => {
            eprintln!("error: failed to write to stdout: {e}");
            WriteStatus::Error
        }
    }
}

fn flush_stdout() -> WriteStatus {
    let mut out = io::stdout().lock();
    match out.flush() {
        Ok(()) => WriteStatus::Ok,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => WriteStatus::BrokenPipe,
        Err(e) => {
            eprintln!("error: failed to flush stdout: {e}");
            WriteStatus::Error
        }
    }
}

pub fn maybe_run(args: &[String], version: &str, prog_name: &str) -> Option<u8> {
    let first = args.get(1)?.as_str();
    let code = match first {
        "-h" | "--help" | "help" => print_help(version, prog_name, true).exit_code(),
        "-V" | "--version" | "version" => {
            write_stdout_line(&format!("{prog_name} {version}")).exit_code()
        }
        "list" => run_list(&args[2..], version, prog_name),
        "inspect" => run_inspect(&args[2..], version, prog_name),
        "logs" => run_logs(&args[2..], version, prog_name),
        "start" => run_action(UnitAction::Start, &args[2..], version, prog_name),
        "stop" => run_action(UnitAction::Stop, &args[2..], version, prog_name),
        "restart" => run_action(UnitAction::Restart, &args[2..], version, prog_name),
        "reload" => run_action(UnitAction::Reload, &args[2..], version, prog_name),
        _ => return None,
    };
    Some(code)
}

pub fn run_standalone(args: &[String], version: &str) -> u8 {
    if args.len() <= 1 {
        return print_help(version, "unitwatch-cli", false).exit_code();
    }
    match maybe_run(args, version, "unitwatch-cli") {
        Some(code) => code,
        None => usage_error(&format!("unknown command '{}'", args[1]), "unitwatch-cli"),
    }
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

#[cfg(unix)]
fn format_timestamp_hms(realtime_usec: Option<u64>) -> String {
    #[repr(C)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: isize,
        tm_zone: *const u8,
    }

    extern "C" {
        fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    }

    let Some(usec) = realtime_usec else {
        return "--:--:--".to_string();
    };
    let secs = (usec / 1_000_000) as i64;
    let mut tm = Tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    };
    // SAFETY: `secs` and `tm` are valid pointers for the duration of the call.
    let ptr = unsafe { localtime_r(&secs, &mut tm) };
    if ptr.is_null() {
        "--:--:--".to_string()
    } else {
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

#[cfg(not(unix))]
fn format_timestamp_hms(realtime_usec: Option<u64>) -> String {
    let Some(usec) = realtime_usec else {
        return "--:--:--".to_string();
    };
    let secs = (usec / 1_000_000) % 86_400;
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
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

fn usage_error(msg: &str, prog_name: &str) -> u8 {
    eprintln!("error: {msg}\nRun '{prog_name} --help' for usage.");
    2
}

fn runtime_error(msg: &str) -> u8 {
    eprintln!("error: {msg}");
    1
}

fn print_help(version: &str, prog_name: &str, show_gui_line: bool) -> WriteStatus {
    let gui_line = if show_gui_line {
        format!("  {prog_name:<28} Launch the GTK 4 / Libadwaita GUI\n")
    } else {
        String::new()
    };
    write_stdout_line(&format!(
        "\
UnitWatch {version} — Inspect systemd units, journal logs, and manage services

USAGE:
{gui_line}  {prog_name} list [OPTIONS]          List systemd units
  {prog_name} inspect <UNIT> [OPTS]   Show state, PID, cgroup v2 metrics, and paths
  {prog_name} logs <UNIT> [OPTIONS]   Show recent or live journalctl entries
  {prog_name} start <UNIT> [OPTIONS]  Start a unit
  {prog_name} stop <UNIT> [OPTIONS]   Stop a unit (refused for critical units)
  {prog_name} restart <UNIT> [OPTS]   Restart a unit (refused for critical units)
  {prog_name} reload <UNIT> [OPTIONS] Reload a unit
  {prog_name} --help                  Print this help message
  {prog_name} --version               Print version information

COMMON OPTIONS:
  --user                            Target user session units (default)
  --system                          Target system-wide units
  --json                            Emit machine-readable JSON output

LIST OPTIONS:
  --services                        Show only .service units
  --all                             Show all unit types (default)
  --failed | --active | --inactive  Filter by status bucket
  --category <NAME>                 Filter by category substring
  --search <QUERY>                  Filter by unit name, sub-category, or description

LOGS OPTIONS:
  -n, --lines <COUNT>               Number of recent entries (default: 50)
  -f, --follow                      Stream new entries live (journalctl -f)
  --level <LEVEL>                   Minimum severity: err, warn, notice, info, debug
  --search <QUERY>                  Filter log message, process name, or PID

EXAMPLES:
  {prog_name} list --failed --system
  {prog_name} list --services --search pipewire
  {prog_name} inspect pipewire.service --json
  {prog_name} logs pipewire.service -n 25 --level warn
  {prog_name} logs nginx.service --system -f
  {prog_name} restart ollama.service"
    ))
}

fn run_list(args: &[String], version: &str, prog_name: &str) -> u8 {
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
                    return usage_error("missing value for --category", prog_name);
                };
                category_query = Some(val.to_lowercase());
            }
            "--search" | "-s" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_error("missing value for --search", prog_name);
                };
                search_query = val.to_lowercase();
            }
            "-h" | "--help" => {
                return print_help(version, prog_name, prog_name == "unitwatch").exit_code();
            }
            other => {
                return usage_error(&format!("unknown option '{other}' for 'list'"), prog_name);
            }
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
            Ok(out) => write_stdout_line(&out).exit_code(),
            Err(e) => runtime_error(&format!("failed to serialize units: {e}")),
        };
    }

    let color = use_color();
    if filtered.is_empty() {
        return write_stdout_line("No matching units.").exit_code();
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
            let status = write_stdout_line("");
            if status != WriteStatus::Ok {
                return status.exit_code();
            }
        }
        first_group = false;

        let heading = format!("{label} ({})", items.len());
        let heading_styled = match bucket {
            UnitGroupBucket::Failed => colorize(&heading, "1;31", color),
            UnitGroupBucket::Active => colorize(&heading, "1;32", color),
            UnitGroupBucket::Inactive => colorize(&heading, "1;90", color),
        };
        let status = write_stdout_line(&heading_styled);
        if status != WriteStatus::Ok {
            return status.exit_code();
        }

        for unit in items {
            let badge = match bucket {
                UnitGroupBucket::Failed => colorize("FAILED  ", "31", color),
                UnitGroupBucket::Active => colorize("ACTIVE  ", "32", color),
                UnitGroupBucket::Inactive => colorize("INACTIVE", "90", color),
            };
            let cat = UnitCategory::subcategory(&unit.unit);
            let status = write_stdout_line(&format!(
                "  {badge}  {:<42}  {}",
                unit.unit,
                colorize(cat, "2", color)
            ));
            if status != WriteStatus::Ok {
                return status.exit_code();
            }
        }
    }

    0
}

fn run_inspect(args: &[String], version: &str, prog_name: &str) -> u8 {
    let mut scope = UnitScope::User;
    let mut json_output = false;
    let mut unit_name: Option<String> = None;

    for arg in args {
        match arg.as_str() {
            "--system" => scope = UnitScope::System,
            "--user" => scope = UnitScope::User,
            "--json" => json_output = true,
            "-h" | "--help" => {
                return print_help(version, prog_name, prog_name == "unitwatch").exit_code();
            }
            s if s.starts_with('-') => {
                return usage_error(&format!("unknown option '{s}' for 'inspect'"), prog_name);
            }
            s => {
                if unit_name.is_some() {
                    return usage_error("expected a single <UNIT> argument", prog_name);
                }
                unit_name = Some(s.to_string());
            }
        }
    }

    let Some(unit) = unit_name else {
        return usage_error("missing required <UNIT> argument for 'inspect'", prog_name);
    };

    let (props, cgroup) = match inspect_unit(scope, &unit) {
        Ok(res) => res,
        Err(e) => return runtime_error(&e),
    };

    if json_output {
        return match serialize_inspect_json(scope, &unit, &props, &cgroup) {
            Ok(out) => write_stdout_line(&out).exit_code(),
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

    let mut lines = vec![
        colorize(&unit, "1", color),
        format!("  {:<14} {}", "Scope:", scope_label),
        format!("  {:<14} {}", "State:", state),
        format!("  {:<14} {} > {}", "Category:", cat, subcat),
    ];
    if !props.description.is_empty() {
        lines.push(format!("  {:<14} {}", "Description:", props.description));
    }
    lines.extend([
        format!("  {:<14} {}", "MainPID:", props.main_pid),
        format!("  {:<14} {}", "Memory:", mem),
        format!("  {:<14} {}", "CPU Time:", cpu),
        format!("  {:<14} {}", "Unit File:", fragment),
        format!("  {:<14} {}", "Cgroup:", cgroup_path),
        format!("  {:<14} {}", "Protected:", protected),
    ]);
    for line in lines {
        let status = write_stdout_line(&line);
        if status != WriteStatus::Ok {
            return status.exit_code();
        }
    }

    0
}

fn print_journal_entry(entry: &JournalEntry, color: bool) -> WriteStatus {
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
    write_stdout_line(&format!(
        "{} [{sev}]{pid}{comm}: {}",
        colorize(&ts, "2", color),
        entry.message
    ))
}

fn run_logs(args: &[String], version: &str, prog_name: &str) -> u8 {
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
                    return usage_error("missing value for --lines", prog_name);
                };
                match val.parse::<usize>() {
                    Ok(n) => limit = n,
                    Err(_) => {
                        return usage_error(&format!("invalid line count '{val}'"), prog_name)
                    }
                }
            }
            "--level" | "--severity" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_error("missing value for --level", prog_name);
                };
                match parse_severity(val) {
                    Ok(s) => min_severity = Some(s),
                    Err(e) => return usage_error(&e, prog_name),
                }
            }
            "--search" | "-s" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_error("missing value for --search", prog_name);
                };
                query = val.to_string();
            }
            "-h" | "--help" => {
                return print_help(version, prog_name, prog_name == "unitwatch").exit_code();
            }
            s if s.starts_with('-') => {
                return usage_error(&format!("unknown option '{s}' for 'logs'"), prog_name);
            }
            s => {
                if unit_name.is_some() {
                    return usage_error("expected a single <UNIT> argument", prog_name);
                }
                unit_name = Some(s.to_string());
            }
        }
        i += 1;
    }

    let Some(unit) = unit_name else {
        return usage_error("missing required <UNIT> argument for 'logs'", prog_name);
    };

    let color = use_color();

    if follow {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_cb = Arc::clone(&stop_flag);
        let write_exit = Arc::new(Mutex::new(0u8));
        let write_exit_cb = Arc::clone(&write_exit);
        let child_slot = Arc::new(Mutex::new(None));
        if let Err(e) = stream_journal_follow(scope, &unit, limit, stop_flag, child_slot, |entry| {
            if !matches_journal_filter(&entry, min_severity, &query) {
                return;
            }
            let status = if json_output {
                serialize_journal_entry_jsonl(&entry)
                    .map(|line| write_stdout_line(&line))
                    .unwrap_or(WriteStatus::Ok)
            } else {
                print_journal_entry(&entry, color)
            };
            let status = if status == WriteStatus::Ok {
                flush_stdout()
            } else {
                status
            };
            if status != WriteStatus::Ok {
                if let Ok(mut code) = write_exit_cb.lock() {
                    *code = status.exit_code();
                }
                stop_for_cb.store(true, Ordering::Relaxed);
            }
        }) {
            return runtime_error(&e);
        }
        return write_exit.lock().map(|c| *c).unwrap_or(0);
    }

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
            match serialize_journal_json(&filtered) {
                Ok(out) => return write_stdout_line(&out).exit_code(),
                Err(e) => return runtime_error(&format!("failed to serialize logs: {e}")),
            }
        } else if filtered.is_empty() {
            return write_stdout_line("(No matching journal entries)").exit_code();
        } else {
            for entry in &filtered {
                let status = print_journal_entry(entry, color);
                if status != WriteStatus::Ok {
                    return status.exit_code();
                }
            }
        }
    }

    0
}

fn run_action(action: UnitAction, args: &[String], version: &str, prog_name: &str) -> u8 {
    let mut scope = UnitScope::User;
    let mut unit_name: Option<String> = None;

    for arg in args {
        match arg.as_str() {
            "--system" => scope = UnitScope::System,
            "--user" => scope = UnitScope::User,
            "-h" | "--help" => {
                return print_help(version, prog_name, prog_name == "unitwatch").exit_code();
            }
            s if s.starts_with('-') => {
                return usage_error(
                    &format!("unknown option '{s}' for '{}'", action.subcommand()),
                    prog_name,
                );
            }
            s => {
                if unit_name.is_some() {
                    return usage_error("expected a single <UNIT> argument", prog_name);
                }
                unit_name = Some(s.to_string());
            }
        }
    }

    let Some(unit) = unit_name else {
        return usage_error(
            &format!(
                "missing required <UNIT> argument for '{}'",
                action.subcommand()
            ),
            prog_name,
        );
    };

    match run_unit_action(scope, &unit, action) {
        Ok(msg) => write_stdout_line(&msg).exit_code(),
        Err(e) => runtime_error(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_and_cpu() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(10 * 1024 * 1024), "10.0 MiB");
        assert_eq!(format_cpu_usec(250_000), "250.0 ms");
        assert_eq!(format_cpu_usec(1_500_000), "1.50 s");
    }

    #[test]
    fn parses_severity_aliases() {
        assert_eq!(parse_severity("err").unwrap(), LogSeverity::Error);
        assert_eq!(parse_severity("WARNING").unwrap(), LogSeverity::Warning);
        assert_eq!(parse_severity("not").unwrap(), LogSeverity::Notice);
        assert_eq!(parse_severity("6").unwrap(), LogSeverity::Info);
        assert_eq!(parse_severity("dbg").unwrap(), LogSeverity::Debug);
        assert!(parse_severity("bogus").is_err());
    }

    #[test]
    fn write_status_exit_codes() {
        assert_eq!(WriteStatus::Ok.exit_code(), 0);
        assert_eq!(WriteStatus::BrokenPipe.exit_code(), 0);
        assert_eq!(WriteStatus::Error.exit_code(), 1);
    }
}
