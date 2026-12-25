// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Linux evdev auto-detection and input injection (MT Protocol B / A + keys).
//!
//! IMPORTANT: On 32-bit ARM Linux (including Kindle kernel 5.15 armv7l), the
//! kernel expects a 16-byte `struct input_event` with 32-bit `tv_sec`/`tv_usec`.
//! Rust's `libc::input_event` on musl 1.2+ uses 64-bit `time_t` (24 bytes),
//! which misaligns multi-event writes! Therefore we define `RawInputEvent`
//! explicitly using `#[repr(C)]` with `u32` timestamps on 32-bit targets.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::sync::atomic::{AtomicI32, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// Event types
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;

// Sync codes
const SYN_REPORT: u16 = 0x00;
const SYN_MT_REPORT: u16 = 0x02;

// Key codes
const BTN_TOUCH: u16 = 0x14a;
const BTN_TOOL_FINGER: u16 = 0x145;
pub const KEY_POWER: u16 = 116;
const KEY_HOME: u16 = 102;
const KEY_BACK: u16 = 158;
const KEY_UP: u16 = 103;
const KEY_DOWN: u16 = 108;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_PAGEUP: u16 = 104;
const KEY_PAGEDOWN: u16 = 109;
const KEY_ENTER: u16 = 28;

// Absolute axis codes
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_TOUCH_MAJOR: u16 = 0x30;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TOOL_TYPE: u16 = 0x37;
const ABS_MT_TRACKING_ID: u16 = 0x39;

#[cfg(target_pointer_width = "32")]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawInputEvent {
    tv_sec: u32,
    tv_usec: u32,
    type_: u16,
    code: u16,
    value: i32,
}

#[cfg(target_pointer_width = "64")]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawInputEvent {
    tv_sec: i64,
    tv_usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

