// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Browser console capture, driven by the same script users can run over SSH.

use std::process::{Command, Stdio};
use std::sync::Mutex;

const SCRIPT: &str = include_str!("../scripts/browser-console.sh");
static LOCK: Mutex<()> = Mutex::new(());

pub struct Console {
    pub enabled: bool,
    pub path: String,
}

fn run(action: &str) -> Result<String, String> {
    let out = Command::new("sh")
        .args(["-c", SCRIPT, "browser-console", action])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

fn parse_state(out: &str) -> Option<Console> {
    let mut lines = out.lines();
    let enabled = match lines.next()? {
        "on" => true,
        "off" => false,
        _ => return None,
    };
    let path = lines.next()?.to_owned();
    Some(Console { enabled, path })
}

pub fn state() -> Result<Console, String> {
    parse_state(&run("state")?).ok_or_else(|| "Unexpected console state".to_owned())
}

/// Turning capture on or off closes the Kindle browser.
pub fn set(enabled: bool) -> Result<Console, String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    run(if enabled { "on" } else { "off" })?;
    state()
}

/// Keep console messages and their continuation lines, dropping Chromium's own.
pub fn console_records(lines: Vec<String>) -> Vec<String> {
    let mut keep = false;
    lines
        .into_iter()
        .filter(|line| {
            if let Some(header) = record_header(line) {
                keep = header.contains(":CONSOLE(");
            }
            keep
        })
        .collect()
}

/// `[pid:tid:date/time:LEVEL:file(line)]`
fn record_header(line: &str) -> Option<&str> {
    let header = line.strip_prefix('[')?.split_once("] ")?.0;
    let (pid, rest) = header.split_once(':')?;
    let numeric = !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit());
    (numeric && rest.contains('/')).then_some(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_console_records_with_their_continuations() {
        let log = [
            "orphan continuation",
            "[1:2:1226/101010.1:ERROR:gl.cc(280)] GPU noise",
            "[1:2:1226/101010.2:INFO:CONSOLE(1)] \"first",
            "[1] second\", source: http://example/a.js (3)",
            "[1:2:1226/101010.3:ERROR:gpu.cc(1)] more noise",
        ];
        let kept = console_records(log.iter().map(|s| s.to_string()).collect());
        assert_eq!(kept, log[2..4]);
    }

    #[test]
    fn parses_script_state() {
        let console = parse_state("on\n/tmp/ksc-browser.log\n").unwrap();
        assert!(console.enabled);
        assert_eq!(console.path, "/tmp/ksc-browser.log");
        assert!(parse_state("maybe\n/tmp/x\n").is_none());
    }
}
