//! Ventana principal y arranque de la app (equivale a app/main.py): geometría
//! recordada, cierre con transición cuando hay una actualización lista, y los
//! avisos hacia la interfaz web (toasts, diálogo de actualización).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::webview::PageLoadEvent;
use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::backend::Backend;
use crate::rutas::data_dir;
use crate::version::APP_VERSION;
use crate::{diag, telemetria, updater};

const ANCHO_POR_DEFECTO: u32 = 1180;
const ALTO_POR_DEFECTO: u32 = 820;
const ANCHO_MINIMO: u32 = 1000;
const ALTO_MINIMO: u32 = 680;

/// Banderas de Chromium del WebView2: red de fondo, resolución de proxy/WPAD y
/// DNS-over-HTTPS desactivados (la página es 100 % local y nunca necesita red
/// por su cuenta), y render por software -- en equipos con gráficos muy viejos
/// y sin driver propio el proceso de GPU de Chromium no logra inicializar y la
/// ventana se queda en blanco para siempre.
const ARGS_WEBVIEW2: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,DnsOverHttps,DnsOverHttpsUpgrade \
--disable-background-networking --disable-component-update --disable-domain-reliability \
--disable-client-side-phishing-detection --disable-sync --no-first-run --no-pings \
--no-service-autorun --no-proxy-server --dns-over-https-mode=off \
--disable-gpu --disable-gpu-compositing --disable-software-rasterizer";

pub struct EstadoVentana {
    ultimo_tamano: Mutex<(u32, u32)>,
    maximizada: AtomicBool,
    /// Evita un bucle infinito: la segunda vuelta por el evento de cierre
    /// (disparada tras la transición de actualización) sí debe seguir su curso.
    cierre_confirmado: AtomicBool,
}

fn leer_geometria() -> (u32, u32, bool) {
    let por_defecto = (ANCHO_POR_DEFECTO, ALTO_POR_DEFECTO, false);
    let Ok(texto) = std::fs::read_to_string(data_dir().join("ventana.json")) else { return por_defecto };
    let Ok(datos) = serde_json::from_str::<Value>(&texto) else { return por_defecto };
    let num = |k: &str, d: u32| datos.get(k).and_then(|v| v.as_u64()).map(|v| v as u32).unwrap_or(d);
    (
        num("width", ANCHO_POR_DEFECTO).max(ANCHO_MINIMO),
        num("height", ALTO_POR_DEFECTO).max(ALTO_MINIMO),
        datos.get("maximized").and_then(|v| v.as_bool()).unwrap_or(false),
    )
}

fn guardar_geometria(estado: &EstadoVentana) {
    let (w, h) = *estado.ultimo_tamano.lock().unwrap();
    let datos = json!({"maximized": estado.maximizada.load(Ordering::Relaxed), "width": w, "height": h});
    let _ = std::fs::write(data_dir().join("ventana.json"), datos.to_string());
}

/// "Efectos de transparencia" de Windows: se respeta en vez de forzar el blur.
fn transparencia_habilitada() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("EnableTransparency"))
        .map(|v| v != 0)
        .unwrap_or(true)
}

/// Mica (el fondo translúcido que pinta Windows) solo existe en Windows 11.
fn admite_mica() -> bool {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|build| build >= 22000)
}

/// La caché de WebView2 puede servir la interfaz de la versión anterior, así
/// que se borra al cambiar de versión (no en cada arranque).
fn limpiar_cache_si_cambio_la_version(datos_webview: &std::path::Path) {
    let marca = datos_webview.join("version_cache.txt");
    if std::fs::read_to_string(&marca).ok().as_deref() == Some(APP_VERSION) {
        return;
    }
    let _ = std::fs::remove_dir_all(datos_webview.join("EBWebView").join("Default").join("Cache"));
    let _ = std::fs::create_dir_all(datos_webview);
    let _ = std::fs::write(marca, APP_VERSION);
}

/// Ejecuta `expr` en la página cuando `window.Api` ya existe. bundle.js se
/// inyecta de forma asíncrona (ver index.html), así que un aviso que llegue
/// antes -- p. ej. del hilo del actualizador -- espera en vez de perderse.
fn js_api(app: &AppHandle, expr: &str) {
    if let Some(w) = app.get_webview_window("main") {
        let js = format!(
            "(function r(n){{ if(window.Api){{ {expr} }} else if(n>0){{ setTimeout(function(){{ r(n-1); }}, 100); }} }})(150);"
        );
        let _ = w.eval(js);
    }
}

fn js(v: &str) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "\"\"".into())
}

pub fn mostrar_toast(app: &AppHandle, mensaje: &str, tipo: &str) {
    js_api(app, &format!("Api.mostrarToast({}, {});", js(mensaje), js(tipo)));
}

pub fn mostrar_dialogo_actualizacion(app: &AppHandle, version: &str) {
    js_api(app, &format!("Api.mostrarDialogoActualizacion({});", js(version)));
}

pub fn mostrar_resultado_revision_manual(app: &AppHandle, motivo: Option<&str>) {
    let arg = motivo.filter(|m| !m.is_empty()).map(js).unwrap_or_else(|| "null".into());
    js_api(app, &format!("Api.mostrarResultadoRevisionManual({arg});"));
}

fn mostrar_estado_revision(app: &AppHandle, estado: &str) {
    js_api(app, &format!("Api.mostrarEstadoRevision({});", js(estado)));
}

fn mostrar_progreso_actualizacion(app: &AppHandle, mensaje: &str) {
    js_api(app, &format!("Api.mostrarProgresoActualizacion({});", js(mensaje)));
}

pub fn solicitar_cierre(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.close();
    }
}

