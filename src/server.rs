// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Minimal multi-threaded HTTP/1.1 + REST + SSE server for `kscd`.

use std::collections::HashMap;
use std::fmt::Display;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::activity::ActivityLog;
use crate::browser;
use crate::fb::{self, FrameOptions};
use crate::input::{self, InputDevices, TouchDeviceInfo};
use crate::live::{Encoded, LiveScreen};
use crate::sysinfo;

const INDEX_HTML: &str = include_str!("web/index.html");

#[derive(Clone)]
pub struct AppState {
    pub fb_device: String,
    pub live: Arc<LiveScreen>,
    pub activity: Arc<ActivityLog>,
    pub input: Arc<InputDevices>,
    pub input_lock: Arc<Mutex<()>>,
    pub token: Option<String>,
    pub rotate_override: Option<u32>,
}

impl AppState {
    fn log_activity(
        &self,
        client: &str,
        action: &str,
        detail: impl Into<String>,
        status: u16,
        started: Instant,
    ) {
        self.activity.record(
            client,
            action,
            detail.into(),
            status,
            started.elapsed().as_millis() as u64,
        );
        self.live.notify_observers();
    }
}

fn extract_client(req: &HttpRequest) -> String {
    let raw = req
        .headers
        .get("x-ksc-client")
        .map(String::as_str)
        .unwrap_or("")
        .trim();
    let sanitized: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/'))
        .take(32)
        .collect();
    if sanitized.is_empty() {
        "api".to_string()
    } else {
        sanitized
    }
}

#[derive(Debug)]
struct HttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

pub fn run_server(bind: &str, state: AppState) -> io::Result<()> {
    let listener = TcpListener::bind(bind)?;
    println!("kscd listening on http://{}", bind);
    if state.token.is_some() {
        println!("Authentication: Bearer token enabled");
    }
    println!("Framebuffer: {}", state.fb_device);
    match &state.input.touch {
        Some(t) => println!(
            "Touchscreen: {} ({}) {}..{} x {}..{} [{:?}]",
            t.device, t.name, t.min_x, t.max_x, t.min_y, t.max_y, t.protocol
        ),
        None => println!("Touchscreen: not detected"),
    }

    let workers = Arc::new(());
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                // Each connection consumes a stack and may hold several frame buffers.
                if Arc::strong_count(&workers) > 12 {
                    continue;
                }
                let worker = workers.clone();
                let st = state.clone();
                let _ = thread::Builder::new()
                    .stack_size(512 * 1024)
                    .spawn(move || {
                        let _worker = worker;
                        let _ = handle_connection(stream, st);
                    });
            }
            Err(e) => {
                eprintln!("accept error: {}", e);
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    Ok(())
}

fn handle_connection(stream: TcpStream, state: AppState) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);

    let req = match read_request(&mut reader) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(()),
        Err(e) => return write_error(&mut writer, "400 Bad Request", e),
    };

    if let Some(origin) = req.headers.get("origin") {
        let host = req.headers.get("host").map(String::as_str).unwrap_or("");
        if !is_same_origin(origin, host) {
            return write_error(&mut writer, "403 Forbidden", "cross-origin request denied");
        }
    }
    if req.method == "OPTIONS" {
        return write_response(&mut writer, "204 No Content", "text/plain", b"", &[]);
    }

    let started = Instant::now();
    let client = extract_client(&req);

    // Health check and static index remain accessible; API checks token when set.
    if req.path.starts_with("/api/")
        && req.path != "/api/health"
        && !is_authorized(&req, &state.token)
    {
        state.log_activity(
            &client,
            "auth",
            format!("{} {} unauthorized", req.method, req.path),
            401,
            started,
        );
        return write_error(&mut writer, "401 Unauthorized", "unauthorized");
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => write_response(
            &mut writer,
            "200 OK",
            "text/html; charset=utf-8",
            INDEX_HTML.as_bytes(),
            &[("Cache-Control", "no-store")],
        ),
        ("GET", "/style.css") => write_response(
            &mut writer,
            "200 OK",
            "text/css; charset=utf-8",
            include_bytes!("web/style.css"),
            &[("Cache-Control", "no-store")],
        ),
        ("GET", "/app.js") => write_response(
            &mut writer,
            "200 OK",
            "text/javascript; charset=utf-8",
            include_bytes!("web/app.js"),
            &[("Cache-Control", "no-store")],
        ),
        ("GET", "/api/health") => {
            if client != "web" {
                state.log_activity(&client, "health", "", 200, started);
            }
            write_json(
                &mut writer,
                "200 OK",
                &serde_json::json!({"ok": true, "version": env!("CARGO_PKG_VERSION")}),
            )
        }
        ("GET", "/api/info") => handle_info(&mut writer, &state, &client, started),
        ("GET", "/api/inspect") => match crate::inspect::windows() {
            Ok(report) => {
                state.log_activity(&client, "inspect", "", 200, started);
                write_json(&mut writer, "200 OK", &report)
            }
            Err(err) => {
                state.log_activity(&client, "inspect", "", 503, started);
                write_error(&mut writer, "503 Service Unavailable", err)
            }
        },
        ("GET", "/api/screen") => handle_screen(&mut writer, &req, &state, &client, started),
        ("GET", "/api/screen/wait") => {
            handle_screen_wait(&mut writer, &req, &state, &client, started)
        }
        ("GET", "/api/logs") => handle_logs(&mut writer, &req, &state, &client, started),
        ("GET", "/api/browser-console") => write_json(
            &mut writer,
            "200 OK",
            &match browser::state() {
                Ok(console) => console_body(&console),
                Err(err) => serde_json::json!({"ok": true, "available": false, "error": err}),
            },
        ),
        ("POST", "/api/browser-console") => {
            handle_browser_console(&mut writer, &req, &state, &client, started)
        }
        ("GET", "/api/events") => handle_events(
            &mut writer,
            &state,
            req.query.get("metrics").is_some_and(|v| v == "1"),
            req.query.get("activity").is_some_and(|v| v == "1"),
        ),
        ("POST", "/api/tap") => {
            handle_press(&mut writer, &req, &state, 55, "tap", &client, started)
        }
        ("POST", "/api/hold") => {
            handle_press(&mut writer, &req, &state, 800, "hold", &client, started)
        }
        ("POST", "/api/swipe") => handle_swipe(&mut writer, &req, &state, &client, started),
        ("POST", "/api/pinch") => handle_pinch(&mut writer, &req, &state, &client, started),
        ("POST", "/api/key") => handle_key(&mut writer, &req, &state, &client, started),
        ("POST", "/api/repaint") => handle_repaint(&mut writer, &req, &state, &client, started),
        _ => write_json(
            &mut writer,
            "404 Not Found",
            &serde_json::json!({"ok": false, "error": "not found", "path": req.path}),
        ),
    }
}

