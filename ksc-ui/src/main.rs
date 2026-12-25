// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).

mod config;
mod service;
mod update;
mod update_ui;

use std::sync::{Arc, Mutex};

use config::{BindMode, KscConfig, Language, RotateMode, generate_token, load_config, save_config};
use service::{
    ServicePaths, clear_log, collect_status, is_running, restart_service, start_service,
    stop_service,
};

slint::include_modules!();

#[cfg(all(target_os = "linux", target_arch = "arm"))]
static LIBERATION_SANS: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Regular.ttf");

#[cfg(all(target_os = "linux", target_arch = "arm"))]
static LIBERATION_SERIF: &[u8] = include_bytes!("../assets/fonts/LiberationSerif-Regular.ttf");

const DIALOG_MAX_LINES: usize = 6;
const DIALOG_MAX_CHARS: usize = 320;

struct AppContext {
    paths: ServicePaths,
    config: KscConfig,
    draft_rotate: RotateMode,
    config_invalid: bool,
}

fn truncate_dialog_message(message: &str) -> String {
    let lines: Vec<&str> = message.lines().take(DIALOG_MAX_LINES).collect();
    let joined = lines.join("\n");
    let truncated_lines = message.lines().count() > DIALOG_MAX_LINES;
    if joined.chars().count() > DIALOG_MAX_CHARS {
        let mut out: String = joined.chars().take(DIALOG_MAX_CHARS - 1).collect();
        out.push('…');
        out
    } else if truncated_lines {
        format!("{joined}…")
    } else {
        joined
    }
}

fn show_dialog(app: &AppWindow, title: &str, message: &str) {
    app.set_dialog_title(title.into());
    app.set_dialog_message(truncate_dialog_message(message).into());
    app.set_show_dialog(true);
}

fn sync_ui(app: &AppWindow, ctx: &AppContext) {
    let lang = ctx.config.language;
    let status = collect_status(&ctx.paths, &ctx.config);
    let subtitle = if status.running {
        format!("{} · {}", lang.tr("Activo", "Active"), status.url)
    } else if let Some(ip) = status.wifi_ip.as_deref() {
        format!("{} · {ip}", lang.tr("Detenido", "Stopped"))
    } else {
        lang.tr("Detenido · Sin Wi-Fi", "Stopped · No Wi-Fi")
            .to_string()
    };

    app.set_is_en(lang.is_en());
    app.set_running(status.running);
    app.set_pid_text(
        status
            .pid
            .map(|p| p.to_string())
            .unwrap_or_else(|| "—".to_string())
            .into(),
    );
    app.set_status_subtitle(subtitle.into());
    app.set_wifi_ip(
        status
            .wifi_ip
            .unwrap_or_else(|| lang.tr("N/D", "N/A").to_string())
            .into(),
    );
    app.set_service_url(status.url.into());
    app.set_bind_label(ctx.config.bind_mode.label(lang).into());
    app.set_rotate_label(ctx.config.rotate.label(lang).into());
    app.set_auth_enabled(ctx.config.auth_enabled);
    app.set_token_value(ctx.config.token.clone().into());
    app.set_firmware(status.firmware.into());
    app.set_kernel(status.kernel.into());
    app.set_battery(status.battery.into());
    app.set_memory(status.memory.into());
    app.set_log_tail(status.log_tail.into());
}

fn sync_draft_from_config(app: &AppWindow, ctx: &mut AppContext) {
    let lang = ctx.config.language;
    ctx.draft_rotate = ctx.config.rotate;
    app.set_draft_port(i32::from(ctx.config.port));
    app.set_draft_lan(ctx.config.bind_mode == BindMode::Lan);
    app.set_draft_en(lang.is_en());
    app.set_draft_rotate_key(ctx.draft_rotate.as_toml().into());
}

/// Apply an updated config, save it, and restart kscd if it is currently running.
fn save_checked(ctx: &AppContext, config: &KscConfig) -> Result<(), String> {
    if ctx.config_invalid || load_config(&ctx.paths.config_path()).is_err() {
        return Err(ctx
            .config
            .language
            .tr(
                "Corrige config.toml y vuelve a abrir la aplicación. Se conservan tus ajustes.",
                "Fix config.toml and reopen the app. Your settings have been kept.",
            )
            .to_string());
    }
    save_config(&ctx.paths.config_path(), config)
}

fn apply_config_and_maybe_restart(
    ctx: &mut AppContext,
    updated: KscConfig,
) -> Result<Option<u32>, String> {
    save_checked(ctx, &updated)?;
    ctx.config = updated;
    if is_running(&ctx.paths).is_some() {
        restart_service(&ctx.paths, &ctx.config).map(Some)
    } else {
        Ok(None)
    }
}