#[tauri::command]
async fn llamar(
    backend: State<'_, Arc<Backend>>,
    metodo: String,
    args_json: String,
) -> Result<String, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || backend.llamar(&metodo, &args_json))
        .await
        .map_err(|e| e.to_string())
}

fn manejar_evento_ventana(window: &tauri::Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let app = window.app_handle();
    let Some(estado) = app.try_state::<Arc<EstadoVentana>>() else { return };
    match event {
        WindowEvent::Resized(tam) => {
            let maximizada = window.is_maximized().unwrap_or(false);
            estado.maximizada.store(maximizada, Ordering::Relaxed);
            if !maximizada && !window.is_minimized().unwrap_or(false) {
                let escala = window.scale_factor().unwrap_or(1.0);
                let logico = tam.to_logical::<f64>(escala);
                if logico.width > 0.0 && logico.height > 0.0 {
                    *estado.ultimo_tamano.lock().unwrap() = (logico.width.round() as u32, logico.height.round() as u32);
                }
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            // Si hay una actualización ya verificada, el cierre real se pospone
            // una fracción de segundo para que la pantalla de "cerrando para
            // actualizar" alcance a pintarse -- así el usuario ve la transición
            // en vez de que la ventana desaparezca sin explicación.
            if !estado.cierre_confirmado.load(Ordering::Relaxed) && updater::hay_actualizacion_lista().is_some() {
                api.prevent_close();
                estado.cierre_confirmado.store(true, Ordering::Relaxed);
                mostrar_progreso_actualizacion(app, "Cerrando para actualizar…");
                let w = window.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(750));
                    let _ = w.close();
                });
                return;
            }
            diag::log("evento closing");
            guardar_geometria(&estado);
            updater::instalar_al_cerrar();
        }
        _ => {}
    }
}

pub fn run() {
    let _sentry = telemetria::iniciar();
    diag::reiniciar();
    diag::log("main() inicio");

    let hubo_reparacion = !updater::desde_la_store() && updater::reparar_si_quedo_pendiente();
    diag::log(&format!("reparar_si_quedo_pendiente() -> {hubo_reparacion}"));
    let version_anterior = updater::revisar_si_se_acaba_de_actualizar();

    let transparencia_ok = transparencia_habilitada();
    diag::log(&format!("Efectos de transparencia de Windows habilitados: {transparencia_ok}"));

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![llamar])
        .on_window_event(manejar_evento_ventana)
        .setup(move |app| {
            let backend = Backend::new(app.handle().clone())?;
            diag::log("Backend creado (conexión SQLite abierta)");
            telemetria::identificar_instalacion();
            app.manage(Arc::new(backend));

            let (ancho, alto, maximizada) = leer_geometria();
            app.manage(Arc::new(EstadoVentana {
                ultimo_tamano: Mutex::new((ancho, alto)),
                maximizada: AtomicBool::new(maximizada),
                cierre_confirmado: AtomicBool::new(false),
            }));

            // Perfil propio de WebView2 en %LOCALAPPDATA% (no el %APPDATA%
            // itinerante): un perfil de usuario itinerante puede vivir en un
            // recurso de red, y el caché de Chromium sobre SMB es lentísimo.
            let datos_webview = data_dir().join("webview2");
            limpiar_cache_si_cambio_la_version(&datos_webview);
            let mica = transparencia_ok && admite_mica();

            let mut ventana = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Control de Pases e Incidencias - SESEQ")
                .inner_size(ancho as f64, alto as f64)
                .min_inner_size(ANCHO_MINIMO as f64, ALTO_MINIMO as f64)
                .maximized(maximizada)
                .data_directory(datos_webview)
                .additional_browser_args(ARGS_WEBVIEW2)
                .on_page_load(move |webview, payload| {
                    if payload.event() != PageLoadEvent::Finished {
                        return;
                    }
                    diag::log("evento loaded (HTML/CSS/JS ya cargados en WebView2)");
                    let app = webview.app_handle();
                    if !transparencia_ok {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.eval("document.documentElement.dataset.transparencia = \"off\"");
                        }
                    }
                    if mica {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.eval("document.documentElement.dataset.mica = \"on\"");
                        }
                    }
                    if version_anterior.is_some() {
                        mostrar_toast(app, &format!("Se actualizó a la versión {APP_VERSION}."), "update");
                    }
                });
            if mica {
                ventana = ventana.transparent(true).effects(EffectsBuilder::new().effect(Effect::Mica).build());
            }
            ventana.build()?;
            diag::log("evento shown (ventana creada)");

            // Instalada desde la Microsoft Store, la Store actualiza la app.
            if updater::desde_la_store() {
                diag::log("updater: instalada desde Microsoft Store -> no se buscan actualizaciones");
                diag::log("a punto de iniciar el bucle de eventos");
                return Ok(());
            }
            let app_handle = app.handle().clone();
            let app_estado = app.handle().clone();
            updater::iniciar_revision_en_segundo_plano(
                Box::new(move |version| mostrar_dialogo_actualizacion(&app_handle, &version)),
                Some(Box::new(move |motivo| {
                    let estado = if motivo.is_some() { "error" } else { "al_dia" };
                    mostrar_estado_revision(&app_estado, estado)
                })),
            );
            diag::log("a punto de iniciar el bucle de eventos");
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error al construir la aplicación");

    app.run(|_app, evento| {
        if let RunEvent::Exit = evento {
            diag::log("el bucle de eventos terminó (la ventana ya se cerró)");
            if let Some(cliente) = sentry::Hub::current().client() {
                cliente.flush(Some(Duration::from_secs(2)));
            }
        }
    });
}