impl RawInputEvent {
    fn new(type_: u16, code: u16, value: i32) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        #[cfg(target_pointer_width = "32")]
        {
            Self {
                tv_sec: now.as_secs() as u32,
                tv_usec: now.subsec_micros(),
                type_,
                code,
                value,
            }
        }
        #[cfg(target_pointer_width = "64")]
        {
            Self {
                tv_sec: now.as_secs() as i64,
                tv_usec: now.subsec_micros() as i64,
                type_,
                code,
                value,
            }
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        unsafe {
            std::slice::from_raw_parts(
                (self as *const Self) as *const u8,
                std::mem::size_of::<Self>(),
            )
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct InputAbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[cfg(unix)]
extern "C" {
    fn ioctl(fd: i32, request: usize, ...) -> i32;
}

// EVIOCGABS(axis) = _IOR('E', 0x40 + axis, struct input_absinfo)
fn eviocgabs(axis: u16) -> usize {
    0x8018_4540 + axis as usize
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchProtocol {
    MtB,
    MtA,
    SingleTouch,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct TouchDeviceInfo {
    pub device: String,
    pub name: String,
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub estimated_x: bool,
    pub estimated_y: bool,
    pub max_slots: i32,
    pub has_tracking_id: bool,
    pub tracking_id_range: Option<(i32, i32)>,
    pub protocol: TouchProtocol,
    pub has_btn_touch: bool,
    pub has_tool_finger: bool,
    pub has_touch_major: bool,
    pub has_tool_type: bool,
}

impl TouchDeviceInfo {
    fn read_axes(&mut self, query: impl Fn(u16) -> Option<InputAbsInfo>) {
        let (x, y) = match self.protocol {
            TouchProtocol::SingleTouch => (ABS_X, ABS_Y),
            _ => (ABS_MT_POSITION_X, ABS_MT_POSITION_Y),
        };
        if let Some(a) = query(x).filter(|a| a.maximum > a.minimum) {
            self.min_x = a.minimum;
            self.max_x = a.maximum;
            self.estimated_x = false;
        }
        if let Some(a) = query(y).filter(|a| a.maximum > a.minimum) {
            self.min_y = a.minimum;
            self.max_y = a.maximum;
            self.estimated_y = false;
        }
        if self.has_tracking_id {
            self.tracking_id_range = query(ABS_MT_TRACKING_ID)
                .filter(|a| a.minimum >= 0 && a.maximum >= a.minimum)
                .map(|a| (a.minimum, a.maximum));
        }
        // Highest confirmed slot index. Two slots also need two distinct IDs.
        if self.protocol == TouchProtocol::MtB
            && self.tracking_id_range.is_none_or(|(min, max)| min != max)
        {
            self.max_slots = query(ABS_MT_SLOT).map_or(0, |a| a.maximum.max(0));
        }
    }

    // Use native pixels for an unreadable axis, before any display rotation.
    pub fn apply_screen_bounds(&mut self, width: u32, height: u32) {
        if self.estimated_x {
            self.max_x = width.saturating_sub(1).min(i32::MAX as u32) as i32;
        }
        if self.estimated_y {
            self.max_y = height.saturating_sub(1).min(i32::MAX as u32) as i32;
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct KeyDeviceInfo {
    pub device: String,
    pub name: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct InputDevices {
    pub supported_keys: Vec<String>,
    pub touch: Option<TouchDeviceInfo>,
    pub power_key: Option<KeyDeviceInfo>,
    pub page_keys: Option<KeyDeviceInfo>,
    pub all_names: Vec<(String, String)>,
}

impl InputDevices {
    pub fn key_device(&self, code: u16) -> Option<&KeyDeviceInfo> {
        match code {
            KEY_PAGEUP | KEY_PAGEDOWN => self.page_keys.as_ref().or(self.power_key.as_ref()),
            _ => self.power_key.as_ref(),
        }
    }
}

static TRACKING_ID: AtomicI32 = AtomicI32::new(100);

fn tracking_id(touch: &TouchDeviceInfo, slot: i32) -> i32 {
    // PW12 Xorg ignored touches with IDs starting at 100 even though evdev
    // reported them. Mirror pt_mt's two contact slots. The input lock and
    // TRACKING_ID=-1 release let the next gesture reuse a completed slot.
    let (min, max) = touch.tracking_id_range.unwrap_or((0, 65_535));
    let limited = min > 100 || max < 64_999;
    if touch.protocol == TouchProtocol::MtB && (touch.name == "pt_mt" || limited) {
        return min.saturating_add(slot).min(max);
    }
    let id = take_tracking_id(&TRACKING_ID);
    if limited {
        min + (i64::from(id) % (i64::from(max - min) + 1)) as i32
    } else {
        id
    }
}

fn take_tracking_id(counter: &AtomicI32) -> i32 {
    let id = counter.fetch_add(1, Ordering::Relaxed);
    100 + (i64::from(id) - 100).rem_euclid(64_900) as i32
}

/// Parse `/proc/bus/input/devices` and inspect event capabilities.
pub fn discover_input_devices(
    override_touch: Option<&str>,
    override_key: Option<&str>,
) -> InputDevices {
    let content = fs::read_to_string("/proc/bus/input/devices").unwrap_or_default();
    let mut devices = discover_from_proc(&content, override_touch, override_key);
    if let Some(touch) = &mut devices.touch {
        if let Ok(file) = fs::File::open(&touch.device) {
            use std::os::fd::AsRawFd;
            touch.read_axes(|axis| query_abs(file.as_raw_fd(), axis));
        }
    }
    devices
}

fn discover_from_proc(
    content: &str,
    override_touch: Option<&str>,
    override_key: Option<&str>,
) -> InputDevices {
    let blocks = parse_proc_input_devices(content);

    let mut all_names = Vec::new();
    let mut touch: Option<TouchDeviceInfo> = None;
    let mut power_key: Option<KeyDeviceInfo> = None;
    let mut page_keys = None;

    for b in &blocks {
        if let Some(ev) = &b.event {
            let dev_path = format!("/dev/input/{}", ev);
            all_names.push((dev_path.clone(), b.name.clone()));

            let lower = b.name.to_lowercase();
            if let Some(ov) = override_touch {
                if dev_path == ov {
                    touch = Some(touch_capabilities(
                        &dev_path, &b.name, &b.key_hex, &b.abs_hex,
                    ));
                }
            } else if touch.is_none()
                && !b.external
                && !is_excluded_touch_name(&lower)
                && is_known_touch_name(&lower)
                && has_multitouch_axes(b)
            {
                touch = Some(touch_capabilities(
                    &dev_path, &b.name, &b.key_hex, &b.abs_hex,
                ));
            }

            // Oasis page buttons can be separate from the power switch.
            // Avoid selecting a full keyboard or an external USB/BT device.
            if override_key.is_none()
                && page_keys.is_none()
                && !b.external
                && has_bit(&b.key_hex, KEY_PAGEUP)
                && has_bit(&b.key_hex, KEY_PAGEDOWN)
                && !has_bit(&b.key_hex, KEY_ENTER)
            {
                page_keys = Some(KeyDeviceInfo {
                    device: dev_path.clone(),
                    name: b.name.clone(),
                });
            }
            if let Some(ov) = override_key {
                if dev_path == ov {
                    power_key = Some(KeyDeviceInfo {
                        device: dev_path.clone(),
                        name: b.name.clone(),
                    });
                }
            } else if power_key.is_none()
                && !b.external
                && has_bit(&b.key_hex, KEY_POWER)
                && is_known_power_key_name(&lower)
            {
                power_key = Some(KeyDeviceInfo {
                    device: dev_path.clone(),
                    name: b.name.clone(),
                });
            }
        }
    }

    // Prefer multitouch and never mistake an accelerometer for a touchscreen.
    if touch.is_none() && override_touch.is_none() {
        if let Some((b, ev)) = fallback_touch(&blocks) {
            let dev_path = format!("/dev/input/{}", ev);
            touch = Some(touch_capabilities(
                &dev_path, &b.name, &b.key_hex, &b.abs_hex,
            ));
        }
    }

    // Explicit override if not in /proc/bus/input/devices.
    if touch.is_none() {
        if let Some(ov) = override_touch {
            touch = Some(touch_capabilities(ov, "override", "", ""));
        }
    }
    if power_key.is_none() {
        if let Some(ov) = override_key {
            power_key = Some(KeyDeviceInfo {
                device: ov.to_string(),
                name: "override".to_string(),
            });
        }
    }

    let mut devices = InputDevices {
        supported_keys: Vec::new(),
        touch,
        power_key,
        page_keys,
        all_names,
    };
    devices.supported_keys = [
        "power", "home", "back", "up", "down", "left", "right", "pageup", "pagedown", "enter",
    ]
    .into_iter()
    .filter(|name| {
        key_name_to_code(name).is_some_and(|code| {
            devices
                .key_device(code)
                .is_some_and(|device| blocks_have_key(&blocks, &device.device, code))
        })
    })
    .map(String::from)
    .collect();
    devices
}

#[derive(Debug, Default)]
struct ProcBlock {
    external: bool,
    name: String,
    event: Option<String>,
    key_hex: String,
    abs_hex: String,
}

fn is_known_touch_name(lower: &str) -> bool {
    lower.contains("pt_mt")
        || lower.contains("touch")
        || lower.contains("goodix")
        || lower.contains("cyttsp")
        || lower.contains("zforce")
        || lower.contains("synaptics")
        || lower.contains("fts")
        || lower.contains("focaltech")
        || lower.contains("ilitek")
        || lower.contains("ili211")
        || lower.contains("elants")
        || lower.contains("elan")
}

fn is_excluded_touch_name(lower: &str) -> bool {
    lower.contains("gesture_tap")
        || lower.contains("wacom")
        || lower.contains("stylus")
        || lower.contains("digitizer")
        || lower.contains("kindle-input-folio")
        || lower.contains("kindle-input-pt")
}

fn is_known_power_key_name(lower: &str) -> bool {
    lower.contains("pwrkey")
        || lower.contains("power")
        || lower.contains("bd71828")
        || lower.contains("gpio-keys")
        || lower.contains("pmic")
        || lower.contains("mtk-kpd")
        || lower.contains("mtk_kpd")
        || lower.contains("max77696")
        || lower.contains("max77796")
}

fn has_multitouch_axes(block: &ProcBlock) -> bool {
    has_abs_bit(&block.abs_hex, ABS_MT_POSITION_X) && has_abs_bit(&block.abs_hex, ABS_MT_POSITION_Y)
}

fn fallback_touch(blocks: &[ProcBlock]) -> Option<(&ProcBlock, &str)> {
    let mut candidates = blocks.iter().filter_map(|b| {
        let ev = b.event.as_deref()?;
        let lower = b.name.to_lowercase();
        (!b.external && !is_excluded_touch_name(&lower)).then_some((b, ev))
    });
    candidates
        .clone()
        .find(|(b, _)| has_multitouch_axes(b))
        .or_else(|| {
            candidates.find(|(b, _)| {
                has_abs_bit(&b.abs_hex, ABS_X)
                    && has_abs_bit(&b.abs_hex, ABS_Y)
                    && has_bit(&b.key_hex, BTN_TOUCH)
            })
        })
}

pub fn supports_key(device: &str, code: u16) -> bool {
    fs::read_to_string("/proc/bus/input/devices")
        .is_ok_and(|content| device_has_key(&content, device, code))
}

fn device_has_key(content: &str, device: &str, code: u16) -> bool {
    blocks_have_key(&parse_proc_input_devices(content), device, code)
}

fn blocks_have_key(blocks: &[ProcBlock], device: &str, code: u16) -> bool {
    let Some(event) = device.strip_prefix("/dev/input/") else {
        return false;
    };
    blocks
        .iter()
        .any(|b| b.event.as_deref() == Some(event) && has_bit(&b.key_hex, code))
}

fn parse_proc_input_devices(content: &str) -> Vec<ProcBlock> {
    let mut blocks = Vec::new();
    let mut cur = ProcBlock::default();
    let mut in_block = false;

    for line in content.lines() {
        if line.trim().is_empty() {
            if in_block {
                blocks.push(cur);
                cur = ProcBlock::default();
                in_block = false;
            }
            continue;
        }
        in_block = true;
        if let Some(rest) = line.strip_prefix("I: Bus=") {
            cur.external = matches!(rest.split_whitespace().next(), Some("0003" | "0005"));
        } else if let Some(rest) = line.strip_prefix("N: Name=") {
            cur.name = rest.trim().trim_matches('"').to_string();
        } else if let Some(rest) = line.strip_prefix("H: Handlers=") {
            for tok in rest.split_whitespace() {
                if tok.starts_with("event") {
                    cur.event = Some(tok.to_string());
                    break;
                }
            }
        } else if let Some(rest) = line.strip_prefix("B: KEY=") {
            cur.key_hex = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("B: ABS=") {
            cur.abs_hex = rest.trim().to_string();
        }
    }
    if in_block {
        blocks.push(cur);
    }
    blocks
}

fn has_bit(hex_words: &str, bit: u16) -> bool {
    let word_bits: usize = if cfg!(target_pointer_width = "64") {
        64
    } else {
        32
    };
    has_bit_width(hex_words, bit, word_bits)
}

fn has_bit_width(hex_words: &str, bit: u16, word_bits: usize) -> bool {
    let words: Vec<&str> = hex_words.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }
    let word_idx = (bit as usize) / word_bits;
    let bit_idx = (bit as usize) % word_bits;
    if word_idx >= words.len() {
        return false;
    }
    // /proc/bus/input/devices prints the most-significant word first.
    let s = words[words.len() - 1 - word_idx];
    let val = u64::from_str_radix(s, 16).unwrap_or(0);
    (val & (1u64 << bit_idx)) != 0
}

fn has_abs_bit(abs_hex: &str, axis: u16) -> bool {
    has_bit(abs_hex, axis)
}

fn query_abs(fd: i32, axis: u16) -> Option<InputAbsInfo> {
    #[cfg(unix)]
    {
        let mut info = InputAbsInfo::default();
        let rc = unsafe { ioctl(fd, eviocgabs(axis), &mut info as *mut _) };
        if rc == 0 {
            Some(info)
        } else {
            None
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (fd, axis);
        None
    }
}

fn touch_capabilities(dev_path: &str, name: &str, key_hex: &str, abs_hex: &str) -> TouchDeviceInfo {
    let has_mt_pos =
        has_abs_bit(abs_hex, ABS_MT_POSITION_X) && has_abs_bit(abs_hex, ABS_MT_POSITION_Y);
    let has_mt_slot = has_abs_bit(abs_hex, ABS_MT_SLOT);
    let has_btn_touch = has_bit(key_hex, BTN_TOUCH);
    let has_touch_major = has_abs_bit(abs_hex, ABS_MT_TOUCH_MAJOR);
    let has_tool_type = has_abs_bit(abs_hex, ABS_MT_TOOL_TYPE);

    let protocol = if has_mt_slot && has_mt_pos {
        TouchProtocol::MtB
    } else if has_mt_pos {
        TouchProtocol::MtA
    } else {
        TouchProtocol::SingleTouch
    };

    TouchDeviceInfo {
        device: dev_path.to_string(),
        name: name.to_string(),
        min_x: 0,
        max_x: 0,
        min_y: 0,
        max_y: 0,
        estimated_x: true,
        estimated_y: true,
        has_tracking_id: has_abs_bit(abs_hex, ABS_MT_TRACKING_ID),
        tracking_id_range: None,
        max_slots: 0,
        protocol,
        has_btn_touch,
        has_tool_finger: has_bit(key_hex, BTN_TOOL_FINGER),
        has_touch_major,
        has_tool_type,
    }
}

/// Transform display coordinates `(x, y)` in `0..screen_w, 0..screen_h` into
/// touchscreen hardware coordinates taking rotation into account.
pub fn map_screen_to_touch(
    x: f64,
    y: f64,
    screen_w: u32,
    screen_h: u32,
    touch: &TouchDeviceInfo,
    rotate: u32,
) -> (i32, i32) {
    let sw = screen_w.max(1) as f64;
    let sh = screen_h.max(1) as f64;
    let nx = (x / (sw - 1.0).max(1.0)).clamp(0.0, 1.0);
    let ny = (y / (sh - 1.0).max(1.0)).clamp(0.0, 1.0);

    let (tnx, tny) = match rotate % 360 {
        90 => (ny, 1.0 - nx),
        180 => (1.0 - nx, 1.0 - ny),
        270 => (1.0 - ny, nx),
        _ => (nx, ny),
    };

    let tx = touch.min_x as f64 + tnx * (touch.max_x as f64 - touch.min_x as f64);
    let ty = touch.min_y as f64 + tny * (touch.max_y as f64 - touch.min_y as f64);
    (
        tx.round().clamp(touch.min_x as f64, touch.max_x as f64) as i32,
        ty.round().clamp(touch.min_y as f64, touch.max_y as f64) as i32,
    )
}

fn build_down_events(
    touch: &TouchDeviceInfo,
    slot: i32,
    tracking_id: i32,
    x: i32,
    y: i32,
) -> Vec<RawInputEvent> {
    let mut evs = Vec::with_capacity(8);
    if touch.has_btn_touch || touch.protocol == TouchProtocol::SingleTouch {
        evs.push(RawInputEvent::new(EV_KEY, BTN_TOUCH, 1));
    }
    if touch.has_tool_finger {
        evs.push(RawInputEvent::new(EV_KEY, BTN_TOOL_FINGER, 1));
    }
    match touch.protocol {
        TouchProtocol::MtB => {
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_SLOT, slot));
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_TRACKING_ID, tracking_id));
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_X, x));
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_Y, y));
            if touch.has_touch_major {
                evs.push(RawInputEvent::new(EV_ABS, ABS_MT_TOUCH_MAJOR, 15));
            }
            if touch.has_tool_type {
                evs.push(RawInputEvent::new(EV_ABS, ABS_MT_TOOL_TYPE, 0));
            }
            evs.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
        }
        TouchProtocol::MtA => {
            if touch.has_tracking_id {
                evs.push(RawInputEvent::new(EV_ABS, ABS_MT_TRACKING_ID, tracking_id));
            }
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_X, x));
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_Y, y));
            evs.push(RawInputEvent::new(EV_SYN, SYN_MT_REPORT, 0));
            evs.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
        }
        TouchProtocol::SingleTouch => {
            evs.push(RawInputEvent::new(EV_ABS, ABS_X, x));
            evs.push(RawInputEvent::new(EV_ABS, ABS_Y, y));
            evs.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
        }
    }
    evs
}

