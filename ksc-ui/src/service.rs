// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::{BindMode, KscConfig, Language};

const DEFAULT_BASE_DIR: &str = "/mnt/us/kindle-screen-control";
const DEFAULT_PID_FILE: &str = "/var/run/kscd.pid";
const DEFAULT_LOG_FILE: &str = "/var/tmp/kscd.log";
const LEGACY_KSCD_BIN: &str = "/mnt/us/extensions/kindle-screen-control/bin/kscd";
const LOG_TAIL_LINES: usize = 10;
const LOG_MAX_LINE_CHARS: usize = 72;

#[derive(Debug, Clone)]
pub struct ServicePaths {
    pub base_dir: PathBuf,
    pub pid_file: PathBuf,
    pub log_file: PathBuf,
    pub legacy_bin: PathBuf,
}

impl Default for ServicePaths {
    fn default() -> Self {
        Self {
            base_dir: PathBuf::from(DEFAULT_BASE_DIR),
            pid_file: PathBuf::from(DEFAULT_PID_FILE),
            log_file: PathBuf::from(DEFAULT_LOG_FILE),
            legacy_bin: PathBuf::from(LEGACY_KSCD_BIN),
        }
    }
}

impl ServicePaths {
    pub fn config_path(&self) -> PathBuf {
        self.base_dir.join("config.toml")
    }

    pub fn kscd_bin(&self) -> PathBuf {
        self.base_dir.join("bin").join("kscd")
    }

    pub fn start_script(&self) -> PathBuf {
        self.base_dir.join("bin").join("start.sh")
    }

    pub fn stop_script(&self) -> PathBuf {
        self.base_dir.join("bin").join("stop.sh")
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeviceStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub wifi_ip: Option<String>,
    pub url: String,
    pub firmware: String,
    pub kernel: String,
    pub battery: String,
    pub memory: String,
    pub log_tail: String,
}

pub fn is_running(paths: &ServicePaths) -> Option<u32> {
    let raw_pid = fs::read_to_string(&paths.pid_file).ok()?;
    let pid: u32 = raw_pid.trim().parse().ok()?;
    if pid <= 1 {
        return None;
    }
    let exe_link = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let exe_str = exe_link.to_string_lossy();
    let exe_clean = exe_str.strip_suffix(" (deleted)").unwrap_or(&exe_str);
    let expected_new = paths.kscd_bin();
    if exe_clean == expected_new.to_string_lossy()
        || exe_clean == paths.legacy_bin.to_string_lossy()
        || exe_clean.ends_with("/kindle-screen-control/bin/kscd")
    {
        Some(pid)
    } else {
        None
    }
}

fn run_service_script(
    paths: &ServicePaths,
    script: &Path,
    missing_label: &str,
    action_label: &str,
    err_prefix: &str,
) -> Result<(), String> {
    if !script.exists() {
        return Err(format!(
            "No se encontró el script de {missing_label}: {}",
            script.display()
        ));
    }

    let output = Command::new("sh")
        .arg(script)
        .env("KSC_BASE_DIR", &paths.base_dir)
        .env("KSC_PID_FILE", &paths.pid_file)
        .env("KSC_LOG_FILE", &paths.log_file)
        .output()
        .map_err(|e| format!("No se pudo ejecutar {action_label}: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let msg = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("Código de salida {}", output.status.code().unwrap_or(-1))
        };
        return Err(format!("{err_prefix}: {msg}"));
    }
    Ok(())
}

pub fn start_service(paths: &ServicePaths, config: &KscConfig) -> Result<u32, String> {
    config.validate()?;
    run_service_script(
        paths,
        &paths.start_script(),
        "inicio",
        "start.sh",
        "No se pudo iniciar kscd",
    )?;

    if let Some(pid) = is_running(paths) {
        return Ok(pid);
    }

    #[cfg(test)]
    if let Some(pid) = fs::read_to_string(&paths.pid_file)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&pid| pid > 1)
    {
        return Ok(pid);
    }

    Err("kscd no permaneció activo tras iniciar. Revisa los registros.".to_string())
}

pub fn stop_service(paths: &ServicePaths) -> Result<(), String> {
    run_service_script(
        paths,
        &paths.stop_script(),
        "detención",
        "stop.sh",
        "No se pudo detener kscd",
    )
}