fn is_same_origin(origin: &str, host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .is_some_and(|origin_host| origin_host.eq_ignore_ascii_case(host))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn read_request<R: BufRead>(reader: &mut R) -> io::Result<Option<HttpRequest>> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid or oversized HTTP headers",
        )
    };
    let mut head = reader.by_ref().take(16 * 1024);
    let mut request_line = String::new();
    let n = head.read_line(&mut request_line)?;
    if n == 0 {
        return Ok(None);
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid request line",
        ));
    }
    let method = parts[0].to_uppercase();
    let raw_target = parts[1];
    let (path, query_str) = match raw_target.split_once('?') {
        Some((p, q)) => (p.to_string(), q),
        None => (raw_target.to_string(), ""),
    };
    let query = parse_query(query_str);

    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        let hn = head.read_line(&mut line)?;
        if hn == 0 {
            return Err(invalid());
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                if headers.contains_key(&key) {
                    return Err(invalid());
                }
                content_length = val.parse().map_err(|_| invalid())?;
            } else if key == "transfer-encoding" {
                return Err(invalid());
            }
            headers.insert(key, val);
        }
    }

    if content_length > 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request body too large",
        ));
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    Ok(Some(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
    }))
}

fn parse_query(qs: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in qs.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_authorized(req: &HttpRequest, token: &Option<String>) -> bool {
    let expected = match token {
        Some(t) if !t.is_empty() => t.as_bytes(),
        _ => return true,
    };
    if let Some(auth) = req.headers.get("authorization") {
        if let Some(bearer) = auth.strip_prefix("Bearer ") {
            if constant_time_eq(bearer.trim().as_bytes(), expected) {
                return true;
            }
        }
    }
    if let Some(qt) = req.query.get("token") {
        if constant_time_eq(qt.as_bytes(), expected) {
            return true;
        }
    }
    false
}

fn handle_info(
    writer: &mut TcpStream,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let mut fb_info = fb::query_fb_info(&state.fb_device).ok();
    if let (Some(info), Some(rot)) = (&mut fb_info, state.rotate_override) {
        info.rotate = rot;
    }
    let info = sysinfo::collect_device_info(fb_info, (*state.input).clone());
    if client != "web" {
        state.log_activity(client, "info", "", 200, started);
    }
    write_json(writer, "200 OK", &info)
}

fn handle_screen(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let invert = req
        .query
        .get("invert")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let scale = req
        .query
        .get("scale")
        .map_or(Some(1.0), |v| v.parse::<f32>().ok());
    let crop = req.query.get("crop").and_then(|v| parse_crop(v));
    let rotate_param = req.query.get("rotate").and_then(|v| v.parse::<u32>().ok());
    let is_live_poll = req.query.get("live").is_some_and(|v| v == "1");
    let should_log = client != "web" || !is_live_poll;
    let screen_detail = |scale_val: f32| {
        let mut parts = vec![format!("scale={scale_val}")];
        if let Some(c) = req.query.get("crop") {
            parts.push(format!("crop={c}"));
        }
        if let Some(r) = rotate_param {
            parts.push(format!("rotate={r}"));
        }
        if invert {
            parts.push("invert".to_string());
        }
        parts.join(" ")
    };
    let bad_options = "invalid scale, crop or rotation";
    if !scale.is_some_and(|v| (0.1..=2.0).contains(&v))
        || (req.query.contains_key("crop") && !matches!(crop, Some((_, _, 1.., 1..))))
        || (req.query.contains_key("rotate") && !matches!(rotate_param, Some(0 | 90 | 180 | 270)))
    {
        if should_log {
            state.log_activity(client, "screen", bad_options, 400, started);
        }
        return write_error(writer, "400 Bad Request", bad_options);
    }
    let scale = scale.unwrap_or(1.0);
    let detail = screen_detail(scale);

    let live = LiveScreen::scale_index(scale)
        .filter(|_| is_live_poll && !invert && crop.is_none() && rotate_param.is_none());
    let capture = if live.is_some() {
        state
            .live
            .snapshot(&state.fb_device, Duration::from_millis(120))
    } else {
        fb::capture_gray_frame(&state.fb_device, invert).map(|(_, frame)| Arc::new(frame))
    };
    let frame = match capture {
        Ok(res) => res,
        Err(e) => {
            if should_log {
                state.log_activity(client, "screen", detail, 500, started);
            }
            return write_error(writer, "500 Internal Server Error", e);
        }
    };

    let rotation = rotate_param.or(state.rotate_override).unwrap_or(0);
    let (dw, dh) = fb::rotated_dims(frame.width, frame.height, rotation);
    if crop.is_some_and(|(x, y, _, _)| x >= dw || y >= dh) {
        if should_log {
            state.log_activity(client, "screen", detail, 400, started);
        }
        return write_error(writer, "400 Bad Request", bad_options);
    }
    // The frame hash identifies raw pixels. The ETag identifies this PNG variant.
    let (x, y, w, h) = crop.unwrap_or((0, 0, dw, dh));
    let etag = format!(
        "\"{}-{rotation}-{x}-{y}-{w}-{h}-{scale}-{invert}\"",
        frame.hash
    );
    let base = req.headers.get("if-none-match").map(|v| v.trim());
    let mut headers = vec![
        ("ETag", etag.as_str()),
        ("X-Frame-Hash", frame.hash.as_str()),
        ("Cache-Control", "no-store"),
    ];
    if base == Some(etag.as_str()) {
        if should_log {
            state.log_activity(client, "screen", detail, 304, started);
        }
        return write_response(writer, "304 Not Modified", "image/png", b"", &headers);
    }

    let opts = FrameOptions {
        scale,
        crop,
        rotate: Some(rotation),
    };
    let encoded = if let Some(index) = live {
        state.live.render(index, frame.clone(), &opts, &etag, base)
    } else {
        let (data, width, height) =
            fb::transform_gray(&frame.gray, frame.width, frame.height, &opts);
        fb::encode_png_gray(&data, width, height).map(|png| Encoded {
            width,
            height,
            white: frame.gray.iter().all(|p| *p == 255),
            png: Arc::new(png),
            patch: None,
        })
    };
    let image = match encoded {
        Ok(image) => image,
        Err(e) => {
            if should_log {
                state.log_activity(client, "screen", detail, 500, started);
            }
            return write_error(writer, "500 Internal Server Error", e);
        }
    };
    let width = image.width.to_string();
    let height = image.height.to_string();
    headers.extend([
        ("X-Screen-White", if image.white { "1" } else { "0" }),
        ("X-Screen-Width", width.as_str()),
        ("X-Screen-Height", height.as_str()),
    ]);
    if let Some((hash, rect)) = &image.patch {
        headers.push(("X-Frame-Base", hash.as_str()));
        let Some(rect) = rect else {
            if should_log {
                state.log_activity(client, "screen", detail, 204, started);
            }
            return write_response(writer, "204 No Content", "image/png", b"", &headers);
        };
        headers.push(("X-Frame-Rect", rect.as_str()));
    }
    if should_log {
        state.log_activity(client, "screen", detail, 200, started);
    }
    write_response(writer, "200 OK", "image/png", &image.png, &headers)
}

fn parse_crop(s: &str) -> Option<(u32, u32, u32, u32)> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 4 {
        return None;
    }
    Some((
        parts[0].trim().parse().ok()?,
        parts[1].trim().parse().ok()?,
        parts[2].trim().parse().ok()?,
        parts[3].trim().parse().ok()?,
    ))
}

