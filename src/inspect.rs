// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Read the Kindle window manager's layout without touching the framebuffer.

use std::io::{self, Read};
use std::process::{Command, Stdio};

use serde::Serialize;

const TOOL: &str = "/usr/bin/xwininfo";
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Serialize)]
pub(crate) struct Report {
    ok: bool,
    source: &'static str,
    screen_width: i32,
    screen_height: i32,
    windows: Vec<Window>,
}

#[derive(Debug, Serialize)]
struct Window {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    app: Option<String>,
    #[serde(rename = "box")]
    bounds: [i32; 4],
    partial: bool,
}

pub(crate) fn windows() -> io::Result<Report> {
    let mut child = Command::new(TOOL)
        .args(["-root", "-tree", "-stats"])
        .env_clear()
        .env("DISPLAY", ":0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| io::Error::other("xwininfo unavailable"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    // Drain while waiting: even a normal tree can exceed the pipe capacity.
    let bytes = std::thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
            Ok::<_, io::Error>(bytes)
        });
        crate::sysinfo::wait_tool(child, TOOL, 1500)
            .map_err(|_| io::Error::other("X11 window inspection unavailable"))?;
        reader
            .join()
            .map_err(|_| io::Error::other("window read failed"))?
    })?;
    if bytes.len() > MAX_BYTES as usize {
        return Err(io::Error::other("window tree too large"));
    }
    parse_tree(&String::from_utf8_lossy(&bytes))
}

// Half-open rectangles. xwininfo lists root children from front to back.
// Keep the uncovered parts of the display so several windows together can
// hide a background window. X11 opacity is an approximation on E-Ink.
#[derive(Clone, Copy)]
struct Rect(i32, i32, i32, i32);

impl Rect {
    fn area(self) -> i64 {
        i64::from(self.2 - self.0) * i64::from(self.3 - self.1)
    }

    fn uncover(self, front: Rect, remaining: &mut Vec<Rect>) -> i64 {
        let x = self.0.max(front.0);
        let y = self.1.max(front.1);
        let r = self.2.min(front.2);
        let b = self.3.min(front.3);
        if r <= x || b <= y {
            remaining.push(self);
            return 0;
        }
        for part in [
            Rect(self.0, self.1, self.2, y),
            Rect(self.0, b, self.2, self.3),
            Rect(self.0, y, x, b),
            Rect(r, y, self.2, b),
        ] {
            if part.area() > 0 {
                remaining.push(part);
            }
        }
        Rect(x, y, r, b).area()
    }
}

fn parse_window(line: &str) -> Option<Window> {
    // Kindle xwininfo adds MapState and prints absolute offsets as +X+Y,
    // including "+-1" for negative coordinates. Ignore nested helper windows.
    let line = line
        .strip_prefix("     0x")?
        .strip_suffix(" MapState=IsViewable")?;
    let mut fields = line.split_ascii_whitespace().rev();
    let (x, y) = fields.next()?.strip_prefix('+')?.split_once('+')?;
    let (w, h) = fields.next()?.split_once('+')?.0.split_once('x')?;
    let (w, h) = (w.parse::<u16>().ok()?, h.parse::<u16>().ok()?);
    if w <= 1 || h <= 1 {
        return None;
    }
    // Only return short identifiers, never arbitrary titles or the raw tree.
    let title = line.split('"').nth(1)?;
    let tag = |key: &str| {
        title
            .split('_')
            .find_map(|part| part.strip_prefix(key))
            .filter(|v| {
                !v.is_empty()
                    && v.len() <= 96
                    && v.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
            })
    };
    let name = tag("N:").unwrap_or("window");
    let app = tag("ID:")
        .filter(|id| *id != "system")
        .or_else(|| tag("KIWI:"));
    Some(Window {
        name: name.to_owned(),
        app: app.map(str::to_owned),
        bounds: [
            x.parse::<i16>().ok()?.into(),
            y.parse::<i16>().ok()?.into(),
            w.into(),
            h.into(),
        ],
        partial: false,
    })
}

