// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Bounded in-memory ring buffer for live CLI / agent / API activity logs.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_ENTRIES: usize = 500;

#[derive(Clone, Debug, serde::Serialize)]
pub struct ActivityEntry {
    pub seq: u64,
    pub ts: u64,
    pub client: String,
    pub action: String,
    pub detail: String,
    pub status: u16,
    pub duration_ms: u64,
    pub ok: bool,
    pub line: String,
}

struct ActivityInner {
    next_seq: u64,
    entries: VecDeque<ActivityEntry>,
}

pub struct ActivityLog {
    inner: Mutex<ActivityInner>,
    latest_seq: AtomicU64,
}

impl Default for ActivityLog {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityLog {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(ActivityInner {
                next_seq: 1,
                entries: VecDeque::with_capacity(MAX_ENTRIES),
            }),
            latest_seq: AtomicU64::new(0),
        }
    }

    pub fn record(
        &self,
        client: &str,
        action: &str,
        detail: String,
        status: u16,
        duration_ms: u64,
    ) -> ActivityEntry {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let ok = (200..400).contains(&status);
        let status_label = status_label(status);
        let detail = sanitize_single_line(&detail);
        let line = format_entry_line(ts, client, action, &detail, &status_label, duration_ms);

        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = inner.next_seq;
        inner.next_seq = inner.next_seq.saturating_add(1);
        let entry = ActivityEntry {
            seq,
            ts,
            client: client.to_string(),
            action: action.to_string(),
            detail,
            status,
            duration_ms,
            ok,
            line,
        };
        if inner.entries.len() >= MAX_ENTRIES {
            inner.entries.pop_front();
        }
        inner.entries.push_back(entry.clone());
        self.latest_seq.store(seq, Ordering::Release);
        entry
    }

    pub fn latest_seq(&self) -> u64 {
        self.latest_seq.load(Ordering::Acquire)
    }

    pub fn since(&self, after_seq: u64) -> Vec<ActivityEntry> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .entries
            .iter()
            .filter(|e| e.seq > after_seq)
            .cloned()
            .collect()
    }

    pub fn tail_lines(&self, max_lines: usize, grep: Option<&str>) -> (Vec<String>, u64) {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let filter = grep.unwrap_or_default();
        let mut lines: Vec<String> = inner
            .entries
            .iter()
            .rev()
            .filter(|e| e.line.contains(filter))
            .take(max_lines.clamp(1, 2000))
            .map(|e| e.line.clone())
            .collect();
        lines.reverse();
        let seq = inner.entries.back().map_or(0, |e| e.seq);
        (lines, seq)
    }
}

fn sanitize_single_line(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

fn status_label(status: u16) -> String {
    if (200..400).contains(&status) {
        "ok".to_string()
    } else {
        format!("err {status}")
    }
}

fn format_utc_time(ts_ms: u64) -> String {
    let total_secs = ts_ms / 1000;
    let ms = ts_ms % 1000;
    let secs_of_day = total_secs % 86_400;
    let hours = secs_of_day / 3600;
    let minutes = (secs_of_day % 3600) / 60;
    let seconds = secs_of_day % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}.{ms:03}")
}

fn format_entry_line(
    ts_ms: u64,
    client: &str,
    action: &str,
    detail: &str,
    status_label: &str,
    duration_ms: u64,
) -> String {
    let time = format_utc_time(ts_ms);
    if detail.is_empty() {
        format!("[{time}] [{client}] {action} -> {status_label} ({duration_ms}ms)")
    } else {
        format!("[{time}] [{client}] {action} {detail} -> {status_label} ({duration_ms}ms)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_entry_line_omits_empty_detail_and_formats_utc() {
        // 01:02:03.456 UTC on epoch day 0
        let ts = ((3600 + 2 * 60 + 3) * 1000) + 456;
        assert_eq!(
            format_entry_line(ts, "cli", "tap", "(100,200) 55ms changed", "ok", 123),
            "[01:02:03.456] [cli] tap (100,200) 55ms changed -> ok (123ms)"
        );
        assert_eq!(
            format_entry_line(ts, "cli", "info", "", "err 401", 4),
            "[01:02:03.456] [cli] info -> err 401 (4ms)"
        );
    }

    #[test]
    fn records_monotonic_seq_since_and_tail_grep() {
        let log = ActivityLog::new();
        assert_eq!(log.latest_seq(), 0);
        assert!(log.tail_lines(10, None).0.is_empty());

        let e1 = log.record("cli", "info", String::new(), 200, 12);
        let e2 = log.record("web", "tap", "(10,20) 55ms changed".into(), 200, 90);
        let e3 = log.record("api", "auth", "POST /api/tap unauthorized".into(), 401, 1);
        assert_eq!((e1.seq, e2.seq, e3.seq), (1, 2, 3));
        assert_eq!(log.latest_seq(), 3);
        assert!(e1.ok && e2.ok && !e3.ok);

        let since1 = log.since(1);
        assert_eq!(since1.len(), 2);
        assert_eq!(since1[0].seq, 2);
        assert_eq!(since1[1].seq, 3);

        let (filtered, seq) = log.tail_lines(50, Some("[cli]"));
        assert_eq!(seq, 3);
        assert_eq!(filtered.len(), 1);
        assert!(filtered[0].contains("[cli] info"));

        let (last_one, _) = log.tail_lines(1, None);
        assert_eq!(last_one.len(), 1);
        assert!(last_one[0].contains("err 401"));
    }

    #[test]
    fn evicts_oldest_entries_at_capacity() {
        let log = ActivityLog::new();
        for i in 0..(MAX_ENTRIES + 25) {
            log.record("cli", "ping", format!("#{i}"), 200, 1);
        }
        assert_eq!(log.latest_seq(), (MAX_ENTRIES + 25) as u64);
        let all = log.since(0);
        assert_eq!(all.len(), MAX_ENTRIES);
        assert_eq!(all.first().unwrap().seq, 26);
        assert_eq!(all.last().unwrap().seq, (MAX_ENTRIES + 25) as u64);
        assert!(all.first().unwrap().detail == "#25");
    }
}