fn wait_for_frame_settle(
    state: &AppState,
    since: &str,
    timeout_ms: u64,
    settle_ms: u64,
    interval_ms: u64,
) -> (bool, bool, String, u64) {
    let start = Instant::now();
    let timeout = Duration::from_millis(timeout_ms.min(60_000));
    let settle = Duration::from_millis(settle_ms.min(15_000));
    let interval = Duration::from_millis(interval_ms.clamp(30, 2000));

    let mut changed = false;
    let mut last_hash = String::new();
    let mut last_change = start;

    loop {
        let Ok(frame) = state
            .live
            .snapshot(&state.fb_device, Duration::from_millis(20))
        else {
            return (
                changed,
                false,
                String::new(),
                start.elapsed().as_millis() as u64,
            );
        };
        if !changed {
            if frame.hash != since {
                changed = true;
                last_hash = frame.hash.clone();
                last_change = Instant::now();
                if settle.is_zero() {
                    return (true, true, last_hash, start.elapsed().as_millis() as u64);
                }
            } else if start.elapsed() >= timeout {
                return (
                    false,
                    false,
                    frame.hash.clone(),
                    start.elapsed().as_millis() as u64,
                );
            }
        } else {
            if frame.hash != last_hash {
                last_hash = frame.hash.clone();
                last_change = Instant::now();
            }
            if last_change.elapsed() >= settle {
                return (true, true, last_hash, start.elapsed().as_millis() as u64);
            }
            if start.elapsed() >= timeout {
                return (true, false, last_hash, start.elapsed().as_millis() as u64);
            }
        }
        let remaining_timeout = timeout.saturating_sub(start.elapsed());
        let wait_step = if changed {
            let remaining_settle = settle.saturating_sub(last_change.elapsed());
            interval.min(remaining_timeout).min(remaining_settle)
        } else {
            interval.min(remaining_timeout)
        };
        if !wait_step.is_zero() {
            thread::sleep(wait_step);
        }
    }
}

fn handle_screen_wait(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let since = match req.query.get("since") {
        Some(s) if !s.is_empty() => s.clone(),
        _ => match state.live.snapshot(&state.fb_device, Duration::ZERO) {
            Ok(frame) => frame.hash.clone(),
            Err(_) => {
                if client != "web" {
                    state.log_activity(client, "wait", "framebuffer unavailable", 503, started);
                }
                return write_error(writer, "503 Service Unavailable", "framebuffer unavailable");
            }
        },
    };
    let timeout_ms = req
        .query
        .get("timeout_ms")
        .and_then(|v| v.parse().ok())
        .unwrap_or(5000);
    let settle_ms = req
        .query
        .get("settle_ms")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let interval_ms = req
        .query
        .get("interval_ms")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let (changed, settled, hash, elapsed_ms) =
        wait_for_frame_settle(state, &since, timeout_ms, settle_ms, interval_ms);
    if hash.is_empty() {
        if client != "web" {
            state.log_activity(client, "wait", "framebuffer unavailable", 503, started);
        }
        return write_error(writer, "503 Service Unavailable", "framebuffer unavailable");
    }
    if client != "web" {
        let detail = if settle_ms > 0 {
            format!("timeout={timeout_ms}ms settle={settle_ms}ms -> changed={changed} settled={settled}")
        } else {
            format!("timeout={timeout_ms}ms settle={settle_ms}ms -> changed={changed}")
        };
        state.log_activity(client, "wait", detail, 200, started);
    }
    write_json(
        writer,
        "200 OK",
        &serde_json::json!({
            "ok": true,
            "changed": changed,
            "settled": settled,
            "hash": hash,
            "elapsed_ms": elapsed_ms
        }),
    )
}

#[derive(Deserialize)]
struct ConsoleReq {
    enabled: bool,
}

fn console_body(console: &browser::Console) -> serde_json::Value {
    serde_json::json!({
        "ok": true,
        "available": true,
        "enabled": console.enabled,
        "path": console.path,
    })
}