fn parse_tree(tree: &str) -> io::Result<Report> {
    let dimension = |prefix: &str| {
        tree.lines()
            .rev()
            .find_map(|line| line.trim().strip_prefix(prefix))
            .and_then(|v| v.trim().parse::<u16>().ok())
            .filter(|v| *v > 0)
            .map(i32::from)
            .ok_or_else(|| io::Error::other("missing X11 screen size"))
    };
    let screen_width = dimension("Width:")?;
    let screen_height = dimension("Height:")?;
    let mut remaining = vec![Rect(0, 0, screen_width, screen_height)];
    let mut windows = Vec::new();
    for mut window in tree.lines().filter_map(parse_window) {
        let [x, y, w, h] = window.bounds;
        let rect = Rect(x, y, x + w, y + h);
        let mut next = Vec::new();
        let visible: i64 = remaining
            .into_iter()
            .map(|area| area.uncover(rect, &mut next))
            .sum();
        remaining = next;
        if visible > 0 {
            window.partial = visible < rect.area();
            windows.push(window);
        }
        if remaining.is_empty() {
            break;
        }
        if windows.len() > 128 || remaining.len() > 1024 {
            return Err(io::Error::other("window layout too complex"));
        }
    }
    if windows.is_empty() {
        return Err(io::Error::other("no mapped Kindle X11 windows found"));
    }
    Ok(Report {
        ok: true,
        source: "x11",
        screen_width,
        screen_height,
        windows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kindle_stack_culls_covered_windows_and_marks_overlaps() {
        let tree = r#"
     0x5 "L:D_N:pillowAlert_KIWI:com.lab126.pillow_ID:system": ("pillowd" "Pillowd")  927x416+167+635  +167+635  MapState=IsViewable
        0xaa "L:A_N:child": ()  50x50+0+0  +0+0  MapState=IsViewable
     0x4 "L:C_N:searchBar_KIWI:com.lab126.KPPMainApp": ()  1272x115+0+0  +0+0  MapState=IsViewable
     0x3 "L:A_N:application_ID:com.lab126.webview": ()  1272x1581+0+115  +0+115  MapState=IsViewable
     0x2 "L:A_N:application_ID:blankBackground": ()  1272x1696+0+0  +0+0  MapState=IsViewable
     0x1 "L:KB_N:keyboard": ()  1272x584+0+1112  +0+1112  MapState=IsViewable
  Width: 1272
  Height: 1696
"#;
        let report = parse_tree(tree).unwrap();
        assert_eq!(report.windows.len(), 3);
        let alert = &report.windows[0];
        assert_eq!(alert.name, "pillowAlert");
        assert_eq!(alert.app.as_deref(), Some("com.lab126.pillow"));
        assert_eq!(alert.bounds, [167, 635, 927, 416]);
        assert!(!alert.partial);
        assert_eq!(report.windows[1].name, "searchBar");
        assert!(report.windows[2].partial);
    }

    #[test]
    fn skips_hidden_and_offscreen_windows_and_omits_raw_titles() {
        let tree = r#"
     0x1 "L:A_N:hidden": ()  80x60+0+0  +0+0  MapState=IsUnMapped
     0x2 "L:A_N:away": ()  80x60+80+0  +80+0  MapState=IsViewable
     0x3 "Private title": ()  80x60+-5+0  +-5+0  MapState=IsViewable
  Width: 80
  Height: 60
"#;
        let report = parse_tree(tree).unwrap();
        assert_eq!(report.windows.len(), 1);
        assert_eq!(report.windows[0].bounds, [-5, 0, 80, 60]);
        assert!(report.windows[0].partial);
        assert!(!serde_json::to_string(&report).unwrap().contains("Private"));
    }

    #[test]
    fn incomplete_or_generic_x11_output_is_unavailable() {
        assert!(parse_tree("").is_err());
        assert!(
            parse_tree("     0x1 \"abc\": ()  80x60+0+0  +0+0\n  Width: 80\n  Height: 60").is_err()
        );
    }
}