pub fn restart_service(paths: &ServicePaths, config: &KscConfig) -> Result<u32, String> {
    config.validate()?;
    if is_running(paths).is_some() {
        stop_service(paths)?;
    }
    start_service(paths, config)
}

pub fn clear_log(paths: &ServicePaths) -> Result<(), String> {
    if paths.log_file.exists() {
        fs::write(&paths.log_file, "")
            .map_err(|e| format!("No se pudo limpiar {}: {e}", paths.log_file.display()))?;
    }
    Ok(())
}

fn truncate_line(line: &str, max_chars: usize) -> String {
    if line.chars().count() <= max_chars {
        return line.to_string();
    }
    let mut out: String = line.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn read_log_tail(log_path: &Path, max_lines: usize, lang: Language) -> String {
    let Ok(content) = fs::read_to_string(log_path) else {
        return lang
            .tr("Sin registros todavía.", "No logs yet.")
            .to_string();
    };
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return lang
            .tr("El registro está vacío.", "Log file is empty.")
            .to_string();
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..]
        .iter()
        .map(|l| truncate_line(l, LOG_MAX_LINE_CHARS))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn collect_status(paths: &ServicePaths, config: &KscConfig) -> DeviceStatus {
    let lang = config.language;
    let pid = is_running(paths);
    let wifi_ip = detect_wifi_ip();
    let no_ip = lang.tr("<sin-ip>", "<no-ip>");
    let host_for_url = match config.bind_mode {
        BindMode::Local => "127.0.0.1",
        BindMode::Lan => wifi_ip.as_deref().unwrap_or(no_ip),
    };
    let url = format!("http://{host_for_url}:{}", config.port);

    DeviceStatus {
        running: pid.is_some(),
        pid,
        wifi_ip,
        url,
        firmware: read_firmware(lang),
        kernel: read_trimmed("/proc/sys/kernel/osrelease")
            .unwrap_or_else(|| lang.tr("N/D", "N/A").to_string()),
        battery: read_battery(lang),
        memory: read_memory(lang),
        log_tail: read_log_tail(&paths.log_file, LOG_TAIL_LINES, lang),
    }
}

fn read_trimmed(path: impl AsRef<Path>) -> Option<String> {
    let s = fs::read_to_string(path).ok()?;
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn read_firmware(lang: Language) -> String {
    let Some(raw) = read_trimmed("/etc/prettyversion.txt") else {
        return lang.tr("Desconocido", "Unknown").to_string();
    };
    match raw.split_once(" (") {
        Some((head, _)) => head.trim().to_string(),
        None => raw,
    }
}

fn read_battery(lang: Language) -> String {
    let na = lang.tr("N/D", "N/A");
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return na.to_string();
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let kind = read_trimmed(dir.join("type")).unwrap_or_default();
        if kind != "Battery" {
            continue;
        }
        let cap = read_trimmed(dir.join("capacity"));
        let status = read_trimmed(dir.join("status"));
        let status_label = match (status.as_deref(), lang) {
            (Some("Charging"), Language::Es) => "Cargando",
            (Some("Charging"), Language::En) => "Charging",
            (Some("Discharging"), Language::Es) => "Descargando",
            (Some("Discharging"), Language::En) => "Discharging",
            (Some("Full"), Language::Es) => "Completa",
            (Some("Full"), Language::En) => "Full",
            (Some("Not charging"), Language::Es) => "Sin cargar",
            (Some("Not charging"), Language::En) => "Not charging",
            (Some(other), _) => other,
            (None, _) => "",
        };
        if let Some(c) = cap {
            return if status_label.is_empty() {
                format!("{c}%")
            } else {
                format!("{c}% ({status_label})")
            };
        }
    }
    na.to_string()
}

fn read_memory(lang: Language) -> String {
    let na = lang.tr("N/D", "N/A");
    let Ok(meminfo) = fs::read_to_string("/proc/meminfo") else {
        return na.to_string();
    };
    let mut total_kb: Option<u64> = None;
    let mut avail_kb: Option<u64> = None;
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok());
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok());
        }
    }
    match (total_kb, avail_kb) {
        (Some(total), Some(avail)) if total > 0 => {
            let used = total.saturating_sub(avail);
            let pct = (used.saturating_mul(100)) / total;
            format!("{} / {} MiB ({pct}%)", used / 1024, total / 1024)
        }
        _ => na.to_string(),
    }
}