fn handle_browser_console(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let body: ConsoleReq = match parse_json_body(writer, req) {
        Ok(body) => body,
        Err(res) => return res,
    };
    let action = if body.enabled { "on" } else { "off" };
    match browser::set(body.enabled) {
        Ok(console) => {
            state.log_activity(client, "browser-console", action, 200, started);
            write_json(writer, "200 OK", &console_body(&console))
        }
        Err(err) => {
            state.log_activity(client, "browser-console", action, 409, started);
            write_error(writer, "409 Conflict", err)
        }
    }
}

/// `path=browser`: the console messages of the capture log, wherever it lives.
fn read_browser_log(
    lines: usize,
    grep: Option<&str>,
    since_bytes: Option<u64>,
) -> io::Result<sysinfo::LogTail> {
    let console = browser::state().map_err(io::Error::other)?;
    let mut out = match sysinfo::read_log_tail_since(&console.path, 2000, None, since_bytes) {
        Ok(out) => out,
        // Capture has never been turned on since the last reboot.
        Err(e) if e.kind() == io::ErrorKind::NotFound => sysinfo::LogTail {
            lines: Vec::new(),
            size: Some(0),
            truncated: false,
        },
        Err(e) => return Err(e),
    };
    let mut kept = browser::console_records(out.lines);
    kept.retain(|line| line.contains(grep.unwrap_or_default()));
    kept.drain(..kept.len().saturating_sub(lines.clamp(1, 2000)));
    out.lines = kept;
    Ok(out)
}

fn handle_logs(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let path = req
        .query
        .get("path")
        .map(|s| s.as_str())
        .unwrap_or("/mnt/us/sakurareader/sakura.log");
    let lines = req
        .query
        .get("lines")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100);
    let grep = req.query.get("grep").map(|s| s.as_str());

    if path == "activity" {
        let (out_lines, seq) = state.activity.tail_lines(lines, grep);
        let body = serde_json::json!({
            "ok": true,
            "path": "activity",
            "count": out_lines.len(),
            "lines": out_lines,
            "seq": seq,
        });
        return write_json(writer, "200 OK", &body);
    }

    let since_bytes = match req.query.get("since_bytes") {
        None => None,
        Some(raw) => match raw.parse::<u64>() {
            Ok(v) => Some(v),
            Err(_) => {
                if client != "web" {
                    state.log_activity(
                        client,
                        "logs",
                        format!("{path} invalid since_bytes"),
                        400,
                        started,
                    );
                }
                return write_error(writer, "400 Bad Request", "invalid since_bytes");
            }
        },
    };

    let format_grep = || {
        grep.filter(|g| !g.is_empty()).map(|g| {
            let truncated: String = g.chars().take(40).collect();
            format!(" grep={truncated}")
        })
    };

    let tail = if path == "browser" {
        read_browser_log(lines, grep, since_bytes)
    } else {
        sysinfo::read_log_tail_since(path, lines, grep, since_bytes)
    };
    match tail {
        Ok(out) => {
            if client != "web" {
                let extra = format_grep().unwrap_or_default();
                state.log_activity(
                    client,
                    "logs",
                    format!("{path} ({} lines){extra}", out.lines.len()),
                    200,
                    started,
                );
            }
            let mut body = serde_json::json!({
                "ok": true,
                "path": path,
                "count": out.lines.len(),
                "lines": out.lines,
            });
            if let Some(size) = out.size {
                body["size"] = serde_json::json!(size);
            }
            if out.truncated {
                body["truncated"] = serde_json::json!(true);
            }
            write_json(writer, "200 OK", &body)
        }
        Err(e) => {
            if client != "web" {
                let extra = format_grep().unwrap_or_default();
                state.log_activity(client, "logs", format!("{path}{extra}"), 400, started);
            }
            write_error(writer, "400 Bad Request", e)
        }
    }
}

fn finish_action_wait(
    state: &AppState,
    resp: &mut serde_json::Value,
    detail: String,
    before: Option<&str>,
    wait_change_ms: u64,
    settle_ms: u64,
) -> String {
    if wait_change_ms == 0 {
        return detail;
    }
    // Repaint can recover a missing framebuffer, but without a baseline we
    // cannot tell whether the pixels changed. Keep the successful action.
    let (changed, settled, hash, elapsed_ms) = before.map_or_else(Default::default, |hash| {
        wait_for_frame_settle(state, hash, wait_change_ms, settle_ms, 100)
    });
    // The action already ran. A failed read must not invite an automatic replay.
    resp["elapsed_ms"] = serde_json::json!(elapsed_ms);
    if hash.is_empty() {
        resp["wait_error"] = serde_json::json!("framebuffer unavailable");
        format!("{detail} wait_error")
    } else {
        resp["changed"] = serde_json::json!(changed);
        if settle_ms > 0 {
            resp["settled"] = serde_json::json!(settled);
        }
        resp["hash"] = serde_json::json!(hash);
        let status = if changed { "changed" } else { "unchanged" };
        format!("{detail} {status}")
    }
}

struct GestureMeta<'a> {
    client: &'a str,
    action: &'a str,
    detail: String,
    started: Instant,
}

fn send_gesture(
    writer: &mut TcpStream,
    state: &AppState,
    meta: GestureMeta<'_>,
    wait_change_ms: u64,
    settle_ms: u64,
    mut resp: serde_json::Value,
    inject: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let GestureMeta {
        client,
        action,
        detail,
        started,
    } = meta;
    let Ok(guard) = state.input_lock.try_lock() else {
        state.log_activity(client, action, format!("{detail} busy"), 409, started);
        return write_error(writer, "409 Conflict", "input busy");
    };
    // Take the baseline under the same lock as the gesture. Never queue stale commands.
    let before = if wait_change_ms > 0 {
        match fb::capture_hash(&state.fb_device) {
            Ok(hash) => Some(hash),
            Err(_) => {
                drop(guard);
                state.log_activity(
                    client,
                    action,
                    format!("{detail} fb_unavailable"),
                    503,
                    started,
                );
                return write_error(writer, "503 Service Unavailable", "framebuffer unavailable");
            }
        }
    } else {
        None
    };
    let result = inject();
    drop(guard);
    if let Err(e) = result {
        state.log_activity(client, action, detail, 500, started);
        return write_error(writer, "500 Internal Server Error", e);
    }
    input::reset_idle_timer();
    state.live.activity();
    let final_detail = finish_action_wait(
        state,
        &mut resp,
        detail,
        before.as_deref(),
        wait_change_ms,
        settle_ms,
    );
    state.log_activity(client, action, final_detail, 200, started);
    write_json(writer, "200 OK", &resp)
}