fn build_move_events(
    touch: &TouchDeviceInfo,
    slot: i32,
    tracking_id: i32,
    x: i32,
    y: i32,
) -> Vec<RawInputEvent> {
    let mut evs = Vec::with_capacity(4);
    match touch.protocol {
        TouchProtocol::MtB => {
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_SLOT, slot));
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_X, x));
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_Y, y));
            evs.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
        }
        TouchProtocol::MtA => {
            if touch.has_tracking_id {
                evs.push(RawInputEvent::new(EV_ABS, ABS_MT_TRACKING_ID, tracking_id));
            }
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_X, x));
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_Y, y));
            evs.push(RawInputEvent::new(EV_SYN, SYN_MT_REPORT, 0));
            evs.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
        }
        TouchProtocol::SingleTouch => {
            evs.push(RawInputEvent::new(EV_ABS, ABS_X, x));
            evs.push(RawInputEvent::new(EV_ABS, ABS_Y, y));
            evs.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
        }
    }
    evs
}

fn build_up_events(touch: &TouchDeviceInfo, slot: i32) -> Vec<RawInputEvent> {
    let mut evs = Vec::with_capacity(4);
    if touch.has_btn_touch || touch.protocol == TouchProtocol::SingleTouch {
        evs.push(RawInputEvent::new(EV_KEY, BTN_TOUCH, 0));
    }
    if touch.has_tool_finger {
        evs.push(RawInputEvent::new(EV_KEY, BTN_TOOL_FINGER, 0));
    }
    match touch.protocol {
        TouchProtocol::MtB => {
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_SLOT, slot));
            evs.push(RawInputEvent::new(EV_ABS, ABS_MT_TRACKING_ID, -1));
            evs.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
        }
        TouchProtocol::MtA | TouchProtocol::SingleTouch => {
            if touch.protocol == TouchProtocol::MtA {
                evs.push(RawInputEvent::new(EV_SYN, SYN_MT_REPORT, 0));
            }
            evs.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
        }
    }
    evs
}

