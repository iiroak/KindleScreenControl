// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
use super::{AppWindow, Language, ServicePaths, show_dialog, update};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

type Offer = Arc<Mutex<Option<update::Release>>>;

fn language(ui: &AppWindow) -> Language {
    if ui.get_is_en() {
        Language::En
    } else {
        Language::Es
    }
}

fn error_text(lang: Language, err: update::Error) -> &'static str {
    use update::Error::*;
    match err {
        Network => lang.tr("No se pudo conectar con GitHub. Comprueba la red y la fecha del Kindle e inténtalo de nuevo.",
            "GitHub could not be reached. Check Wi-Fi and your Kindle's clock and try again."),
        Invalid => lang.tr("No se pudo verificar la publicación. No se ha instalado nada.",
            "Release verification failed. Nothing was installed."),
        Storage => lang.tr("Comprueba el espacio disponible y la instalación en el Kindle.",
            "Check free storage and the installation on your Kindle."),
        Stop => lang.tr("No se pudo detener el servicio. No se ha instalado nada.",
            "Could not stop the service. Nothing was installed."),
        Install => lang.tr("No se pudo instalar la actualización. Comprueba la instalación e inténtalo de nuevo.",
            "Update failed. Check your installation and try again."),
        Recovery => lang.tr("La actualización no se completó. Comprueba la instalación y reinstala por el mismo método si es necesario.",
            "Update incomplete. Check your installation and reinstall using the same method if needed."),
    }
}

fn check(ui: &AppWindow, pending: Offer, manual: bool) {
    if ui.get_checking() || ui.get_busy() || ui.get_installing() {
        return;
    }
    ui.set_checking(true);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = update::check();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            ui.set_checking(false);
            // Never replace a service dialog or a configuration warning.
            if ui.get_show_dialog() || ui.get_busy() {
                return;
            }
            let lang = language(&ui);
            match result {
                Ok(Some(release)) => {
                    let v = &release.version;
                    let message = if lang.is_en() {
                        format!(
                            "Version {v} is available on GitHub. Install it now? The service will stop. Your settings will be kept."
                        )
                    } else {
                        format!(
                            "La versión {v} está disponible en GitHub. ¿Quieres instalarla ahora? El servicio se detendrá y se conservarán tus ajustes."
                        )
                    };
                    *pending.lock().unwrap() = Some(release);
                    ui.set_update_offer(true);
                    show_dialog(
                        &ui,
                        lang.tr("Actualización disponible", "Update available"),
                        &message,
                    );
                }
                Ok(None) if manual => show_dialog(
                    &ui,
                    lang.tr("Actualizaciones", "Updates"),
                    lang.tr(
                        "Ya tienes la última versión estable.",
                        "You have the latest stable version.",
                    ),
                ),
                Err(err) if manual => show_dialog(
                    &ui,
                    lang.tr("Actualizaciones", "Updates"),
                    error_text(lang, err),
                ),
                _ => {}
            }
        });
    });
}

pub fn connect(app: &AppWindow, paths: ServicePaths) {
    let pending = Offer::default();
    let weak = app.as_weak();
    let shared = pending.clone();
    app.on_check_update(move || {
        if let Some(ui) = weak.upgrade() {
            check(&ui, shared.clone(), true);
        }
    });
    let weak = app.as_weak();
    let shared = pending.clone();
    app.on_install_update(move || {
        let Some(ui) = weak.upgrade() else { return; };
        if !ui.get_update_offer() || ui.get_installing() { return; }
        let Some(release) = shared.lock().unwrap().take() else { return; };
        let lang = language(&ui);
        ui.set_update_offer(false);
        ui.set_installing(true);
        show_dialog(&ui, lang.tr("Actualizando", "Updating"),
            lang.tr("Descargando y verificando el paquete. Mantén el Kindle encendido y desconectado del USB.",
                "Downloading and verifying the package. Keep the Kindle awake and disconnected from USB."));
        let weak = weak.clone();
        let paths = paths.clone();
        std::thread::spawn(move || {
            let result = update::install(&paths, &release);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return; };
                ui.set_installing(false);
                match result {
                    Ok(()) => {
                        ui.set_updated(true);
                        show_dialog(&ui, lang.tr("Actualización instalada", "Update installed"),
                            lang.tr("Vuelve a abrir la aplicación desde la Biblioteca para usar la nueva versión. El servicio está detenido.",
                                "Reopen the app from your Library to use the new version. The service is stopped."));
                    }
                    Err(err) => {
                        ui.set_running(super::is_running(&paths).is_some());
                        show_dialog(&ui, lang.tr("Actualizaciones", "Updates"), error_text(lang, err));
                    }
                }
            });
        });
    });
    // Desktop previews and unit tests don't contact GitHub on startup.
    if cfg!(all(target_os = "linux", target_arch = "arm")) && !app.get_show_dialog() {
        check(app, pending, false);
    }
}
