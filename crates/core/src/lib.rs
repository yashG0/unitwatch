use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub type SharedChild = Arc<Mutex<Option<Child>>>;

pub const CRITICAL_USER_UNITS: &[&str] = &[
    "dbus.service",
    "dbus.socket",
    "dbus-broker.service",
    "pipewire.service",
    "pipewire.socket",
    "pipewire-pulse.service",
    "pipewire-pulse.socket",
    "wireplumber.service",
    "gnome-session-manager.service",
];

pub const CRITICAL_SYSTEM_UNITS: &[&str] = &[
    "dbus.service",
    "dbus.socket",
    "dbus-broker.service",
    "systemd-journald.service",
    "systemd-journald.socket",
    "systemd-journald-dev-log.socket",
    "systemd-journald-audit.socket",
    "systemd-logind.service",
    "systemd-logind-varlink.socket",
    "systemd-udevd.service",
    "systemd-udevd-kernel.socket",
    "systemd-udevd-varlink.socket",
    "gdm.service",
    "sddm.service",
    "lightdm.service",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UnitCategory {
    SessionDesktop,
    SystemDaemons,
    Services,
    SocketsTimers,
    StorageDevices,
    OtherUnits,
}

impl UnitCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::SessionDesktop => "Session & Desktop",
            Self::SystemDaemons => "System & Daemons",
            Self::Services => "Services",
            Self::SocketsTimers => "Sockets & Timers",
            Self::StorageDevices => "Storage & Devices",
            Self::OtherUnits => "Other Units",
        }
    }

    pub fn classify(unit_name: &str, scope: UnitScope) -> Self {
        let name = unit_name.to_lowercase();
        if name.contains("pipewire")
            || name.contains("wireplumber")
            || name.contains("pulse")
            || name.contains("gnome")
            || name.contains("xdg")
            || name.contains("at-spi")
            || name.contains("dbus")
            || name.contains("mutter")
            || name.contains("gdm")
            || name.contains("sddm")
        {
            Self::SessionDesktop
        } else if name.ends_with(".socket") || name.ends_with(".timer") {
            Self::SocketsTimers
        } else if name.ends_with(".device") || name.ends_with(".mount") || name.ends_with(".swap") {
            Self::StorageDevices
        } else if scope == UnitScope::System
            && (name.starts_with("systemd-")
                || name.contains("journald")
                || name.contains("logind")
                || name.contains("udevd")
                || name.contains("network"))
        {
            Self::SystemDaemons
        } else if name.ends_with(".service") {
            Self::Services
        } else {
            Self::OtherUnits
        }
    }

    pub fn subcategory(unit_name: &str) -> &'static str {
        let name = unit_name.to_lowercase();
        if name.contains("pipewire") || name.contains("wireplumber") || name.contains("pulse") {
            "Audio & Media"
        } else if name.contains("dbus") || name.contains("at-spi") {
            "D-Bus & IPC"
        } else if name.contains("gnome") || name.contains("xdg") || name.contains("gdm") {
            "Desktop & Session"
        } else if name.contains("journal") || name.contains("logind") || name.contains("udevd") {
            "systemd Core"
        } else if name.ends_with(".mount") || name.ends_with(".device") || name.contains("disk") {
            "Mounts & Hardware"
        } else if name.ends_with(".socket") {
            "Socket Activation"
        } else if name.ends_with(".timer") {
            "Scheduled Timer"
        } else if name.ends_with(".service") {
            "Background Service"
        } else {
            "System Unit"
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitScope {
    User,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitGroupBucket {
    Failed,
    Active,
    Inactive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemdUnitEntry {
    pub unit: String,
    pub load: String,
    pub active: String,
    pub sub: String,
    pub description: String,
}

impl SystemdUnitEntry {
    pub fn bucket(&self) -> UnitGroupBucket {
        if self.active.eq_ignore_ascii_case("failed") || self.sub.eq_ignore_ascii_case("failed") {
            UnitGroupBucket::Failed
        } else if self.active.eq_ignore_ascii_case("active")
            || self.active.eq_ignore_ascii_case("activating")
            || self.active.eq_ignore_ascii_case("reloading")
        {
            UnitGroupBucket::Active
        } else {
            UnitGroupBucket::Inactive
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct UnitProperties {
    pub active_state: String,
    pub sub_state: String,
    pub main_pid: u32,
    pub control_group: String,
    pub fragment_path: Option<PathBuf>,
    pub description: String,
    pub can_reload: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CgroupMetrics {
    pub memory_current_bytes: Option<u64>,
    pub cpu_usage_usec: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LogSeverity {
    Error = 3,
    Warning = 4,
    Notice = 5,
    Info = 6,
    Debug = 7,
}

impl LogSeverity {
    pub fn from_priority_str(raw: Option<&str>) -> Self {
        match raw.and_then(|s| s.trim().parse::<u8>().ok()).unwrap_or(6) {
            0..=3 => Self::Error,
            4 => Self::Warning,
            5 => Self::Notice,
            6 => Self::Info,
            _ => Self::Debug,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub cursor: Option<String>,
    pub realtime_usec: Option<u64>,
    pub pid: Option<u32>,
    pub comm: Option<String>,
    pub unit: Option<String>,
    pub user_unit: Option<String>,
    pub severity: LogSeverity,
    pub message: String,
}

fn is_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

fn host_command(program: &str) -> Command {
    if is_flatpak() {
        let mut cmd = Command::new("flatpak-spawn");
        cmd.args(["--watch-bus", "--host", program]);
        cmd
    } else {
        Command::new(program)
    }
}

pub fn kill_shared_child(child_slot: &SharedChild) {
    if let Ok(mut guard) = child_slot.lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn list_units(scope: UnitScope) -> Result<Vec<SystemdUnitEntry>, String> {
    let mut cmd = host_command("systemctl");
    if scope == UnitScope::User {
        cmd.arg("--user");
    }
    let output = cmd
        .args(["list-units", "--all", "--output=json"])
        .output()
        .map_err(|e| format!("failed to run systemctl: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("systemctl exited with status {}", output.status)
        } else {
            stderr
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_units_json(&stdout).map_err(|e| format!("failed to parse systemctl JSON: {e}"))
}

pub fn inspect_unit(
    scope: UnitScope,
    unit_name: &str,
) -> Result<(UnitProperties, CgroupMetrics), String> {
    let mut cmd = host_command("systemctl");
    if scope == UnitScope::User {
        cmd.arg("--user");
    }
    let output = cmd
        .args([
            "show",
            "-p",
            "ActiveState,SubState,MainPID,ControlGroup,FragmentPath,Description,CanReload",
            unit_name,
        ])
        .output()
        .map_err(|e| format!("failed to run systemctl show: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("systemctl show failed with status {}", output.status)
        } else {
            stderr
        });
    }

    let props = parse_unit_show_properties(&String::from_utf8_lossy(&output.stdout));
    let cgroup = read_cgroup_metrics_from_root(Path::new("/sys/fs/cgroup"), &props.control_group);
    Ok((props, cgroup))
}

pub fn fetch_recent_journal(
    scope: UnitScope,
    unit_name: &str,
    limit: usize,
) -> Result<Vec<JournalEntry>, String> {
    let mut cmd = host_command("journalctl");
    if scope == UnitScope::User {
        cmd.arg("--user");
    }
    let output = cmd
        .args([
            "-u",
            unit_name,
            "-n",
            &limit.to_string(),
            "--all",
            "-o",
            "json",
            "--no-pager",
        ])
        .output()
        .map_err(|e| format!("failed to run journalctl: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("journalctl exited with status {}", output.status)
        } else {
            stderr
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .lines()
        .filter_map(parse_journal_jsonl_line)
        .collect())
}

pub fn matches_journal_filter(
    entry: &JournalEntry,
    min_severity: Option<LogSeverity>,
    query: &str,
) -> bool {
    if let Some(min_sev) = min_severity {
        if entry.severity > min_sev {
            return false;
        }
    }
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    entry.message.to_lowercase().contains(&q)
        || entry
            .comm
            .as_deref()
            .map(|c| c.to_lowercase().contains(&q))
            .unwrap_or(false)
        || entry
            .pid
            .map(|p| p.to_string().contains(&q))
            .unwrap_or(false)
}

pub fn stream_journal_follow<F>(
    scope: UnitScope,
    unit_name: &str,
    lines: usize,
    stop_flag: Arc<AtomicBool>,
    child_slot: SharedChild,
    on_entry: F,
) -> Result<(), String>
where
    F: FnMut(JournalEntry),
{
    let mut cmd = host_command("journalctl");
    if scope == UnitScope::User {
        cmd.arg("--user");
    }
    let lines_arg = lines.to_string();
    let child = cmd
        .args([
            "-u",
            unit_name,
            "-n",
            &lines_arg,
            "-f",
            "--all",
            "-o",
            "json",
            "--no-pager",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn journalctl -f: {e}"))?;

    stream_journal_child(child, stop_flag, child_slot, on_entry)
}

fn stream_journal_child<F>(
    mut child: Child,
    stop_flag: Arc<AtomicBool>,
    child_slot: SharedChild,
    mut on_entry: F,
) -> Result<(), String>
where
    F: FnMut(JournalEntry),
{
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("failed to capture journalctl stdout".to_string());
    };

    let stderr_handle = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stderr.read_to_string(&mut buf);
            buf
        })
    });

    if let Ok(mut guard) = child_slot.lock() {
        *guard = Some(child);
    }

    let mut stdout_err: Option<std::io::Error> = None;
    let reader = BufReader::new(stdout);
    for line in reader.lines() {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        let raw_line = match line {
            Ok(l) => l,
            Err(e) => {
                stdout_err = Some(e);
                break;
            }
        };
        if let Some(entry) = parse_journal_jsonl_line(&raw_line) {
            on_entry(entry);
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
        }
    }

    let stopped = stop_flag.load(Ordering::Relaxed);
    if stopped {
        kill_shared_child(&child_slot);
        if let Some(handle) = stderr_handle {
            let _ = handle.join();
        }
        return Ok(());
    }

    if let Some(err) = stdout_err {
        kill_shared_child(&child_slot);
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        return Err(if stderr_text.is_empty() {
            format!("failed reading journalctl output: {err}")
        } else {
            format!("failed reading journalctl output: {err} ({stderr_text})")
        });
    }

    let status = child_slot
        .lock()
        .ok()
        .and_then(|mut guard| guard.take().map(|mut c| c.wait()));

    let stderr_text = stderr_handle
        .and_then(|h| h.join().ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    if stop_flag.load(Ordering::Relaxed) {
        return Ok(());
    }

    match status {
        Some(Ok(exit_status)) if exit_status.success() => Ok(()),
        Some(Ok(exit_status)) => Err(if stderr_text.is_empty() {
            format!("journalctl exited with status {exit_status}")
        } else {
            stderr_text
        }),
        Some(Err(e)) => Err(format!("failed waiting for journalctl: {e}")),
        None => Ok(()),
    }
}

pub fn parse_units_json(raw: &str) -> Result<Vec<SystemdUnitEntry>, serde_json::Error> {
    serde_json::from_str(raw)
}

pub fn serialize_units_json(units: &[SystemdUnitEntry]) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(units)
}

pub fn serialize_inspect_json(
    scope: UnitScope,
    unit_name: &str,
    props: &UnitProperties,
    cgroup: &CgroupMetrics,
) -> Result<String, serde_json::Error> {
    let payload = serde_json::json!({
        "unit": unit_name,
        "scope": match scope {
            UnitScope::User => "user",
            UnitScope::System => "system",
        },
        "category": UnitCategory::classify(unit_name, scope).label(),
        "subcategory": UnitCategory::subcategory(unit_name),
        "critical": is_critical_unit(unit_name, scope),
        "properties": props,
        "cgroup": cgroup,
    });
    serde_json::to_string_pretty(&payload)
}

pub fn serialize_journal_entry_jsonl(entry: &JournalEntry) -> Result<String, serde_json::Error> {
    serde_json::to_string(entry)
}

pub fn serialize_journal_json(entries: &[JournalEntry]) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(entries)
}

pub fn parse_unit_show_properties(raw: &str) -> UnitProperties {
    let mut props = UnitProperties::default();
    for line in raw.lines() {
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let val = val.trim();
        match key.trim() {
            "ActiveState" => props.active_state = val.to_string(),
            "SubState" => props.sub_state = val.to_string(),
            "MainPID" => props.main_pid = val.parse().unwrap_or(0),
            "ControlGroup" => props.control_group = val.to_string(),
            "FragmentPath" => {
                if !val.is_empty() {
                    props.fragment_path = Some(PathBuf::from(val));
                }
            }
            "Description" => props.description = val.to_string(),
            "CanReload" => props.can_reload = val.eq_ignore_ascii_case("yes"),
            _ => {}
        }
    }
    props
}

pub fn read_cgroup_metrics_from_root(cgroup_root: &Path, control_group: &str) -> CgroupMetrics {
    let trimmed = control_group.trim_start_matches('/');
    if trimmed.is_empty() {
        return CgroupMetrics::default();
    }
    let dir = cgroup_root.join(trimmed);

    let memory_current_bytes = fs::read_to_string(dir.join("memory.current"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok());

    let cpu_usage_usec = fs::read_to_string(dir.join("cpu.stat")).ok().and_then(|s| {
        s.lines().find_map(|line| {
            let mut parts = line.split_whitespace();
            if parts.next()? == "usage_usec" {
                parts.next()?.parse::<u64>().ok()
            } else {
                None
            }
        })
    });

    CgroupMetrics {
        memory_current_bytes,
        cpu_usage_usec,
    }
}

pub fn parse_journal_jsonl_line(line: &str) -> Option<JournalEntry> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let obj = val.as_object()?;

    let get_str = |k: &str| -> Option<String> {
        obj.get(k).and_then(|v| match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
    };

    let message = obj
        .get("MESSAGE")
        .map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Array(arr) => {
                let bytes: Vec<u8> = arr
                    .iter()
                    .filter_map(|n| n.as_u64().map(|b| b as u8))
                    .collect();
                String::from_utf8_lossy(&bytes).into_owned()
            }
            other => other.to_string(),
        })
        .unwrap_or_default();

    let priority_raw = get_str("PRIORITY");
    let realtime_usec = get_str("__REALTIME_TIMESTAMP").and_then(|s| s.parse::<u64>().ok());
    let pid = get_str("_PID").and_then(|s| s.parse::<u32>().ok());

    Some(JournalEntry {
        cursor: get_str("__CURSOR"),
        realtime_usec,
        pid,
        comm: get_str("_COMM"),
        unit: get_str("_SYSTEMD_UNIT"),
        user_unit: get_str("_SYSTEMD_USER_UNIT"),
        severity: LogSeverity::from_priority_str(priority_raw.as_deref()),
        message,
    })
}

pub fn is_critical_unit(unit_name: &str, scope: UnitScope) -> bool {
    let list = match scope {
        UnitScope::User => CRITICAL_USER_UNITS,
        UnitScope::System => CRITICAL_SYSTEM_UNITS,
    };
    list.iter().any(|u| u.eq_ignore_ascii_case(unit_name))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitAction {
    Start,
    Stop,
    Restart,
    Reload,
}

impl UnitAction {
    pub fn subcommand(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Reload => "reload",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Restart => "Restart",
            Self::Reload => "Reload",
        }
    }

    pub fn past_tense(self) -> &'static str {
        match self {
            Self::Start => "Started",
            Self::Stop => "Stopped",
            Self::Restart => "Restarted",
            Self::Reload => "Reloaded",
        }
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, Self::Stop | Self::Restart)
    }
}

pub fn contains_glob_chars(unit_name: &str) -> bool {
    unit_name.chars().any(|c| matches!(c, '*' | '?' | '['))
}

fn validate_action_unit_name(unit_name: &str) -> Result<&str, String> {
    let trimmed = unit_name.trim();
    if trimmed.is_empty() {
        return Err("unit name must not be empty".to_string());
    }
    if contains_glob_chars(trimmed) {
        return Err(format!(
            "Refusing to run action on glob pattern '{trimmed}'"
        ));
    }
    Ok(trimmed)
}

fn resolve_unit_id_with<F>(
    scope: UnitScope,
    unit_name: &str,
    run_systemctl: &mut F,
) -> Result<String, String>
where
    F: FnMut(UnitScope, &[&str]) -> Result<String, String>,
{
    let stdout = run_systemctl(scope, &["show", "-p", "Id", "--value", "--", unit_name])
        .map_err(|e| format!("failed to resolve unit '{unit_name}': {e}"))?;
    let ids: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    match ids.as_slice() {
        [id] => Ok((*id).to_string()),
        [] => Err(format!(
            "failed to resolve unit '{unit_name}': systemctl returned empty Id"
        )),
        _ => Err(format!(
            "Refusing ambiguous unit '{unit_name}': resolved to {} units",
            ids.len()
        )),
    }
}

pub fn run_unit_action_with<F>(
    scope: UnitScope,
    unit_name: &str,
    action: UnitAction,
    mut run_systemctl: F,
) -> Result<String, String>
where
    F: FnMut(UnitScope, &[&str]) -> Result<String, String>,
{
    let unit_name = validate_action_unit_name(unit_name)?;
    let resolved_id = resolve_unit_id_with(scope, unit_name, &mut run_systemctl)?;

    if action.is_destructive() && is_critical_unit(&resolved_id, scope) {
        return Err(format!(
            "Refusing to {} critical unit '{}' (resolved from '{}') in {:?} scope",
            action.subcommand(),
            resolved_id,
            unit_name,
            scope
        ));
    }

    run_systemctl(scope, &[action.subcommand(), "--", &resolved_id])
        .map_err(|e| format!("failed to run systemctl {}: {e}", action.subcommand()))?;

    Ok(format!("{} {}", action.past_tense(), resolved_id))
}

fn exec_systemctl(scope: UnitScope, args: &[&str]) -> Result<String, String> {
    let mut cmd = host_command("systemctl");
    if scope == UnitScope::User {
        cmd.arg("--user");
    }
    let output = cmd
        .args(args)
        .output()
        .map_err(|e| format!("failed to run systemctl: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("systemctl exited with status {}", output.status)
        } else {
            stderr
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn run_unit_action(
    scope: UnitScope,
    unit_name: &str,
    action: UnitAction,
) -> Result<String, String> {
    run_unit_action_with(scope, unit_name, action, exec_systemctl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_live_user_units_fixture() {
        let raw = include_str!("../tests/fixtures/user_units.json");
        let units = parse_units_json(raw).expect("valid units json");
        assert!(!units.is_empty());
        assert!(units.iter().all(|u| !u.unit.is_empty()));
    }

    #[test]
    fn parses_live_journal_fixture_and_severity() {
        let raw = include_str!("../tests/fixtures/user_journal.jsonl");
        let parsed: Vec<JournalEntry> = raw.lines().filter_map(parse_journal_jsonl_line).collect();
        assert!(!parsed.is_empty());
        assert!(parsed.iter().any(|e| e.severity == LogSeverity::Warning));
    }

    #[test]
    fn blocks_critical_units_for_destructive_actions() {
        assert!(is_critical_unit("dbus.service", UnitScope::User));
        assert!(is_critical_unit("dbus.socket", UnitScope::User));
        assert!(is_critical_unit("pipewire.socket", UnitScope::User));
        assert!(is_critical_unit(
            "systemd-journald.service",
            UnitScope::System
        ));
        assert!(is_critical_unit(
            "systemd-journald.socket",
            UnitScope::System
        ));
        assert!(is_critical_unit(
            "systemd-udevd-varlink.socket",
            UnitScope::System
        ));
        assert!(!is_critical_unit("ollama.service", UnitScope::User));

        let mut called = Vec::new();
        let err = run_unit_action_with(
            UnitScope::System,
            "systemd-journald.service",
            UnitAction::Stop,
            |_scope, args| {
                called.push(args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
                Ok("systemd-journald.service\n".to_string())
            },
        );
        assert!(err.is_err());
        assert_eq!(called.len(), 1);
        assert_eq!(called[0][0], "show");
    }

    #[test]
    fn resolves_short_names_and_aliases_before_guard() {
        // Short name "dbus" resolves to canonical "dbus-broker.service"
        let mut called = Vec::new();
        let res = run_unit_action_with(UnitScope::User, "dbus", UnitAction::Stop, |_s, args| {
            called.push(args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            Ok("dbus-broker.service\n".to_string())
        });
        assert!(res.is_err());
        assert_eq!(
            called.len(),
            1,
            "action must not execute for resolved critical unit"
        );
        assert_eq!(called[0], vec!["show", "-p", "Id", "--value", "--", "dbus"]);

        // Alias "systemd-udevd-control.socket" resolves to "systemd-udevd-varlink.socket"
        let mut called = Vec::new();
        let res = run_unit_action_with(
            UnitScope::System,
            "systemd-udevd-control.socket",
            UnitAction::Restart,
            |_s, args| {
                called.push(args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
                Ok("systemd-udevd-varlink.socket\n".to_string())
            },
        );
        assert!(res.is_err());
        assert_eq!(called.len(), 1);

        // Non-critical alias runs the action against the resolved canonical ID
        let mut called = Vec::new();
        let res = run_unit_action_with(
            UnitScope::User,
            "my-app",
            UnitAction::Restart,
            |_s, args| {
                called.push(args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
                if args[0] == "show" {
                    Ok("my-app-real.service\n".to_string())
                } else {
                    Ok(String::new())
                }
            },
        );
        assert_eq!(res.unwrap(), "Restarted my-app-real.service");
        assert_eq!(UnitAction::Start.past_tense(), "Started");
        assert_eq!(UnitAction::Stop.past_tense(), "Stopped");
        assert_eq!(UnitAction::Restart.past_tense(), "Restarted");
        assert_eq!(UnitAction::Reload.past_tense(), "Reloaded");
        assert_eq!(
            called,
            vec![
                vec!["show", "-p", "Id", "--value", "--", "my-app"],
                vec!["restart", "--", "my-app-real.service"],
            ]
        );
    }

    #[test]
    fn rejects_globs_and_fails_closed_on_resolution_error() {
        for pat in ["dbus*", "pipe?", "dbus[1]"] {
            let mut called = false;
            let res = run_unit_action_with(UnitScope::User, pat, UnitAction::Stop, |_s, _args| {
                called = true;
                Ok(String::new())
            });
            assert!(res.is_err(), "pattern {pat} must be rejected");
            assert!(!called, "systemctl must not be invoked for glob {pat}");
        }

        // Resolution error fails closed
        let mut calls = 0;
        let res = run_unit_action_with(UnitScope::User, "ollama", UnitAction::Stop, |_s, _a| {
            calls += 1;
            Err("dbus unavailable".to_string())
        });
        assert!(res.is_err());
        assert_eq!(calls, 1);

        // Empty Id fails closed
        let mut calls = 0;
        let res = run_unit_action_with(UnitScope::User, "ollama", UnitAction::Stop, |_s, _a| {
            calls += 1;
            Ok("   \n".to_string())
        });
        assert!(res.is_err());
        assert_eq!(calls, 1);

        // Multi-line resolution fails closed
        let mut calls = 0;
        let res = run_unit_action_with(UnitScope::User, "ollama", UnitAction::Stop, |_s, _a| {
            calls += 1;
            Ok("a.service\n\nb.service\n".to_string())
        });
        assert!(res.is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn classifies_buckets_and_categories() {
        let failed = SystemdUnitEntry {
            unit: "demo.service".into(),
            load: "loaded".into(),
            active: "failed".into(),
            sub: "failed".into(),
            description: "Demo".into(),
        };
        assert_eq!(failed.bucket(), UnitGroupBucket::Failed);
        assert_eq!(
            UnitCategory::classify("pipewire.service", UnitScope::User),
            UnitCategory::SessionDesktop
        );
        assert_eq!(
            UnitCategory::classify("backup.timer", UnitScope::User),
            UnitCategory::SocketsTimers
        );
    }

    #[test]
    fn filters_journal_entries_and_parses_timestamp() {
        let line = r#"{"__REALTIME_TIMESTAMP":"1733290000000000","_PID":"4242","_COMM":"unitwatch","PRIORITY":"4","MESSAGE":"Disk warning"}"#;
        let entry = parse_journal_jsonl_line(line).expect("entry");
        assert_eq!(entry.realtime_usec, Some(1733290000000000));
        assert!(matches_journal_filter(
            &entry,
            Some(LogSeverity::Warning),
            "disk"
        ));
        assert!(!matches_journal_filter(
            &entry,
            Some(LogSeverity::Error),
            "disk"
        ));
    }

    #[test]
    fn serializes_inspect_payload_as_json() {
        let props = UnitProperties {
            active_state: "active".into(),
            sub_state: "running".into(),
            main_pid: 1234,
            control_group: "/user.slice/demo.service".into(),
            fragment_path: Some(PathBuf::from("/usr/lib/systemd/user/demo.service")),
            description: "Demo Service".into(),
            can_reload: false,
        };
        let cgroup = CgroupMetrics {
            memory_current_bytes: Some(4096),
            cpu_usage_usec: Some(50_000),
        };
        let json = serialize_inspect_json(UnitScope::User, "pipewire.service", &props, &cgroup)
            .expect("json");
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(parsed["unit"], "pipewire.service");
        assert_eq!(parsed["scope"], "user");
        assert_eq!(parsed["critical"], true);
        assert_eq!(parsed["cgroup"]["memory_current_bytes"], 4096);
    }

    #[test]
    fn follow_stops_immediately_when_callback_sets_stop_flag() {
        use std::time::{Duration, Instant};

        let child = Command::new("sh")
            .args(["-c", r#"printf '{"MESSAGE":"first"}\n'; exec sleep 30"#])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn fake follow child");

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_cb = Arc::clone(&stop_flag);
        let child_slot: SharedChild = Arc::new(Mutex::new(None));
        let mut seen = Vec::new();

        let started = Instant::now();
        let res = stream_journal_child(child, stop_flag, Arc::clone(&child_slot), |entry| {
            seen.push(entry.message);
            stop_for_cb.store(true, Ordering::Relaxed);
        });
        let elapsed = started.elapsed();

        assert!(res.is_ok());
        assert_eq!(seen, vec!["first"]);
        assert!(
            elapsed < Duration::from_secs(2),
            "expected immediate exit after stop_flag, took {elapsed:?}"
        );
        assert!(
            child_slot.lock().unwrap().is_none(),
            "child must be killed and reaped"
        );
    }

    #[test]
    fn follow_returns_stderr_error_on_nonzero_exit() {
        let child = Command::new("sh")
            .args(["-c", "echo 'permission denied' >&2; exit 3"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn failing child");

        let stop_flag = Arc::new(AtomicBool::new(false));
        let child_slot: SharedChild = Arc::new(Mutex::new(None));

        let err = stream_journal_child(child, stop_flag, Arc::clone(&child_slot), |_| {})
            .expect_err("expected error for non-zero exit");
        assert!(
            err.contains("permission denied"),
            "expected stderr in error, got: {err}"
        );
        assert!(child_slot.lock().unwrap().is_none());

        let child_no_stderr = Command::new("sh")
            .args(["-c", "exit 7"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn failing child without stderr");

        let err = stream_journal_child(
            child_no_stderr,
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(None)),
            |_| {},
        )
        .expect_err("expected error for non-zero exit without stderr");
        assert!(err.contains('7'), "expected exit code in error, got: {err}");
    }

    #[test]
    fn follow_does_not_hang_on_stdout_read_error_while_child_is_alive() {
        use std::time::{Duration, Instant};

        let child = Command::new("sh")
            .args(["-c", r#"printf '\377\376\n'; exec sleep 30"#])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn child with invalid utf-8 stdout");

        let child_slot: SharedChild = Arc::new(Mutex::new(None));
        let started = Instant::now();
        let err = stream_journal_child(
            child,
            Arc::new(AtomicBool::new(false)),
            Arc::clone(&child_slot),
            |_| {},
        )
        .expect_err("expected stdout read error");
        let elapsed = started.elapsed();

        assert!(
            err.contains("failed reading journalctl output"),
            "unexpected error: {err}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "expected immediate kill on stdout error, took {elapsed:?}"
        );
        assert!(child_slot.lock().unwrap().is_none());
    }

    #[test]
    fn parses_can_reload_property() {
        let props_yes = parse_unit_show_properties("ActiveState=active\nCanReload=yes\n");
        assert!(props_yes.can_reload);
        let props_no = parse_unit_show_properties("ActiveState=active\nCanReload=no\n");
        assert!(!props_no.can_reload);
        let props_missing = parse_unit_show_properties("ActiveState=inactive\n");
        assert!(!props_missing.can_reload);
    }
}