fn handle_events(
    writer: &mut TcpStream,
    state: &AppState,
    metrics: bool,
    activity: bool,
) -> io::Result<()> {
    let header = "HTTP/1.1 200 OK\r\n\
Content-Type: text/event-stream\r\n\
Cache-Control: no-cache\r\n\
Connection: keep-alive\r\n\
\r\n";
    writer.write_all(header.as_bytes())?;
    writer.flush()?;

    let mut sampler = metrics.then(sysinfo::MetricsSampler::new);
    let mut last_activity_seq = state.activity.latest_seq();
    let mut last_hash = String::new();
    let mut last_sent = Instant::now();
    loop {
        if let Some(hash) = state
            .live
            .poll_with_wake(&state.fb_device, &last_hash, || {
                activity && state.activity.latest_seq() != last_activity_seq
            })?
        {
            if hash != last_hash || last_sent.elapsed() >= Duration::from_secs(7) {
                let event = if hash == last_hash {
                    "heartbeat"
                } else {
                    "frame"
                };
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                writeln!(
                    writer,
                    "event: {event}\ndata: {{\"hash\":\"{hash}\",\"ts\":{ts}}}\n"
                )?;
                writer.flush()?;
                last_hash = hash;
                last_sent = Instant::now();
            }
        }
        if activity && state.activity.latest_seq() != last_activity_seq {
            let entries = state.activity.since(last_activity_seq);
            for entry in entries {
                last_activity_seq = entry.seq;
                let data = serde_json::json!({"activity": entry});
                writeln!(writer, "event: activity\ndata: {data}\n")?;
            }
            writer.flush()?;
        }
        if let Some(meter) = sampler.as_mut() {
            if meter.elapsed() >= Duration::from_secs(2) {
                let data = serde_json::json!({"metrics": meter.sample()});
                writeln!(writer, "event: metrics\ndata: {data}\n")?;
                writer.flush()?;
            }
        }
    }
}

fn require_touch_and_fb(state: &AppState) -> Result<(TouchDeviceInfo, fb::FbInfo), String> {
    let mut touch = state
        .input
        .touch
        .clone()
        .ok_or_else(|| "no touchscreen device detected".to_string())?;
    let fb_info = fb::query_fb_info(&state.fb_device).map_err(|e| e.to_string())?;
    touch.apply_screen_bounds(fb_info.width, fb_info.height);
    Ok((touch, fb_info))
}

fn resolve_xy(
    x: Option<f64>,
    y: Option<f64>,
    nx: Option<f64>,
    ny: Option<f64>,
    fb_info: &fb::FbInfo,
    rotate: u32,
) -> Result<(f64, f64), String> {
    let (dw, dh) = fb::rotated_dims(fb_info.width, fb_info.height, rotate);
    match (x, y, nx, ny) {
        (Some(px), Some(py), None, None)
            if (0.0..dw as f64).contains(&px) && (0.0..dh as f64).contains(&py) =>
        {
            Ok((px, py))
        }
        (None, None, Some(rx), Some(ry))
            if (0.0..=1.0).contains(&rx) && (0.0..=1.0).contains(&ry) =>
        {
            Ok((
                rx * (dw.saturating_sub(1) as f64),
                ry * (dh.saturating_sub(1) as f64),
            ))
        }
        _ => Err("provide one in-range pair (x, y) or (nx, ny)".to_string()),
    }
}

fn parse_json_body<T: DeserializeOwned>(
    writer: &mut TcpStream,
    req: &HttpRequest,
) -> Result<T, io::Result<()>> {
    serde_json::from_slice(&req.body).map_err(|e| write_error(writer, "400 Bad Request", e))
}

#[derive(Deserialize)]
struct TapReq {
    x: Option<f64>,
    y: Option<f64>,
    nx: Option<f64>,
    ny: Option<f64>,
    duration_ms: Option<u64>,
    wait_change_ms: Option<u64>,
    settle_ms: Option<u64>,
}

fn handle_press(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    default_duration_ms: u64,
    action: &str,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let body: TapReq = match parse_json_body(writer, req) {
        Ok(b) => b,
        Err(res) => {
            state.log_activity(client, action, "invalid json", 400, started);
            return res;
        }
    };
    let (touch, fb_info) = match require_touch_and_fb(state) {
        Ok(v) => v,
        Err(e) => {
            state.log_activity(client, action, &e, 500, started);
            return write_error(writer, "500 Internal Server Error", e);
        }
    };
    let rotate = state.rotate_override.unwrap_or(0);
    let (px, py) = match resolve_xy(body.x, body.y, body.nx, body.ny, &fb_info, rotate) {
        Ok(v) => v,
        Err(e) => {
            state.log_activity(client, action, &e, 400, started);
            return write_error(writer, "400 Bad Request", e);
        }
    };
    let (dw, dh) = fb::rotated_dims(fb_info.width, fb_info.height, rotate);
    let duration_ms = body
        .duration_ms
        .unwrap_or(default_duration_ms)
        .clamp(10, 10_000);
    let (tx, ty) = input::map_screen_to_touch(px, py, dw, dh, &touch, rotate);
    let detail = format!("({px:.0},{py:.0}) {duration_ms}ms");
    send_gesture(
        writer,
        state,
        GestureMeta {
            client,
            action,
            detail,
            started,
        },
        body.wait_change_ms.unwrap_or(0),
        body.settle_ms.unwrap_or(0),
        serde_json::json!({
            "ok": true,
            "x": tx,
            "y": ty,
            "duration_ms": duration_ms
        }),
        || input::inject_tap(&touch, tx, ty, duration_ms),
    )
}