fn write_events(file: &mut impl Write, events: &[RawInputEvent]) -> io::Result<()> {
    for ev in events {
        file.write_all(ev.as_bytes())?;
    }
    file.flush()?;
    Ok(())
}

/// The input core drops an absolute value equal to the last one it saw for the
/// slot, so a contact at the previous position reaches a reader that started
/// since then with no coordinates. Send a neighbouring value first, in the same
/// frame: every reader then gets the real one.
fn prime_position(events: &mut Vec<RawInputEvent>, touch: &TouchDeviceInfo) {
    let mut i = 0;
    while i < events.len() {
        let ev = events[i];
        let bounds = match (ev.type_, ev.code) {
            (EV_ABS, ABS_X | ABS_MT_POSITION_X) => Some((touch.min_x, touch.max_x)),
            (EV_ABS, ABS_Y | ABS_MT_POSITION_Y) => Some((touch.min_y, touch.max_y)),
            _ => None,
        };
        if let Some((min, max)) = bounds {
            let near = if ev.value > min {
                ev.value - 1
            } else {
                ev.value.saturating_add(1).min(max)
            };
            if near != ev.value {
                events.insert(i, RawInputEvent::new(EV_ABS, ev.code, near));
                i += 1;
            }
        }
        i += 1;
    }
}

pub fn inject_tap(touch: &TouchDeviceInfo, x: i32, y: i32, duration_ms: u64) -> io::Result<()> {
    let id = tracking_id(touch, 0);
    let mut down = build_down_events(touch, 0, id, x, y);
    prime_position(&mut down, touch);
    let up = build_up_events(touch, 0);
    let mut file = OpenOptions::new().write(true).open(&touch.device)?;
    let pressed = write_events(&mut file, &down);
    if pressed.is_ok() {
        thread::sleep(Duration::from_millis(duration_ms.clamp(10, 10_000)));
    }
    pressed.and(write_events(&mut file, &up))
}

// Keep the requested duration in the API. The device needs a minimum delay
// per move and a final pause before lifting the fingers.
pub struct MotionTiming {
    steps: u32,
    step_ms: u64,
}

impl MotionTiming {
    const RELEASE_MS: u64 = 16;

    fn new(duration_ms: u64, steps: u32, min_step_ms: u64) -> Self {
        let steps = steps.clamp(2, 120);
        let step_ms = (duration_ms.clamp(10, 10_000) / u64::from(steps)).max(min_step_ms);
        Self { steps, step_ms }
    }

    pub fn swipe(duration_ms: u64, steps: u32) -> Self {
        Self::new(duration_ms, steps, 4)
    }

    pub fn pinch(duration_ms: u64, steps: u32) -> Self {
        Self::new(duration_ms, steps, 5)
    }

    pub fn min_duration_ms(&self) -> u64 {
        self.step_ms * u64::from(self.steps) + Self::RELEASE_MS
    }
}