/// Mark UI busy, run blocking service work on a worker thread, then restore UI
/// state and optionally show a dialog on the Slint event loop.
fn run_busy_action<F>(
    weak: &slint::Weak<AppWindow>,
    ctx: &Arc<Mutex<AppContext>>,
    sync_draft: bool,
    work: F,
) where
    F: FnOnce(&mut AppContext) -> Option<(String, String)> + Send + 'static,
{
    let Some(ui) = weak.upgrade() else { return };
    ui.set_busy(true);
    let weak_inner = weak.clone();
    let ctx_inner = ctx.clone();
    std::thread::spawn(move || {
        let dialog = {
            let mut c = ctx_inner.lock().unwrap();
            work(&mut c)
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak_inner.upgrade() else {
                return;
            };
            ui.set_busy(false);
            {
                let mut c = ctx_inner.lock().unwrap();
                sync_ui(&ui, &c);
                if sync_draft {
                    sync_draft_from_config(&ui, &mut c);
                }
            }
            if let Some((title, message)) = dialog {
                show_dialog(&ui, &title, &message);
            }
        });
    });
}

fn main() {
    #[cfg(all(target_os = "linux", target_arch = "arm"))]
    let backend = slint_backend_kindle::install(LIBERATION_SANS)
        .expect("Failed to initialize Kindle Slint backend");

    let app = AppWindow::new().expect("Failed to create AppWindow");

    #[cfg(all(target_os = "linux", target_arch = "arm"))]
    backend
        .register_font_from_memory(LIBERATION_SERIF)
        .expect("Failed to register Liberation Serif font");

    app.set_app_version(env!("CARGO_PKG_VERSION").into());

    let paths = ServicePaths::default();
    let loaded = load_config(&paths.config_path());
    let config_invalid = loaded.is_err();
    let initial_config = match loaded {
        Ok(cfg) => cfg,
        Err(err) => {
            let default_cfg = KscConfig {
                bind_mode: BindMode::Local,
                ..KscConfig::default()
            };
            let lang = default_cfg.language;
            show_dialog(
                &app,
                lang.tr("Aviso de configuración", "Configuration notice"),
                &if lang.is_en() {
                    format!(
                        "Fix config.toml and reopen the app. Startup and saving disabled. {err}"
                    )
                } else {
                    format!(
                        "Corrige config.toml y vuelve a abrir la app. Inicio y guardado deshabilitados. {err}"
                    )
                },
            );
            default_cfg
        }
    };

    let draft_rotate = initial_config.rotate;
    let ctx = Arc::new(Mutex::new(AppContext {
        paths,
        config: initial_config,
        draft_rotate,
        config_invalid,
    }));

    {
        let mut c = ctx.lock().unwrap();
        sync_ui(&app, &c);
        sync_draft_from_config(&app, &mut c);
    }

    // Quit cleanly so backend Drop runs.
    app.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    // Refresh & open hooks
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_refresh_status(move || {
            if let Some(ui) = weak.upgrade() {
                sync_ui(&ui, &ctx.lock().unwrap());
            }
        });
    }
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_open_options(move || {
            if let Some(ui) = weak.upgrade() {
                let mut c = ctx.lock().unwrap();
                sync_draft_from_config(&ui, &mut c);
            }
        });
    }

    // Toggle service (Enable / Disable)
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_toggle_service(move || {
            run_busy_action(&weak, &ctx, false, |c| {
                let res = if is_running(&c.paths).is_some() {
                    stop_service(&c.paths).map(|()| None)
                } else {
                    save_checked(c, &c.config)
                        .and_then(|()| start_service(&c.paths, &c.config).map(Some))
                };
                res.err().map(|err| ("Error".to_string(), err))
            });
        });
    }

    // Restart service
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_restart_service(move || {
            run_busy_action(&weak, &ctx, false, |c| {
                let lang = c.config.language;
                let res =
                    save_checked(c, &c.config).and_then(|()| restart_service(&c.paths, &c.config));
                Some(match res {
                    Ok(pid) => (
                        lang.tr("Servicio reiniciado", "Service restarted")
                            .to_string(),
                        if lang.is_en() {
                            format!("kscd is running with PID {pid}.")
                        } else {
                            format!("kscd activo con PID {pid}.")
                        },
                    ),
                    Err(err) => ("Error".to_string(), err),
                })
            });
        });
    }

    // Cycle rotation draft
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_cycle_rotate(move || {
            if let Some(ui) = weak.upgrade() {
                let mut c = ctx.lock().unwrap();
                c.draft_rotate = c.draft_rotate.next();
                ui.set_draft_rotate_key(c.draft_rotate.as_toml().into());
            }
        });
    }

    // Save options & apply
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_save_options(move || {
            let Some(ui) = weak.upgrade() else { return };
            let raw_port = ui.get_draft_port();
            let new_lang = if ui.get_draft_en() {
                Language::En
            } else {
                Language::Es
            };
            if !(1..=65535).contains(&raw_port) {
                show_dialog(
                    &ui,
                    new_lang.tr("Puerto inválido", "Invalid port"),
                    new_lang.tr(
                        "El puerto debe estar entre 1 y 65535.",
                        "Port must be between 1 and 65535.",
                    ),
                );
                return;
            }
            let bind_mode = if ui.get_draft_lan() {
                BindMode::Lan
            } else {
                BindMode::Local
            };

            run_busy_action(&weak, &ctx, true, move |c| {
                let mut updated = c.config.clone();
                updated.port = raw_port as u16;
                updated.bind_mode = bind_mode;
                updated.rotate = c.draft_rotate;
                updated.language = new_lang;
                Some(match apply_config_and_maybe_restart(c, updated) {
                    Ok(Some(pid)) => (
                        new_lang
                            .tr("Opciones guardadas", "Options saved")
                            .to_string(),
                        if new_lang.is_en() {
                            format!("Settings saved and kscd restarted (PID {pid}).")
                        } else {
                            format!("Configuración guardada y kscd reiniciado (PID {pid}).")
                        },
                    ),
                    Ok(None) => (
                        new_lang
                            .tr("Opciones guardadas", "Options saved")
                            .to_string(),
                        new_lang
                            .tr(
                                "Configuración guardada. Se aplicará al habilitar el servicio.",
                                "Settings saved. They will apply when you enable the service.",
                            )
                            .to_string(),
                    ),
                    Err(err) => ("Error".to_string(), err),
                })
            });
        });
    }

    // Toggle auth
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_toggle_auth(move || {
            run_busy_action(&weak, &ctx, false, |c| {
                let lang = c.config.language;
                let mut updated = c.config.clone();
                updated.auth_enabled = !updated.auth_enabled;
                if updated.auth_enabled && updated.token.trim().is_empty() {
                    match generate_token() {
                        Ok(tok) => updated.token = tok,
                        Err(e) => return Some(("Error".to_string(), e)),
                    }
                }
                let enabled = updated.auth_enabled;
                Some(match apply_config_and_maybe_restart(c, updated) {
                    Ok(Some(pid)) => (
                        lang.tr("Seguridad actualizada", "Security updated")
                            .to_string(),
                        match (enabled, lang.is_en()) {
                            (true, true) => {
                                format!("Access code enabled and service restarted (PID {pid}).")
                            }
                            (true, false) => {
                                format!("Código habilitado y servicio reiniciado (PID {pid}).")
                            }
                            (false, true) => {
                                format!("Access code disabled and service restarted (PID {pid}).")
                            }
                            (false, false) => {
                                format!("Código deshabilitado y servicio reiniciado (PID {pid}).")
                            }
                        },
                    ),
                    Ok(None) => (
                        lang.tr("Seguridad actualizada", "Security updated")
                            .to_string(),
                        if enabled {
                            lang.tr(
                                "Código habilitado. Se aplicará al iniciar kscd.",
                                "Access code enabled. It will apply when kscd starts.",
                            )
                        } else {
                            lang.tr("Código deshabilitado.", "Access code disabled.")
                        }
                        .to_string(),
                    ),
                    Err(err) => ("Error".to_string(), err),
                })
            });
        });
    }

    // Regenerate token
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_regenerate_token(move || {
            run_busy_action(&weak, &ctx, false, |c| {
                let lang = c.config.language;
                let new_tok = match generate_token() {
                    Ok(t) => t,
                    Err(e) => return Some(("Error".to_string(), e)),
                };
                let mut updated = c.config.clone();
                updated.token = new_tok;
                Some(match apply_config_and_maybe_restart(c, updated) {
                    Ok(Some(pid)) => (
                        lang.tr("Código regenerado", "Code regenerated").to_string(),
                        if lang.is_en() {
                            format!("New code generated and kscd restarted (PID {pid}).")
                        } else {
                            format!("Nuevo código generado y servicio reiniciado (PID {pid}).")
                        },
                    ),
                    Ok(None) => (
                        lang.tr("Código regenerado", "Code regenerated").to_string(),
                        lang.tr(
                            "Nuevo código generado y guardado.",
                            "New access code generated and saved.",
                        )
                        .to_string(),
                    ),
                    Err(err) => ("Error".to_string(), err),
                })
            });
        });
    }

    // Clear logs
    {
        let weak = app.as_weak();
        let ctx = ctx.clone();
        app.on_clear_logs(move || {
            if let Some(ui) = weak.upgrade() {
                let res = clear_log(&ctx.lock().unwrap().paths);
                sync_ui(&ui, &ctx.lock().unwrap());
                if let Err(err) = res {
                    show_dialog(&ui, "Error", &err);
                }
            }
        });
    }

    update_ui::connect(&app, ctx.lock().unwrap().paths.clone());
    app.run().expect("Event loop error");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_settings_are_not_overwritten_even_after_config_changes() {
        let root = tempfile::tempdir().unwrap();
        let paths = ServicePaths {
            base_dir: root.path().to_path_buf(),
            ..Default::default()
        };
        let invalid = "bind_mode = \"local\"\nauth_enabled = true\n";
        std::fs::write(paths.config_path(), invalid).unwrap();
        assert!(load_config(&paths.config_path()).is_err());
        let mut ctx = AppContext {
            paths,
            config: KscConfig::default(),
            draft_rotate: RotateMode::Auto,
            config_invalid: true,
        };
        for state in [true, false] {
            ctx.config_invalid = state;
            assert!(save_checked(&ctx, &ctx.config).is_err());
            assert_eq!(
                std::fs::read_to_string(ctx.paths.config_path()).unwrap(),
                invalid
            );
        }
    }
}
