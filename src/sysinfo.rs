// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Kindle system info and safe log reading.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::net::UdpSocket;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::fb::FbInfo;
use crate::input::InputDevices;

#[derive(Clone, Debug, serde::Serialize)]
pub struct BatteryInfo {
    pub capacity: Option<i32>,
    pub status: Option<String>,
    pub charging: Option<bool>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct MemoryInfo {
    pub total_kb: u64,
    pub available_kb: u64,
    pub used_kb: Option<u64>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Metrics {
    pub cpu_percent: Option<f64>,
    pub memory: MemoryInfo,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct DeviceInfo {
    pub version: String,
    pub firmware: String,
    pub kernel: String,
    pub arch: String,
    pub ip: Option<String>,
    pub fb: Option<FbInfo>,
    pub input: InputDevices,
    pub battery: BatteryInfo,
    #[serde(flatten)]
    pub metrics: Metrics,
    pub storage: Option<StorageInfo>,
    pub running_apps: Vec<String>,
}

fn read_trim(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn detect_battery() -> BatteryInfo {
    let mut capacity = None;
    let mut status = None;
    let mut charging = None;

    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let p = entry.path();
            let cap_path = p.join("capacity");
            if cap_path.exists() {
                capacity = fs::read_to_string(&cap_path)
                    .ok()
                    .and_then(|s| s.trim().parse::<i32>().ok());
                status = fs::read_to_string(p.join("status"))
                    .ok()
                    .map(|s| s.trim().to_string());
                charging = fs::read_to_string(p.join("charging"))
                    .ok()
                    .map(|s| s.trim() == "1")
                    .or_else(|| {
                        status
                            .as_deref()
                            .map(|s| s.eq_ignore_ascii_case("Charging"))
                    });
                break;
            }
        }
    }

    BatteryInfo {
        capacity,
        status,
        charging,
    }
}

fn parse_memory(contents: &str) -> MemoryInfo {
    let field = |label: &str| -> Option<u64> {
        contents.lines().find_map(|line| {
            line.strip_prefix(label)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
    };
    let total_kb = field("MemTotal:").unwrap_or_default();
    // MemAvailable includes reclaimable cache. Missing data is not 100% usage.
    let available = field("MemAvailable:").filter(|&v| total_kb > 0 && v <= total_kb);
    MemoryInfo {
        total_kb,
        available_kb: available.unwrap_or_default(),
        used_kb: available.map(|v| total_kb - v),
    }
}

#[derive(Clone, Copy, Debug)]
struct CpuTicks {
    busy: u64,
    total: u64,
}

impl CpuTicks {
    fn read() -> Option<Self> {
        let mut line = String::new();
        BufReader::new(File::open("/proc/stat").ok()?)
            .read_line(&mut line)
            .ok()?;
        Self::parse(&line)
    }

    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split_whitespace();
        if fields.next()? != "cpu" {
            return None;
        }
        // Aggregate across cores. Guest ticks are already included in user and nice.
        let mut ticks = [0u64; 8];
        for value in &mut ticks {
            *value = fields.next()?.parse().ok()?;
        }
        let total = ticks.iter().try_fold(0u64, |sum, &v| sum.checked_add(v))?;
        let busy = total - ticks[3] - ticks[4]; // idle and iowait
        Some(Self { busy, total })
    }

    fn percent_since(self, before: Self) -> Option<f64> {
        let total = self.total.checked_sub(before.total)?;
        let busy = self.busy.checked_sub(before.busy)?;
        if total == 0 || busy > total {
            return None;
        }
        Some((1000.0 * busy as f64 / total as f64).round() / 10.0)
    }
}

// One baseline per live connection, so other clients cannot shorten its sample.
pub struct MetricsSampler {
    previous: Option<CpuTicks>,
    since: Instant,
}

impl MetricsSampler {
    pub fn new() -> Self {
        Self {
            previous: CpuTicks::read(),
            since: Instant::now(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.since.elapsed()
    }

    pub fn sample(&mut self) -> Metrics {
        let now = CpuTicks::read();
        let cpu_percent = now
            .zip(self.previous)
            .and_then(|(end, start)| end.percent_since(start));
        self.previous = now;
        self.since = Instant::now();
        Metrics {
            cpu_percent,
            memory: parse_memory(&fs::read_to_string("/proc/meminfo").unwrap_or_default()),
        }
    }
}

fn detect_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.168.1.1:80").ok()?;
    let addr = sock.local_addr().ok()?;
    Some(addr.ip().to_string())
}

fn identify_apps(cmdline: &[u8], found: &mut Vec<String>) {
    // Only inspect executable names and Lua script paths. A shell command,
    // log viewer or grep mentioning an app is not evidence it is running.
    let mut args = cmdline.split(|b| *b == 0);
    let executable = String::from_utf8_lossy(args.next().unwrap_or_default());
    let name = executable.rsplit('/').next().unwrap_or_default();
    let mut record = |app: &str| {
        if !found.iter().any(|s| s == app) {
            found.push(app.to_string());
        }
    };
    for app in [
        "Xorg",
        "KPPMainApp",
        "KPPStore",
        "pillow",
        "luajit",
        "sakurareader",
        "koreader",
        "mesquite",
        "cvm",
        "awesome",
        "kscd",
    ] {
        if name.eq_ignore_ascii_case(app) {
            record(app);
        }
    }
    if name == "luajit" || name == "lua" {
        for path in std::iter::once(executable.as_bytes()).chain(args) {
            let path = String::from_utf8_lossy(path).to_ascii_lowercase();
            for app in ["sakurareader", "koreader"] {
                if path.split('/').any(|part| part == app) {
                    record(app);
                }
            }
        }
    }
}

fn detect_running_apps() -> Vec<String> {
    let mut found = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if !s.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Ok(bytes) = fs::read(entry.path().join("cmdline")) {
                identify_apps(&bytes, &mut found);
            }
        }
    }
    found.sort();
    found
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct StorageInfo {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
}

fn user_storage() -> Option<StorageInfo> {
    // Never report the system volume when the user partition is unmounted.
    let mounts = fs::read_to_string("/proc/self/mounts").ok()?;
    if !mounts
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some("/mnt/us"))
    {
        return None;
    }
    storage_for(c"/mnt/us")
}

#[allow(clippy::unnecessary_cast)] // Block counters and sizes vary across ARM and host ABIs.
fn storage_for(path: &std::ffi::CStr) -> Option<StorageInfo> {
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is NUL-terminated and statvfs initializes stats on success.
    let stats = unsafe {
        if libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) != 0 {
            return None;
        }
        stats.assume_init()
    };
    let unit = stats.f_frsize as u64;
    let blocks = stats.f_blocks as u64;
    if unit == 0 || blocks == 0 {
        return None;
    }
    Some(StorageInfo {
        total_bytes: blocks.checked_mul(unit)?,
        used_bytes: blocks
            .checked_sub(stats.f_bfree as u64)?
            .checked_mul(unit)?,
        available_bytes: (stats.f_bavail as u64).checked_mul(unit)?,
    })
}

pub fn collect_device_info(fb: Option<FbInfo>, mut input: InputDevices) -> DeviceInfo {
    if let (Some(screen), Some(touch)) = (&fb, &mut input.touch) {
        touch.apply_screen_bounds(screen.width, screen.height);
    }
    let mut sampler = MetricsSampler::new();
    let firmware = read_trim("/etc/prettyversion.txt")
        .or_else(|| read_trim("/etc/version.txt"))
        .unwrap_or_else(|| "unknown".to_string());
    let kernel = read_trim("/proc/sys/kernel/osrelease").unwrap_or_else(|| "unknown".to_string());
    let running_apps = detect_running_apps();
    let battery = detect_battery();
    // One-shot info (including the CLI) needs two readings even without an SSE client.
    std::thread::sleep(Duration::from_millis(250).saturating_sub(sampler.elapsed()));
    DeviceInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        firmware,
        kernel,
        arch: std::env::consts::ARCH.to_string(),
        ip: detect_ip(),
        fb,
        input,
        battery,
        storage: user_storage(),
        metrics: sampler.sample(),
        running_apps,
    }
}