pub fn inject_swipe(
    touch: &TouchDeviceInfo,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    timing: MotionTiming,
) -> io::Result<()> {
    let steps = timing.steps;
    let step_delay = Duration::from_millis(timing.step_ms);
    let id = tracking_id(touch, 0);

    let mut file = OpenOptions::new().write(true).open(&touch.device)?;
    let moved = (|| {
        let mut down = build_down_events(touch, 0, id, x1, y1);
        prime_position(&mut down, touch);
        write_events(&mut file, &down)?;
        for i in 1..=steps {
            thread::sleep(step_delay);
            let t = i as f64 / steps as f64;
            let cx = (x1 as f64 + (x2 as f64 - x1 as f64) * t).round() as i32;
            let cy = (y1 as f64 + (y2 as f64 - y1 as f64) * t).round() as i32;
            write_events(&mut file, &build_move_events(touch, 0, id, cx, cy))?;
        }
        thread::sleep(Duration::from_millis(MotionTiming::RELEASE_MS));
        Ok(())
    })();
    // Best effort release even if a move failed after the first contact.
    moved.and(write_events(&mut file, &build_up_events(touch, 0)))
}

fn build_pinch_down_events(
    touch: &TouchDeviceInfo,
    id0: i32,
    x0: i32,
    y0: i32,
    id1: i32,
    x1: i32,
    y1: i32,
) -> Vec<RawInputEvent> {
    let mut init = Vec::with_capacity(16);
    if touch.has_btn_touch {
        init.push(RawInputEvent::new(EV_KEY, BTN_TOUCH, 1));
    }
    if touch.has_tool_finger {
        init.push(RawInputEvent::new(EV_KEY, BTN_TOOL_FINGER, 1));
    }
    for (slot, id, x, y) in [(0, id0, x0, y0), (1, id1, x1, y1)] {
        init.push(RawInputEvent::new(EV_ABS, ABS_MT_SLOT, slot));
        init.push(RawInputEvent::new(EV_ABS, ABS_MT_TRACKING_ID, id));
        init.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_X, x));
        init.push(RawInputEvent::new(EV_ABS, ABS_MT_POSITION_Y, y));
        if touch.has_touch_major {
            init.push(RawInputEvent::new(EV_ABS, ABS_MT_TOUCH_MAJOR, 15));
        }
        if touch.has_tool_type {
            init.push(RawInputEvent::new(EV_ABS, ABS_MT_TOOL_TYPE, 0));
        }
    }
    init.push(RawInputEvent::new(EV_SYN, SYN_REPORT, 0));
    prime_position(&mut init, touch);
    init
}

fn build_pinch_up_events(touch: &TouchDeviceInfo) -> Vec<RawInputEvent> {
    let mut up = Vec::with_capacity(7);
    if touch.has_btn_touch {
        up.push(RawInputEvent::new(EV_KEY, BTN_TOUCH, 0));
    }
    if touch.has_tool_finger {
        up.push(RawInputEvent::new(EV_KEY, BTN_TOOL_FINGER, 0));
    }
    up.extend([
        RawInputEvent::new(EV_ABS, ABS_MT_SLOT, 0),
        RawInputEvent::new(EV_ABS, ABS_MT_TRACKING_ID, -1),
        RawInputEvent::new(EV_ABS, ABS_MT_SLOT, 1),
        RawInputEvent::new(EV_ABS, ABS_MT_TRACKING_ID, -1),
        RawInputEvent::new(EV_SYN, SYN_REPORT, 0),
    ]);
    up
}

pub fn inject_pinch(
    touch: &TouchDeviceInfo,
    cx: i32,
    cy: i32,
    start_dist: i32,
    end_dist: i32,
    timing: MotionTiming,
) -> io::Result<()> {
    if !matches!(touch.protocol, TouchProtocol::MtB) || touch.max_slots < 1 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Pinch requires MT Protocol B with at least 2 slots",
        ));
    }
    let steps = timing.steps;
    if start_dist < 0 || end_dist < 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Negative pinch distance",
        ));
    }
    let step_delay = Duration::from_millis(timing.step_ms);
    let id0 = tracking_id(touch, 0);
    let id1 = tracking_id(touch, 1);

    let clamp_xy = |x: i32, y: i32| -> (i32, i32) {
        (
            x.clamp(touch.min_x, touch.max_x),
            y.clamp(touch.min_y, touch.max_y),
        )
    };

    let mut file = OpenOptions::new().write(true).open(&touch.device)?;
    let hs = start_dist / 2;
    let (x0, y0) = clamp_xy(cx.saturating_sub(hs), cy);
    let (x1, y1) = clamp_xy(cx.saturating_add(hs), cy);

    // Down both fingers in one SYN frame.
    let init = build_pinch_down_events(touch, id0, x0, y0, id1, x1, y1);
    let moved = (|| {
        write_events(&mut file, &init)?;

        for i in 1..=steps {
            thread::sleep(step_delay);
            let t = i as f64 / steps as f64;
            let hd =
                ((start_dist as f64 + (end_dist - start_dist) as f64 * t) / 2.0).round() as i32;
            let (ax, ay) = clamp_xy(cx.saturating_sub(hd), cy);
            let (bx, by) = clamp_xy(cx.saturating_add(hd), cy);
            let frame = [
                RawInputEvent::new(EV_ABS, ABS_MT_SLOT, 0),
                RawInputEvent::new(EV_ABS, ABS_MT_POSITION_X, ax),
                RawInputEvent::new(EV_ABS, ABS_MT_POSITION_Y, ay),
                RawInputEvent::new(EV_ABS, ABS_MT_SLOT, 1),
                RawInputEvent::new(EV_ABS, ABS_MT_POSITION_X, bx),
                RawInputEvent::new(EV_ABS, ABS_MT_POSITION_Y, by),
                RawInputEvent::new(EV_SYN, SYN_REPORT, 0),
            ];
            write_events(&mut file, &frame)?;
        }

        thread::sleep(Duration::from_millis(MotionTiming::RELEASE_MS));
        Ok(())
    })();
    let up = build_pinch_up_events(touch);
    moved.and(write_events(&mut file, &up))
}

pub fn key_name_to_code(name: &str) -> Option<u16> {
    match name.to_lowercase().as_str() {
        "power" | "sleep" => Some(KEY_POWER),
        "home" => Some(KEY_HOME),
        "back" => Some(KEY_BACK),
        "up" => Some(KEY_UP),
        "down" => Some(KEY_DOWN),
        "left" => Some(KEY_LEFT),
        "right" => Some(KEY_RIGHT),
        "pageup" | "pgup" => Some(KEY_PAGEUP),
        "pagedown" | "pgdn" => Some(KEY_PAGEDOWN),
        "enter" | "ok" => Some(KEY_ENTER),
        _ => None,
    }
}

pub const LIPC_SET: &str = "/usr/bin/lipc-set-prop";