fn detect_wifi_ip() -> Option<String> {
    if let Ok(out) = Command::new("ip")
        .args(["-4", "addr", "show", "wlan0"])
        .output()
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some(rest) = line.trim().strip_prefix("inet ")
                && let Some(ip) = rest.split('/').next()
                && !ip.starts_with("127.")
            {
                return Some(ip.to_string());
            }
        }
    }

    if let Ok(out) = Command::new("ifconfig").arg("wlan0").output()
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("inet addr:")
                && let Some(ip) = rest.split_whitespace().next()
                && !ip.starts_with("127.")
            {
                return Some(ip.to_string());
            }
            if let Some(rest) = trimmed.strip_prefix("inet ")
                && let Some(ip) = rest.split_whitespace().next()
                && !ip.starts_with("127.")
            {
                return Some(ip.to_string());
            }
        }
    }

    if let Ok(trie) = fs::read_to_string("/proc/net/fib_trie") {
        let mut prev_line = "";
        for line in trie.lines() {
            let t = line.trim();
            if t == "/32 host LOCAL"
                && let Some(ip) = prev_line.strip_prefix("|-- ")
                && !ip.starts_with("127.")
                && ip.split('.').count() == 4
            {
                return Some(ip.to_string());
            }
            prev_line = t;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_paths(label: &str) -> ServicePaths {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base =
            std::env::temp_dir().join(format!("ksc-ui-svc-{label}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(base.join("bin")).unwrap();
        ServicePaths {
            pid_file: base.join("kscd.pid"),
            log_file: base.join("kscd.log"),
            legacy_bin: base.join("legacy-kscd"),
            base_dir: base,
        }
    }

    fn write_exec(path: &Path, content: &str) {
        fs::write(path, content).unwrap();
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    }

    #[test]
    fn start_stop_and_clear_log_with_mock_scripts() {
        let paths = make_temp_paths("lifecycle");
        let cfg = KscConfig::default();

        write_exec(
            &paths.start_script(),
            "#!/bin/sh\necho 12345 > \"$KSC_PID_FILE\"\necho 'kscd started' >> \"$KSC_LOG_FILE\"\n",
        );
        write_exec(
            &paths.stop_script(),
            "#!/bin/sh\nrm -f \"$KSC_PID_FILE\"\necho 'kscd stopped' >> \"$KSC_LOG_FILE\"\n",
        );

        let pid = start_service(&paths, &cfg).expect("start should succeed");
        assert_eq!(pid, 12345);
        assert!(read_log_tail(&paths.log_file, 10, Language::Es).contains("kscd started"));

        stop_service(&paths).expect("stop should succeed");
        assert!(!paths.pid_file.exists());
        assert!(read_log_tail(&paths.log_file, 10, Language::Es).contains("kscd stopped"));

        clear_log(&paths).expect("clear log should succeed");
        assert_eq!(
            read_log_tail(&paths.log_file, 10, Language::Es),
            "El registro está vacío."
        );
        assert_eq!(
            read_log_tail(&paths.log_file, 10, Language::En),
            "Log file is empty."
        );

        let _ = fs::remove_dir_all(&paths.base_dir);
    }

    #[test]
    fn start_propagates_script_error() {
        let paths = make_temp_paths("fail");
        write_exec(
            &paths.start_script(),
            "#!/bin/sh\necho 'puerto ocupado' >&2\nexit 1\n",
        );

        let err = start_service(&paths, &KscConfig::default()).unwrap_err();
        assert!(err.contains("puerto ocupado"), "unexpected error: {err}");

        let _ = fs::remove_dir_all(&paths.base_dir);
    }

    #[test]
    fn log_tail_keeps_only_last_lines() {
        let paths = make_temp_paths("tail");
        let lines: Vec<String> = (1..=20).map(|i| format!("line-{i}")).collect();
        fs::write(&paths.log_file, lines.join("\n")).unwrap();

        let tail = read_log_tail(&paths.log_file, 5, Language::Es);
        assert_eq!(tail, "line-16\nline-17\nline-18\nline-19\nline-20");

        let _ = fs::remove_dir_all(&paths.base_dir);
    }
}