#[derive(Deserialize)]
struct SwipeReq {
    x1: Option<f64>,
    y1: Option<f64>,
    x2: Option<f64>,
    y2: Option<f64>,
    nx1: Option<f64>,
    ny1: Option<f64>,
    nx2: Option<f64>,
    ny2: Option<f64>,
    direction: Option<String>,
    distance: Option<f64>,
    duration_ms: Option<u64>,
    steps: Option<u32>,
    wait_change_ms: Option<u64>,
    settle_ms: Option<u64>,
}

fn handle_swipe(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let body: SwipeReq = match parse_json_body(writer, req) {
        Ok(b) => b,
        Err(res) => {
            state.log_activity(client, "swipe", "invalid json", 400, started);
            return res;
        }
    };
    let (touch, fb_info) = match require_touch_and_fb(state) {
        Ok(v) => v,
        Err(e) => {
            state.log_activity(client, "swipe", &e, 500, started);
            return write_error(writer, "500 Internal Server Error", e);
        }
    };
    let rotate = state.rotate_override.unwrap_or(0);
    let (dw, dh) = fb::rotated_dims(fb_info.width, fb_info.height, rotate);

    let (px1, py1, px2, py2) = if let Some(dir) = &body.direction {
        let d = body.distance.unwrap_or(0.6).clamp(0.1, 0.9);
        let half = d / 2.0;
        let (rx1, ry1, rx2, ry2) = match dir.to_lowercase().as_str() {
            "left" => (0.5 + half, 0.5, 0.5 - half, 0.5),
            "right" => (0.5 - half, 0.5, 0.5 + half, 0.5),
            "up" => (0.5, 0.5 + half, 0.5, 0.5 - half),
            "down" => (0.5, 0.5 - half, 0.5, 0.5 + half),
            _ => {
                state.log_activity(client, "swipe", format!("invalid dir={dir}"), 400, started);
                return write_error(writer, "400 Bad Request", "invalid direction");
            }
        };
        (
            rx1 * (dw.saturating_sub(1) as f64),
            ry1 * (dh.saturating_sub(1) as f64),
            rx2 * (dw.saturating_sub(1) as f64),
            ry2 * (dh.saturating_sub(1) as f64),
        )
    } else {
        let p1 = match resolve_xy(body.x1, body.y1, body.nx1, body.ny1, &fb_info, rotate) {
            Ok(v) => v,
            Err(e) => {
                state.log_activity(client, "swipe", &e, 400, started);
                return write_error(writer, "400 Bad Request", e);
            }
        };
        let p2 = match resolve_xy(body.x2, body.y2, body.nx2, body.ny2, &fb_info, rotate) {
            Ok(v) => v,
            Err(e) => {
                state.log_activity(client, "swipe", &e, 400, started);
                return write_error(writer, "400 Bad Request", e);
            }
        };
        (p1.0, p1.1, p2.0, p2.1)
    };

    let (tx1, ty1) = input::map_screen_to_touch(px1, py1, dw, dh, &touch, rotate);
    let (tx2, ty2) = input::map_screen_to_touch(px2, py2, dw, dh, &touch, rotate);
    let duration_ms = body.duration_ms.unwrap_or(250).clamp(10, 10_000);
    let steps = body.steps.unwrap_or(15).clamp(2, 120);
    let timing = input::MotionTiming::swipe(duration_ms, steps);
    let wait_change_ms = body.wait_change_ms.unwrap_or(0);
    let settle_ms = body.settle_ms.unwrap_or(0);
    let detail = if let Some(dir) = &body.direction {
        format!("dir={} {duration_ms}ms", dir.to_lowercase())
    } else {
        format!("({px1:.0},{py1:.0})->({px2:.0},{py2:.0}) {duration_ms}ms")
    };
    send_gesture(
        writer,
        state,
        GestureMeta {
            client,
            action: "swipe",
            detail,
            started,
        },
        wait_change_ms,
        settle_ms,
        serde_json::json!({
            "ok": true,
            "x1": tx1, "y1": ty1,
            "x2": tx2, "y2": ty2,
            "duration_ms": duration_ms,
            "min_duration_ms": timing.min_duration_ms(),
            "steps": steps
        }),
        || input::inject_swipe(&touch, tx1, ty1, tx2, ty2, timing),
    )
}

#[derive(Deserialize)]
struct PinchReq {
    x: Option<f64>,
    y: Option<f64>,
    nx: Option<f64>,
    ny: Option<f64>,
    start_dist: Option<i32>,
    end_dist: Option<i32>,
    duration_ms: Option<u64>,
    steps: Option<u32>,
}

fn handle_pinch(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let body: PinchReq = match parse_json_body(writer, req) {
        Ok(b) => b,
        Err(res) => {
            state.log_activity(client, "pinch", "invalid json", 400, started);
            return res;
        }
    };
    let (touch, fb_info) = match require_touch_and_fb(state) {
        Ok(v) => v,
        Err(e) => {
            state.log_activity(client, "pinch", &e, 500, started);
            return write_error(writer, "500 Internal Server Error", e);
        }
    };
    let rotate = state.rotate_override.unwrap_or(0);
    let center = body.x.is_none() && body.y.is_none() && body.nx.is_none() && body.ny.is_none();
    let point = if center {
        (Some(0.5), Some(0.5))
    } else {
        (body.nx, body.ny)
    };
    let (px, py) = match resolve_xy(body.x, body.y, point.0, point.1, &fb_info, rotate) {
        Ok(xy) => xy,
        Err(e) => {
            state.log_activity(client, "pinch", &e, 400, started);
            return write_error(writer, "400 Bad Request", e);
        }
    };
    let (dw, dh) = fb::rotated_dims(fb_info.width, fb_info.height, rotate);
    let (cx, cy) = input::map_screen_to_touch(px, py, dw, dh, &touch, rotate);
    let start_dist = body.start_dist.unwrap_or(120);
    let end_dist = body.end_dist.unwrap_or(420);
    let duration_ms = body.duration_ms.unwrap_or(300).clamp(10, 10_000);
    let steps = body.steps.unwrap_or(15).clamp(2, 120);
    let timing = input::MotionTiming::pinch(duration_ms, steps);
    let min_duration_ms = timing.min_duration_ms();
    let detail = format!("({px:.0},{py:.0}) {start_dist}->{end_dist}");

    let Ok(guard) = state.input_lock.try_lock() else {
        state.log_activity(client, "pinch", format!("{detail} busy"), 409, started);
        return write_error(writer, "409 Conflict", "input busy");
    };
    let result = input::inject_pinch(&touch, cx, cy, start_dist, end_dist, timing);
    drop(guard);
    match result {
        Ok(()) => {
            input::reset_idle_timer();
            state.live.activity();
            state.log_activity(client, "pinch", detail, 200, started);
            write_json(
                writer,
                "200 OK",
                &serde_json::json!({
                    "ok": true, "cx": cx, "cy": cy,
                    "start_dist": start_dist, "end_dist": end_dist,
                    "duration_ms": duration_ms, "steps": steps,
                    "min_duration_ms": min_duration_ms
                }),
            )
        }
        Err(e) => {
            let (status, code) = if matches!(
                e.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
            ) {
                ("400 Bad Request", 400)
            } else {
                ("500 Internal Server Error", 500)
            };
            state.log_activity(client, "pinch", detail, code, started);
            write_error(writer, status, e)
        }
    }
}