/// bd71828 accepts KEY_POWER writes without waking the PW12. Ask powerd once.
/// Never replay a timed-out toggle through evdev: the request may have succeeded.
pub fn toggle_power() -> io::Result<()> {
    crate::sysinfo::run_tool_timeout(
        LIPC_SET,
        &["com.lab126.powerd", "powerButton", "1"],
        &[],
        5000,
    )
    .map_err(|e| {
        if e.kind() == io::ErrorKind::TimedOut {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "powerd did not confirm the request",
            )
        } else {
            io::Error::other(format!("powerd rejected power button: {e}"))
        }
    })
}

/// Injected input does not count as activity for powerd, so the Kindle would
/// sleep in the middle of a driven session. Restart its idle timer.
pub fn reset_idle_timer() {
    if !std::path::Path::new(LIPC_SET).is_file() {
        return;
    }
    let _ = crate::sysinfo::run_tool_timeout(
        LIPC_SET,
        &["com.lab126.powerd", "touchScreenSaverTimeout", "1"],
        &[],
        1500,
    );
}

pub fn inject_key(device: &str, code: u16, hold_ms: u64) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).open(device)?;
    write_events(
        &mut file,
        &[
            RawInputEvent::new(EV_KEY, code, 1),
            RawInputEvent::new(EV_SYN, SYN_REPORT, 0),
        ],
    )?;
    thread::sleep(Duration::from_millis(hold_ms.clamp(10, 5000)));
    write_events(
        &mut file,
        &[
            RawInputEvent::new(EV_KEY, code, 0),
            RawInputEvent::new(EV_SYN, SYN_REPORT, 0),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_minimum_includes_move_delays_and_release_pause() {
        assert_eq!(MotionTiming::swipe(100, 120).min_duration_ms(), 496);
        assert_eq!(MotionTiming::pinch(100, 120).min_duration_ms(), 616);
        assert_eq!(MotionTiming::swipe(250, 15).min_duration_ms(), 256);
        assert_eq!(MotionTiming::pinch(300, 15).min_duration_ms(), 316);
    }

    #[test]
    fn prime_position_sends_a_different_value_before_each_coordinate() {
        let mut events = vec![
            RawInputEvent::new(EV_ABS, ABS_MT_SLOT, 0),
            RawInputEvent::new(EV_ABS, ABS_MT_POSITION_X, 0),
            RawInputEvent::new(EV_ABS, ABS_MT_POSITION_Y, 1695),
            RawInputEvent::new(EV_SYN, SYN_REPORT, 0),
        ];
        prime_position(&mut events, &sample_pt_mt());
        let got: Vec<(u16, i32)> = events.iter().map(|e| (e.code, e.value)).collect();
        assert_eq!(
            got,
            vec![
                (ABS_MT_SLOT, 0),
                (ABS_MT_POSITION_X, 1),
                (ABS_MT_POSITION_X, 0),
                (ABS_MT_POSITION_Y, 1694),
                (ABS_MT_POSITION_Y, 1695),
                (SYN_REPORT, 0),
            ]
        );
    }

    #[test]
    fn test_raw_input_event_size() {
        #[cfg(target_pointer_width = "32")]
        assert_eq!(std::mem::size_of::<RawInputEvent>(), 16);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<RawInputEvent>(), 24);
    }

    #[test]
    fn test_parse_kindle12_proc_input_devices() {
        let sample = r#"I: Bus=0019 Vendor=0001 Product=0001 Version=0100
N: Name="bd71828-pwrkey"
H: Handlers=event0 ktch
B: EV=3
B: KEY=100000 0 0 0

I: Bus=0000 Vendor=0000 Product=0000 Version=0000
N: Name="pt_mt"
H: Handlers=event1 ktch
B: EV=f
B: KEY=0
B: ABS=2e18000 0
"#;
        let blocks = parse_proc_input_devices(sample);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].name, "bd71828-pwrkey");
        assert_eq!(blocks[0].event.as_deref(), Some("event0"));
        assert_eq!(blocks[1].name, "pt_mt");
        assert_eq!(blocks[1].event.as_deref(), Some("event1"));
        assert!(has_bit_width(&blocks[1].abs_hex, ABS_MT_SLOT, 32));
        assert!(has_bit_width(&blocks[1].abs_hex, ABS_MT_POSITION_X, 32));
        assert!(has_bit_width(&blocks[1].abs_hex, ABS_MT_POSITION_Y, 32));
        assert!(has_bit_width(&blocks[1].abs_hex, ABS_MT_TRACKING_ID, 32));
        assert!(!has_bit_width(&blocks[1].key_hex, BTN_TOUCH, 32));
    }

    fn sample_pt_mt() -> TouchDeviceInfo {
        TouchDeviceInfo {
            device: "/dev/input/event1".into(),
            name: "pt_mt".into(),
            min_x: 0,
            max_x: 1271,
            min_y: 0,
            max_y: 1695,
            estimated_x: false,
            estimated_y: false,
            has_tracking_id: true,
            tracking_id_range: None,
            max_slots: 1,
            protocol: TouchProtocol::MtB,
            has_btn_touch: false,
            has_tool_finger: false,
            has_touch_major: true,
            has_tool_type: true,
        }
    }

    #[test]
    fn test_map_screen_to_touch_rotation_and_clamp() {
        let touch = sample_pt_mt();
        assert_eq!(map_screen_to_touch(0.0, 0.0, 1272, 1696, &touch, 0), (0, 0));
        assert_eq!(
            map_screen_to_touch(1271.0, 1695.0, 1272, 1696, &touch, 0),
            (1271, 1695)
        );
        assert_eq!(
            map_screen_to_touch(-50.0, 9999.0, 1272, 1696, &touch, 0),
            (0, 1695)
        );
        assert_eq!(
            map_screen_to_touch(0.0, 0.0, 1272, 1696, &touch, 180),
            (1271, 1695)
        );
    }

    #[test]
    fn test_build_mt_b_events() {
        let touch = sample_pt_mt();
        let down = build_down_events(&touch, 0, 77, 100, 200);
        assert_eq!(down.last().unwrap().type_, EV_SYN);
        assert_eq!(down[0].code, ABS_MT_SLOT);
        assert_eq!(down[1].code, ABS_MT_TRACKING_ID);
        assert_eq!(down[1].value, 77);
        let up = build_up_events(&touch, 0);
        assert_eq!(up[1].code, ABS_MT_TRACKING_ID);
        assert_eq!(up[1].value, -1);
        assert_eq!(up.last().unwrap().type_, EV_SYN);
    }

    #[test]
    fn prime_position_stays_within_nonzero_axis_bounds() {
        let mut touch = sample_pt_mt();
        touch.min_x = 10;
        touch.max_x = 100;
        touch.min_y = 20;
        touch.max_y = 200;
        let mut evs = build_down_events(&touch, 0, 0, 10, 200);
        prime_position(&mut evs, &touch);
        let xs: Vec<i32> = evs
            .iter()
            .filter(|e| e.code == ABS_MT_POSITION_X)
            .map(|e| e.value)
            .collect();
        let ys: Vec<i32> = evs
            .iter()
            .filter(|e| e.code == ABS_MT_POSITION_Y)
            .map(|e| e.value)
            .collect();
        assert_eq!(xs, [11, 10]);
        assert_eq!(ys, [199, 200]);
    }

    #[test]
    fn pinch_events_include_tool_finger_and_tool_type() {
        let mut touch = sample_pt_mt();
        touch.has_btn_touch = true;
        touch.has_tool_finger = true;
        touch.has_tool_type = true;
        let down = build_pinch_down_events(&touch, 0, 200, 500, 1, 400, 500);
        assert!(down
            .iter()
            .any(|e| e.type_ == EV_KEY && e.code == BTN_TOOL_FINGER && e.value == 1));
        assert_eq!(
            down.iter()
                .filter(|e| e.type_ == EV_ABS && e.code == ABS_MT_TOOL_TYPE && e.value == 0)
                .count(),
            2
        );
        let up = build_pinch_up_events(&touch);
        assert!(up
            .iter()
            .any(|e| e.type_ == EV_KEY && e.code == BTN_TOOL_FINGER && e.value == 0));
    }

    #[test]
    fn pw12_uses_slot_ids_until_release() {
        let mut touch = touch_capabilities("", "pt_mt", "", "");
        touch.protocol = TouchProtocol::MtB;
        for slot in [0, 1, 0] {
            let down = build_down_events(&touch, slot, tracking_id(&touch, slot), 10, 22);
            assert_eq!(down[1].code, ABS_MT_TRACKING_ID);
            assert_eq!(down[1].value, slot);
            assert_eq!(build_up_events(&touch, slot)[1].value, -1);
        }
        touch.name = "other".into();
        assert_ne!(tracking_id(&touch, 0), tracking_id(&touch, 0));
    }

    #[test]
    fn tracking_ids_do_not_repeat_on_wrap() {
        let ids = AtomicI32::new(64999);
        assert_eq!(take_tracking_id(&ids), 64999);
        assert_eq!(take_tracking_id(&ids), 100);
        assert_eq!(take_tracking_id(&ids), 101);
    }

    #[test]
    fn key_requires_matching_device_and_code() {
        let sample = "H: Handlers=event0
B: KEY=2

H: Handlers=event1
B: KEY=4";
        assert!(device_has_key(sample, "/dev/input/event0", 1));
        assert!(!device_has_key(sample, "/dev/input/event1", 1));
        assert!(!device_has_key(sample, "/tmp/event0", 1));
    }

    #[test]
    fn type_a_reports_even_last_release() {
        let mut touch = touch_capabilities("", "", "", "");
        touch.protocol = TouchProtocol::MtA;
        for events in [
            build_down_events(&touch, 0, 11, 42, 43),
            build_move_events(&touch, 0, 11, 40, 42),
            build_up_events(&touch, 0),
        ] {
            assert_eq!(events[events.len() - 2].code, SYN_MT_REPORT);
            assert_eq!(events.last().unwrap().code, SYN_REPORT);
        }
    }

    // Synthetic capability bitmaps, using the word size of the running kernel
    // ABI. Running this suite under qemu-arm exercises the 32-bit encoding.
    fn bitmap(codes: &[u16]) -> String {
        let mut words = [0usize; 12];
        for &code in codes {
            let bit = usize::from(code);
            words[bit / usize::BITS as usize] |= 1 << (bit % usize::BITS as usize);
        }
        words
            .iter()
            .rev()
            .skip_while(|&&v| v == 0)
            .map(|v| format!("{v:x}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn kindle_touch_selection_and_release() {
        for (name, event, w, h) in [
            ("cyttsp5_mt", 2, 600, 800),
            ("goodix-ts", 2, 1072, 1448),
            ("goodix-ts", 3, 1072, 1448),
            ("goodix-ts", 1, 1072, 1448),
            ("pt_mt", 1, 1236, 1648),
            ("pt_mt", 1, 1272, 1696),
        ] {
            let power = if event == 1 {
                "bd71828-pwrkey"
            } else {
                "20cc000.snvs:snvs-powerkey"
            };
            let sample = format!(
                "N: Name=\"{power}\"\nH: Handlers=event0\nB: KEY={}\n\n\
                 N: Name=\"accelerometer\"\nH: Handlers=event7\nB: ABS=7\n\n\
                 N: Name=\"{name}\"\nH: Handlers=event{event} ktch\nB: KEY={}\nB: ABS={}\n",
                bitmap(&[KEY_POWER]),
                bitmap(&[KEY_POWER, BTN_TOUCH, BTN_TOOL_FINGER]),
                bitmap(&[
                    ABS_MT_SLOT,
                    ABS_MT_TRACKING_ID,
                    ABS_MT_POSITION_X,
                    ABS_MT_POSITION_Y
                ]),
            );
            let devices = discover_from_proc(&sample, None, None);
            assert_eq!(devices.supported_keys, ["power"]);
            assert_eq!(devices.power_key.unwrap().device, "/dev/input/event0");
            let mut touch = devices.touch.unwrap();
            assert_eq!(touch.device, format!("/dev/input/event{event}"));
            assert_eq!(touch.protocol, TouchProtocol::MtB);
            touch.apply_screen_bounds(w, h);
            assert_eq!((touch.max_x, touch.max_y), (w as i32 - 1, h as i32 - 1));
            touch.read_axes(|axis| match axis {
                ABS_MT_TRACKING_ID => Some(InputAbsInfo {
                    maximum: 9,
                    ..Default::default()
                }),
                ABS_MT_SLOT => Some(InputAbsInfo {
                    maximum: 1,
                    ..Default::default()
                }),
                _ => None,
            });
            assert_eq!(touch.max_slots, 1);
            assert_eq!((tracking_id(&touch, 0), tracking_id(&touch, 1)), (0, 1));
            let down = build_down_events(&touch, 0, 0, 15, 25);
            assert_eq!((down[1].code, down[1].value), (BTN_TOOL_FINGER, 1));
            let up = build_up_events(&touch, 0);
            assert_eq!((up[1].code, up[1].value), (BTN_TOOL_FINGER, 0));
            assert_eq!(
                (up[0].type_, up[0].code, up[0].value),
                (EV_KEY, BTN_TOUCH, 0)
            );
        }
    }

    #[test]
    fn pinch_requires_two_distinct_contact_ids() {
        let axes = bitmap(&[
            ABS_MT_SLOT,
            ABS_MT_TRACKING_ID,
            ABS_MT_POSITION_X,
            ABS_MT_POSITION_Y,
        ]);
        let mut touch = touch_capabilities("", "goodix-ts", "", &axes);
        touch.read_axes(|axis| match axis {
            ABS_MT_TRACKING_ID => Some(InputAbsInfo::default()),
            ABS_MT_SLOT => Some(InputAbsInfo {
                maximum: 1,
                ..Default::default()
            }),
            _ => None,
        });
        assert_eq!(touch.max_slots, 0);
        assert_eq!(
            inject_pinch(&touch, 20, 20, 5, 10, MotionTiming::pinch(20, 2))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Unsupported
        );
    }

    #[test]
    fn firmware_touch_drivers_and_stylus_exclusion() {
        let mt_axes = bitmap(&[
            ABS_MT_SLOT,
            ABS_MT_TRACKING_ID,
            ABS_MT_POSITION_X,
            ABS_MT_POSITION_Y,
        ]);
        let st_axes = bitmap(&[ABS_X, ABS_Y]);
        let touch_keys = bitmap(&[BTN_TOUCH, BTN_TOOL_FINGER]);

        // Scribe: WacomDigitizer must never be chosen over the finger touchscreen.
        for finger in ["pt_mt", "goodix-ts", "elants_hid_i2c", "elan_ts"] {
            let sample = format!(
                "N: Name=\"mtk-pmic-keys\"\nH: Handlers=event0\nB: KEY={}\n\n\
                 N: Name=\"WacomDigitizer\"\nH: Handlers=event1\nB: KEY={touch_keys}\nB: ABS={mt_axes}\n\n\
                 N: Name=\"stylus-custom\"\nH: Handlers=event2\nB: KEY={touch_keys}\nB: ABS={st_axes}\n\n\
                 N: Name=\"{finger}\"\nH: Handlers=event3\nB: KEY={touch_keys}\nB: ABS={mt_axes}\n",
                bitmap(&[KEY_POWER]),
            );
            let devices = discover_from_proc(&sample, None, None);
            assert_eq!(devices.power_key.unwrap().device, "/dev/input/event0");
            let touch = devices.touch.unwrap();
            assert_eq!(touch.device, "/dev/input/event3");
            assert_eq!(touch.name, finger);
        }

        // PW6 / Colorsoft / 2026: FocalTech and Ilitek touch drivers, folio excluded.
        for finger in ["fts_ts", "focaltech_tp", "ilitek", "ili211x"] {
            let sample = format!(
                "N: Name=\"kindle-input-folio\"\nH: Handlers=event0\nB: KEY={touch_keys}\nB: ABS={mt_axes}\n\n\
                 N: Name=\"{finger}\"\nH: Handlers=event1\nB: KEY={touch_keys}\nB: ABS={mt_axes}\n\n\
                 N: Name=\"bd71828-pwrkey\"\nH: Handlers=event2\nB: KEY={}\n",
                bitmap(&[KEY_POWER]),
            );
            let devices = discover_from_proc(&sample, None, None);
            assert_eq!(devices.touch.unwrap().device, "/dev/input/event1");
            assert_eq!(devices.power_key.unwrap().device, "/dev/input/event2");
        }
    }

    #[test]
    fn oasis_page_keys_use_their_own_device() {
        let pages = bitmap(&[KEY_PAGEUP, KEY_PAGEDOWN]);
        let sample = format!(
            "I: Bus=0005\nN: Name=\"remote\"\nH: Handlers=event0\nB: KEY={pages}\n\n\
             N: Name=\"gpio-keys\"\nH: Handlers=event1\nB: KEY={pages}\n\n\
             N: Name=\"powerkey\"\nH: Handlers=event2\nB: KEY={}",
            bitmap(&[KEY_POWER]),
        );
        let devices = discover_from_proc(&sample, None, None);
        assert_eq!(devices.supported_keys, ["power", "pageup", "pagedown"]);
        assert_eq!(
            devices.key_device(KEY_PAGEUP).unwrap().device,
            "/dev/input/event1"
        );
        assert_eq!(
            devices.key_device(KEY_PAGEDOWN).unwrap().device,
            "/dev/input/event1"
        );
        assert_eq!(
            devices.key_device(KEY_POWER).unwrap().device,
            "/dev/input/event2"
        );
        assert!(devices.touch.is_none());
        let forced = discover_from_proc(&sample, None, Some("/dev/input/event2"));
        assert_eq!(forced.supported_keys, ["power"]);
    }

    #[test]
    fn only_missing_axis_uses_current_screen_size() {
        let mut touch = touch_capabilities("", "", "", "");
        touch.read_axes(|axis| {
            (axis == ABS_Y).then_some(InputAbsInfo {
                minimum: 20,
                maximum: 4095,
                ..Default::default()
            })
        });
        for (w, h) in [(600, 800), (800, 600)] {
            touch.apply_screen_bounds(w, h);
            assert_eq!((touch.min_y, touch.max_y), (20, 4095));
            assert_eq!(
                map_screen_to_touch(0., (w - 1) as f64, h, w, &touch, 90),
                (w as i32 - 1, 4095)
            );
        }
    }

    #[test]
    fn type_a_only_sends_advertised_ids_and_preserves_them_during_swipe() {
        for has_id in [false, true] {
            let mut axes = vec![ABS_MT_POSITION_X, ABS_MT_POSITION_Y];
            if has_id {
                axes.push(ABS_MT_TRACKING_ID);
            }
            let touch = touch_capabilities("", "", "", &bitmap(&axes));
            assert_eq!(touch.protocol, TouchProtocol::MtA);
            for frame in [
                build_down_events(&touch, 0, 8, 15, 15),
                build_move_events(&touch, 0, 8, 14, 14),
            ] {
                let id = frame.iter().find(|e| e.code == ABS_MT_TRACKING_ID);
                assert_eq!(id.map(|e| e.value), has_id.then_some(8));
            }
        }
    }
}