const LOG_ROOTS: [&str; 3] = ["/mnt/us/", "/var/log/", "/tmp/"];
const MAX_TAIL_BYTES: u64 = 512 * 1024;

fn is_safe_log_path(path: &str) -> bool {
    path == "dmesg"
        || (!path.contains("..")
            && !path.contains('\0')
            && LOG_ROOTS.iter().any(|root| path.starts_with(root)))
}

pub struct LogTail {
    pub lines: Vec<String>,
    pub size: Option<u64>,
    pub truncated: bool,
}

fn log_tail_bytes(path: &str, since_bytes: Option<u64>) -> io::Result<(Vec<u8>, u64, bool)> {
    let denied = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Expected a regular file under /mnt/us/, /var/log/ or /tmp/",
        )
    };
    let root = LOG_ROOTS
        .iter()
        .find(|root| path.starts_with(**root))
        .ok_or_else(denied)?;
    // The firmware can symlink the entire log directory. Resolve that root
    // first, then check both the target and the file we actually opened.
    let root = fs::canonicalize(root)?;
    let target = fs::canonicalize(path)?;
    if !target.starts_with(&root) || !target.is_file() {
        return Err(denied());
    }
    const O_NONBLOCK: i32 = 0o4000; // Linux ARM and x86. Do not wait on a FIFO.
    let mut file = File::options()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(&target)?;
    let metadata = file.metadata()?;
    let opened = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    if !metadata.is_file() || opened != target {
        return Err(denied());
    }
    read_log_snapshot(&mut file, metadata.len(), since_bytes)
}

