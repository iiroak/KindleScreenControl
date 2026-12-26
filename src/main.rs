// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! KindleScreenControl daemon (`kscd`).

mod activity;
mod browser;
mod delta;
mod fb;
mod input;
mod inspect;
mod live;
mod server;
mod sysinfo;

use std::env;
use std::sync::{Arc, Mutex};

use server::AppState;

fn print_usage() {
    println!(
        "kscd {} — Open-source Kindle screen control & debug daemon\n\
         \n\
         USAGE:\n\
           kscd [OPTIONS]\n\
         \n\
         OPTIONS:\n\
           --bind <ADDR>       Listen address (default: 0.0.0.0:6789)\n\
           --port <PORT>       Listen port on 0.0.0.0 (overrides --bind)\n\
           --fb <PATH>         Framebuffer device (default: /dev/fb0)\n\
           --touch <PATH>      Override touchscreen evdev device\n\
           --key <PATH>        Override power key evdev device\n\
           --rotate <DEG>      Rotate captures and taps clockwise (0, 90, 180, 270; default 0)\n\
           --token <SECRET>    Require Bearer or ?token= auth on /api/*\n\
           --info              Print detected device JSON and exit\n\
           --diag              Print sanitized diagnostic JSON (no IP) and exit\n\
           -h, --help          Show this help message\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let mut bind = "0.0.0.0:6789".to_string();
    let mut fb_device = "/dev/fb0".to_string();
    let mut touch_override: Option<String> = None;
    let mut key_override: Option<String> = None;
    let mut rotate_override: Option<u32> = None;
    let mut token: Option<String> = env::var("KSCD_TOKEN").ok().filter(|s| !s.is_empty());
    let mut info_only = false;
    let mut diag_only = false;

    let args: Vec<String> = env::args().collect();
    let mut i = 1;
    while i < args.len() {
        let option = args[i].as_str();
        if matches!(
            option,
            "--bind" | "--port" | "--fb" | "--touch" | "--key" | "--rotate" | "--token"
        ) && args
            .get(i + 1)
            .is_none_or(|value| value.is_empty() || value.starts_with("--"))
        {
            eprintln!("Missing value for {option}");
            std::process::exit(2);
        }
        match option {
            "-h" | "--help" => {
                print_usage();
                return;
            }
            "--bind" => {
                i += 1;
                bind = args[i].clone();
            }
            "--port" => {
                i += 1;
                let port: u16 = match args[i].parse() {
                    Ok(p) => p,
                    Err(_) => {
                        eprintln!("Invalid port: {}. Use 0..65535", args[i]);
                        std::process::exit(2);
                    }
                };
                bind = format!("0.0.0.0:{port}");
            }
            "--fb" => {
                i += 1;
                fb_device = args[i].clone();
            }
            "--touch" => {
                i += 1;
                touch_override = Some(args[i].clone());
            }
            "--key" => {
                i += 1;
                key_override = Some(args[i].clone());
            }
            "--rotate" => {
                i += 1;
                rotate_override = match args[i].parse() {
                    Ok(deg @ (0 | 90 | 180 | 270)) => Some(deg),
                    _ => {
                        eprintln!("Invalid rotation. Use 0, 90, 180 or 270");
                        std::process::exit(2);
                    }
                };
            }
            "--token" => {
                i += 1;
                token = Some(args[i].clone());
            }
            "--info" => {
                info_only = true;
            }
            "--diag" => {
                info_only = true;
                diag_only = true;
            }
            other => {
                eprintln!("Unknown option: {}", other);
                print_usage();
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let input_devices =
        input::discover_input_devices(touch_override.as_deref(), key_override.as_deref());

    if info_only {
        let mut fb_info = fb::query_fb_info(&fb_device).ok();
        if let (Some(info), Some(rot)) = (&mut fb_info, rotate_override) {
            info.rotate = rot;
        }
        let mut info = sysinfo::collect_device_info(fb_info, input_devices);
        if diag_only {
            info.ip = None;
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&info).unwrap_or_else(|_| "{}".to_string())
        );
        return;
    }

    let state = AppState {
        fb_device,
        input: Arc::new(input_devices),
        input_lock: Arc::new(Mutex::new(())),
        live: Default::default(),
        activity: Arc::new(activity::ActivityLog::new()),
        token,
        rotate_override,
    };

    if let Err(e) = server::run_server(&bind, state) {
        eprintln!("kscd fatal error: {}", e);
        std::process::exit(1);
    }
}