#[derive(Deserialize)]
struct KeyReq {
    key: Option<String>,
    code: Option<u16>,
    hold_ms: Option<u64>,
    device: Option<String>,
}

fn handle_key(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let body: KeyReq = match parse_json_body(writer, req) {
        Ok(b) => b,
        Err(res) => {
            state.log_activity(client, "key", "invalid json", 400, started);
            return res;
        }
    };
    let (key_label, code) = if let Some(c) = body.code {
        (c.to_string(), c)
    } else if let Some(name) = &body.key {
        match input::key_name_to_code(name) {
            Some(c) => (name.clone(), c),
            None => {
                let msg = format!("unknown key: {name}");
                state.log_activity(client, "key", &msg, 400, started);
                return write_error(writer, "400 Bad Request", msg);
            }
        }
    } else {
        state.log_activity(client, "key", "missing key", 400, started);
        return write_error(writer, "400 Bad Request", "provide 'key' or 'code'");
    };

    let via_powerd = code == input::KEY_POWER
        && body.code.is_none()
        && body.device.is_none()
        && body.hold_ms.is_none()
        && state
            .input
            .power_key
            .as_ref()
            .is_some_and(|k| k.name == "bd71828-pwrkey")
        && Path::new(input::LIPC_SET).is_file();
    let dev = body
        .device
        .or_else(|| state.input.key_device(code).map(|k| k.device.clone()));
    let Some(dev) = dev.filter(|dev| input::supports_key(dev, code)) else {
        state.log_activity(
            client,
            "key",
            format!("{key_label} unsupported"),
            400,
            started,
        );
        return write_error(writer, "400 Bad Request", "unsupported key or device");
    };

    let via = if via_powerd { "powerd" } else { "evdev" };
    let detail = format!("{key_label} via={via}");
    let Ok(guard) = state.input_lock.try_lock() else {
        state.log_activity(client, "key", format!("{detail} busy"), 409, started);
        return write_error(writer, "409 Conflict", "input busy");
    };
    let result = if via_powerd {
        input::toggle_power()
    } else {
        input::inject_key(&dev, code, body.hold_ms.unwrap_or(80))
    };
    drop(guard);
    match result {
        Ok(()) => {
            if code != input::KEY_POWER {
                input::reset_idle_timer();
            }
            state.live.activity();
            state.log_activity(client, "key", detail, 200, started);
            write_json(
                writer,
                "200 OK",
                &serde_json::json!({"ok": true, "device": dev, "code": code, "via": via}),
            )
        }
        Err(e) => {
            state.log_activity(client, "key", detail, 500, started);
            write_error(writer, "500 Internal Server Error", e)
        }
    }
}

#[derive(Default, Deserialize)]
struct RepaintReq {
    home: Option<bool>,
    flash: Option<bool>,
    wait_change_ms: Option<u64>,
    settle_ms: Option<u64>,
}

fn handle_repaint(
    writer: &mut TcpStream,
    req: &HttpRequest,
    state: &AppState,
    client: &str,
    started: Instant,
) -> io::Result<()> {
    let body: RepaintReq = if req.body.is_empty() {
        RepaintReq::default()
    } else {
        match parse_json_body(writer, req) {
            Ok(b) => b,
            Err(res) => {
                state.log_activity(client, "repaint", "invalid json", 400, started);
                return res;
            }
        }
    };
    let home = body.home.unwrap_or(false);
    let flash = body.flash.unwrap_or(true);
    let wait_change_ms = body.wait_change_ms.unwrap_or(0).min(60_000);
    let settle_ms = body.settle_ms.unwrap_or(0).min(15_000);
    let timeout_ms = 3000;

    let before = if wait_change_ms > 0 {
        state
            .live
            .snapshot(&state.fb_device, Duration::ZERO)
            .ok()
            .map(|frame| frame.hash.clone())
    } else {
        None
    };

    let mut actions: Vec<&'static str> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut run_action = |action: &'static str,
                          err_prefix: &str,
                          prog: &str,
                          args: &[&str],
                          env: &[(&str, &str)]| {
        match sysinfo::run_tool_timeout(prog, args, env, timeout_ms) {
            Ok(()) => actions.push(action),
            Err(e) => errors.push(format!("{err_prefix}: {e}")),
        }
    };

    if home && Path::new(input::LIPC_SET).exists() {
        run_action(
            "pillow-enable",
            "pillow",
            input::LIPC_SET,
            &["com.lab126.pillow", "disableEnablePillow", "enable"],
            &[],
        );
        run_action(
            "home",
            "home",
            input::LIPC_SET,
            &[
                "com.lab126.appmgrd",
                "start",
                "app://com.lab126.booklet.home",
            ],
            &[],
        );
    }

    if Path::new("/usr/bin/xrefresh").exists() && Path::new("/tmp/.X11-unix/X0").exists() {
        run_action(
            "xrefresh",
            "xrefresh",
            "/usr/bin/xrefresh",
            &[],
            &[("DISPLAY", ":0")],
        );
    }

    if flash {
        let eips = ["/usr/sbin/eips", "/usr/bin/eips"]
            .into_iter()
            .find(|p| Path::new(p).exists());
        if let Some(eips_bin) = eips {
            run_action("eips-flash", "eips", eips_bin, &["-f", ""], &[]);
        }
    }

    if actions.is_empty() && errors.is_empty() {
        state.log_activity(client, "repaint", "no repaint tool", 501, started);
        return write_error(
            writer,
            "501 Not Implemented",
            "no repaint tool available on this device",
        );
    }
    if actions.is_empty() {
        state.log_activity(client, "repaint", errors.join(", "), 500, started);
        return write_json(
            writer,
            "500 Internal Server Error",
            &serde_json::json!({"ok": false, "actions": [], "errors": errors}),
        );
    }

    state.live.activity();
    let mut resp = serde_json::json!({
        "ok": true,
        "actions": actions,
    });
    if !errors.is_empty() {
        resp["errors"] = serde_json::json!(errors);
    }
    let detail = finish_action_wait(
        state,
        &mut resp,
        actions.join(","),
        before.as_deref(),
        wait_change_ms,
        settle_ms,
    );
    state.log_activity(client, "repaint", detail, 200, started);
    write_json(writer, "200 OK", &resp)
}