fn read_log_snapshot(
    file: &mut (impl Read + Seek),
    file_size: u64,
    since_bytes: Option<u64>,
) -> io::Result<(Vec<u8>, u64, bool)> {
    let tail_start = file_size.saturating_sub(MAX_TAIL_BYTES);
    let (start, truncated) = match since_bytes {
        Some(offset) if offset > file_size => (tail_start, true),
        Some(offset) => (offset.max(tail_start), offset < tail_start),
        None => (tail_start, false),
    };
    if start >= file_size {
        return Ok((Vec::new(), file_size, truncated));
    }
    file.seek(SeekFrom::Start(start))?;
    // Do not return later appends twice by reading past the advertised cursor.
    // A concurrent truncate must not advance it past bytes we never received.
    let mut buf = vec![0; (file_size - start) as usize];
    file.read_exact(&mut buf)?;
    Ok((buf, file_size, truncated))
}

pub fn read_log_tail_since(
    path: &str,
    max_lines: usize,
    grep: Option<&str>,
    since_bytes: Option<u64>,
) -> io::Result<LogTail> {
    if !is_safe_log_path(path) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Log path must be 'dmesg' or under /mnt/us/, /var/log/, or /tmp/",
        ));
    }
    let (bytes, kernel_only, size, truncated) = if path == "dmesg" {
        match Command::new("dmesg").output() {
            Ok(out) if out.status.success() => (out.stdout, false, None, false),
            // Some Kindle firmware omits dmesg and logs kernel messages here.
            _ => {
                let (buf, _, _) = log_tail_bytes("/var/log/messages", None)?;
                (buf, true, None, false)
            }
        }
    } else {
        let (buf, file_size, trunc) = log_tail_bytes(path, since_bytes)?;
        (buf, false, Some(file_size), trunc)
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut matches = text
        .lines()
        .rev()
        .filter(|l| !kernel_only || l.contains("kernel:"))
        .filter(|l| l.contains(grep.unwrap_or_default()));
    let mut lines: Vec<String> = matches
        .by_ref()
        .take(max_lines.clamp(1, 2000))
        .map(str::to_owned)
        .collect();
    let truncated =
        truncated || (size.is_some() && since_bytes.is_some() && matches.next().is_some());
    lines.reverse();
    Ok(LogTail {
        lines,
        size,
        truncated,
    })
}

pub(crate) fn run_tool_timeout(
    program: &str,
    args: &[&str],
    env: &[(&str, &str)],
    timeout_ms: u64,
) -> io::Result<()> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    wait_tool(cmd.spawn()?, program, timeout_ms)
}