fn write_error(writer: &mut TcpStream, status: &str, msg: impl Display) -> io::Result<()> {
    write_json(
        writer,
        status,
        &serde_json::json!({"ok": false, "error": msg.to_string()}),
    )
}

fn write_json<T: serde::Serialize>(
    writer: &mut TcpStream,
    status: &str,
    value: &T,
) -> io::Result<()> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    write_response(writer, status, "application/json", &body, &[])
}

fn write_response(
    writer: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    extra_headers: &[(&str, &str)],
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        status,
        content_type
    );
    if !matches!(status, "204 No Content" | "304 Not Modified") {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    for (k, v) in extra_headers {
        head.push_str(&format!("{}: {}\r\n", k, v));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes())?;
    if !body.is_empty() {
        writer.write_all(body)?;
    }
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn repaint_without_baseline_reports_wait_error_after_success() {
        let state = AppState {
            fb_device: String::new(),
            live: Default::default(),
            activity: Default::default(),
            input: Arc::new(InputDevices {
                supported_keys: vec![],
                touch: None,
                power_key: None,
                page_keys: None,
                all_names: vec![],
            }),
            input_lock: Default::default(),
            token: None,
            rotate_override: None,
        };
        let mut resp = serde_json::json!({"ok": true, "actions": ["xrefresh"]});
        let detail = finish_action_wait(&state, &mut resp, "xrefresh".into(), None, 0, 0);
        assert!(resp.get("wait_error").is_none());
        let detail = finish_action_wait(&state, &mut resp, detail, None, 500, 100);
        assert_eq!(detail, "xrefresh wait_error");
        assert_eq!(resp["ok"], true);
        assert_eq!(resp["actions"][0], "xrefresh");
        assert_eq!(resp["wait_error"], "framebuffer unavailable");
        assert_eq!(resp["elapsed_ms"], 0);
        assert!(resp.get("changed").is_none());
        assert!(resp.get("settled").is_none());
    }

    #[test]
    fn test_parse_query_and_decode() {
        let q = parse_query("scale=0.5&path=%2Fmnt%2Fus%2Fsakura.log&msg=hello+world");
        assert_eq!(q.get("scale").map(|s| s.as_str()), Some("0.5"));
        assert_eq!(
            q.get("path").map(|s| s.as_str()),
            Some("/mnt/us/sakura.log")
        );
        assert_eq!(q.get("msg").map(|s| s.as_str()), Some("hello world"));
    }

    #[test]
    fn test_read_request_and_auth() {
        let raw = "POST /api/tap?token=abc HTTP/1.1\r\nHost: kindle\r\nContent-Length: 17\r\n\r\n{\"x\":100,\"y\":200}";
        let mut cur = Cursor::new(raw.as_bytes());
        let req = read_request(&mut cur).unwrap().unwrap();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/api/tap");
        assert_eq!(req.body, b"{\"x\":100,\"y\":200}");
        assert!(is_authorized(&req, &Some("abc".to_string())));
        assert!(!is_authorized(&req, &Some("wrong".to_string())));
        assert!(is_authorized(&req, &None));

        let raw_hdr = "GET /api/info HTTP/1.1\r\nAuthorization: Bearer secret123\r\n\r\n";
        let mut cur2 = Cursor::new(raw_hdr.as_bytes());
        let req2 = read_request(&mut cur2).unwrap().unwrap();
        assert!(is_authorized(&req2, &Some("secret123".to_string())));
    }

    #[test]
    fn rejects_incomplete_oversized_and_ambiguous_headers() {
        for headers in [
            "Host: kindle",
            "Content-Length: abc\r\n\r\n",
            "Content-Length: 0\r\nContent-Length: 0\r\n\r\n",
            &format!("Host: {}\r\n\r\n", "a".repeat(16384)),
        ] {
            let raw = format!("GET / HTTP/1.1\r\n{headers}");
            assert!(read_request(&mut Cursor::new(raw)).is_err());
        }
    }

    #[test]
    fn test_parse_crop() {
        assert_eq!(parse_crop("10,20,300,400"), Some((10, 20, 300, 400)));
        assert_eq!(parse_crop("bad"), None);
    }

    #[test]
    fn test_same_origin_and_constant_time_eq() {
        assert!(is_same_origin("http://Kindle:6789", "kindle:6789"));
        assert!(is_same_origin("https://192.0.2.10:6789", "192.0.2.10:6789"));
        assert!(!is_same_origin("http://", ""));
        assert!(!is_same_origin("http://evil.example", "kindle:6789"));
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }
}