pub(crate) fn wait_tool(
    mut child: std::process::Child,
    program: &str,
    timeout_ms: u64,
) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            let mut stderr = String::new();
            if let Some(mut err) = child.stderr.take() {
                let _ = err.read_to_string(&mut stderr);
            }
            let msg = stderr.trim();
            return Err(io::Error::other(if msg.is_empty() {
                format!("{program} exited with {status}")
            } else {
                format!("{program}: {msg}")
            }));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{program} timed out"),
            ));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_reports_bytes_and_handles_missing_paths() {
        let stats = storage_for(c"/").unwrap();
        assert!(stats.total_bytes > 0);
        assert!(stats.used_bytes <= stats.total_bytes);
        assert!(stats.available_bytes <= stats.total_bytes - stats.used_bytes);
        assert!(storage_for(c"/proc/self/kscd-missing-volume").is_none());
    }

    #[test]
    fn cpu_uses_interval_excluding_iowait_and_duplicate_guest_ticks() {
        let start = CpuTicks::parse("cpu 100 0 50 300 5 0 0 0 20 0").unwrap();
        let end = CpuTicks::parse("cpu 110 1 55 360 25 1 2 1 24 1").unwrap();
        assert_eq!(end.percent_since(start), Some(20.0));
        assert_eq!(start.percent_since(end), None);
        assert_eq!(start.percent_since(start), None);
        assert!(CpuTicks::parse("cpu 100 0").is_none());
        assert!(CpuTicks::parse("cpu0 10 0 0 0 0 0 0 0").is_none());
    }

    #[test]
    fn memory_uses_available_and_handles_missing_data() {
        let m = parse_memory("MemTotal: 979852 kB\nMemFree: 209852 kB\nMemAvailable: 494152 kB");
        assert_eq!(m.used_kb, Some(485700));
        assert_eq!(parse_memory("MemTotal: 100 kB").used_kb, None);
        assert_eq!(
            parse_memory("MemTotal: 100 kB\nMemAvailable: 101 kB").used_kb,
            None
        );
        assert_eq!(
            parse_memory("MemTotal: 100 kB\nMemAvailable: 0 kB").used_kb,
            Some(100)
        );
    }

    #[test]
    fn distinguish_readers_from_mentions() {
        let mut names = Vec::new();
        identify_apps(b"sh\0-c\0grep KPPMainApp /tmp/koreader\0", &mut names);
        assert!(names.is_empty());
        identify_apps(
            b"/var/tmp/luajit\0/mnt/us/sakurareader/scripts/kindle-bootstrap.lua\0",
            &mut names,
        );
        identify_apps(b"/usr/bin/KPPMainApp\0", &mut names);
        assert_eq!(names, ["luajit", "sakurareader", "KPPMainApp"]);
    }

    #[test]
    fn test_safe_log_path() {
        assert!(is_safe_log_path("dmesg"));
        assert!(is_safe_log_path("/mnt/us/sakurareader/sakura.log"));
        assert!(is_safe_log_path("/var/log/Xorg.0.log"));
        assert!(is_safe_log_path("/tmp/test.log"));
        assert!(!is_safe_log_path("/etc/shadow"));
        assert!(!is_safe_log_path("/mnt/us/../../etc/shadow"));
    }

    #[test]
    fn log_snapshot_respects_sampled_size_and_byte_limit() {
        let mut file = io::Cursor::new(b"old\nnew\nmore\n");
        let (chunk, cursor, truncated) = read_log_snapshot(&mut file, 8, Some(4)).unwrap();
        assert_eq!(chunk, b"new\n");
        assert!(!truncated);
        let (next, _, _) = read_log_snapshot(&mut file, 13, Some(cursor)).unwrap();
        assert_eq!(next, b"more\n");
        assert_eq!(
            read_log_snapshot(&mut file, 14, Some(cursor))
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );

        let size = MAX_TAIL_BYTES + 1;
        let mut file = io::Cursor::new(vec![b'x'; size as usize]);
        let (tail, _, truncated) = read_log_snapshot(&mut file, size, Some(0)).unwrap();
        assert_eq!(tail.len() as u64, MAX_TAIL_BYTES);
        assert!(truncated);
        assert!(!read_log_snapshot(&mut file, size, Some(1)).unwrap().2);
    }

    #[test]
    fn test_log_tail_since_cursor_and_truncation() {
        let dir = std::env::temp_dir().join(format!("ksc-log-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.log");
        let path_str = path.to_str().unwrap();

        fs::write(&path, "line1\nline2\n").unwrap();
        let initial = read_log_tail_since(path_str, 50, None, None).unwrap();
        assert_eq!(initial.lines, ["line1", "line2"]);
        assert_eq!(initial.size, Some(12));
        assert!(!initial.truncated);

        // Same offset returns empty delta.
        let empty = read_log_tail_since(path_str, 50, None, initial.size).unwrap();
        assert!(empty.lines.is_empty());
        assert_eq!(empty.size, Some(12));
        assert!(!empty.truncated);

        // Appending returns only new lines.
        fs::write(&path, "line1\nline2\nline3\nwarn4\n").unwrap();
        let delta = read_log_tail_since(path_str, 50, None, initial.size).unwrap();
        assert_eq!(delta.lines, ["line3", "warn4"]);
        assert_eq!(delta.size, Some(24));
        assert!(!delta.truncated);

        // Grep applies only to delta lines.
        let limited = read_log_tail_since(path_str, 1, None, initial.size).unwrap();
        assert_eq!(limited.lines, ["warn4"]);
        assert!(limited.truncated);
        let filtered = read_log_tail_since(path_str, 1, Some("warn"), initial.size).unwrap();
        assert_eq!(filtered.lines, ["warn4"]);
        assert!(!filtered.truncated);

        // Truncating / rotating sets truncated=true and reads from the new start.
        fs::write(&path, "rotated\n").unwrap();
        let rotated = read_log_tail_since(path_str, 50, None, delta.size).unwrap();
        assert_eq!(rotated.lines, ["rotated"]);
        assert_eq!(rotated.size, Some(8));
        assert!(rotated.truncated);

        let _ = fs::remove_dir_all(&dir);
    }
}
