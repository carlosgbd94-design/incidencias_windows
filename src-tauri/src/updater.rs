//! Auto-actualización silenciosa vía GitHub Releases (mismo diseño y mismos
//! archivos de estado que la versión Python).
//!
//! Al abrir la app revisa en segundo plano si hay una versión más nueva, la
//! descarga y verifica su SHA256 sin instalarla todavía; la instalación real
//! ocurre en silencio al cerrar la ventana. Un fallo al revisar no bloquea
//! nada: se avisa en pantalla y se reporta a Sentry.
//!
//! El estado "ya verificado, listo para instalar" también se persiste en disco
//! (listo.json): si una sesión se queda colgada y hay que matarla desde el
//! Administrador de tareas, la próxima apertura se autorepara lanzando el
//! instalador pendiente antes de crear la ventana.
//!
//! La instalación real la corre un proceso auxiliar aparte (update-helper/),
//! porque esta app tiene que cerrarse del todo antes de que el instalador
//! pueda reemplazar sus propios archivos.
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::diag;
use crate::rutas::data_dir;
use crate::telemetria;
use crate::version::APP_VERSION;

/// Repositorio público que solo tiene los instaladores; el código vive aparte.
const REPO: &str = "carlosgbd94-design/incidencias_windows_descargas";
const USER_AGENT: &str = "ControlPasesSESEQ-updater";
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const HELPER_EXE: &str = "ControlPasesSESEQ_UpdateHelper.exe";

/// (ruta del instalador, versión) ya verificados en esta sesión.
static LISTO: Mutex<Option<(String, String)>> = Mutex::new(None);

/// Resultado de la última revisión terminada: `None` mientras no termina.
static REVISION_OK: Mutex<Option<bool>> = Mutex::new(None);

/// Las apps de la Microsoft Store viven en `...\WindowsApps\`; ahí el
/// actualizador propio no debe hacer nada.
pub fn desde_la_store() -> bool {
    std::env::current_exe()
        .map(|p| p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("WindowsApps")))
        .unwrap_or(false)
}

/// "al_dia", "error" o "store"; `None` si todavía no se sabe.
pub fn estado_revision() -> Option<&'static str> {
    if desde_la_store() {
        return Some("store");
    }
    REVISION_OK.lock().unwrap().map(|ok| if ok { "al_dia" } else { "error" })
}

/// Deja constancia de un fallo: en el log siempre, en Sentry una vez por sesión.
fn registrar_fallo(detalle: &str) {
    diag::log(&format!("updater: FALLÓ la revisión ({detalle}) -> se reintentará la próxima apertura"));
    static REPORTADO: std::sync::Once = std::sync::Once::new();
    REPORTADO.call_once(|| telemetria::reportar(&format!("updater: falló la revisión: {detalle}")));
}

pub type AlTerminar = Box<dyn Fn(String) + Send + 'static>;
/// `None` = ya estaba al día; `Some(motivo)` = otro desenlace sin actualización.
pub type AlTerminarSinNovedad = Box<dyn Fn(Option<String>) + Send + 'static>;

fn archivo_marca() -> PathBuf {
    data_dir().join("actualizaciones").join("listo.json")
}

fn guardar_marca(ruta_exe: &str, version: &str) {
    let marca = archivo_marca();
    if let Some(dir) = marca.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(marca, json!({"ruta": ruta_exe, "version": version}).to_string());
}

fn leer_y_borrar_marca() -> Option<(String, String)> {
    let marca = archivo_marca();
    let contenido = std::fs::read_to_string(&marca).ok()?;
    let _ = std::fs::remove_file(&marca);
    let datos: Value = serde_json::from_str(&contenido).ok()?;
    let ruta = datos.get("ruta")?.as_str()?.to_string();
    let version = datos.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string();
    Path::new(&ruta).exists().then_some((ruta, version))
}

fn version_a_tupla(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| p.parse::<u64>().unwrap_or(0))
        .collect()
}

fn pedir_json(url: &str) -> Result<Value, String> {
    ureq::get(url)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(6))
        .call()
        .map_err(|e| e.to_string())?
        .into_json::<Value>()
        .map_err(|e| e.to_string())
}

fn descargar(url: &str, destino: &Path) -> Result<(), String> {
    let agente = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .build();
    let resp = agente
        .get(url)
        .set("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| e.to_string())?;
    let mut lector = resp.into_reader();
    let mut archivo = std::fs::File::create(destino).map_err(|e| e.to_string())?;
    std::io::copy(&mut lector, &mut archivo).map_err(|e| e.to_string())?;
    Ok(())
}

fn sha256_de(ruta: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(ruta).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// `al_terminar_sin_novedad` solo lo usa el botón "Buscar actualizaciones"
/// (revisión manual): la automática de al abrir la app nunca avisa cuando NO
/// hay nada nuevo.
fn revisar_y_preparar(al_terminar: AlTerminar, al_terminar_sin_novedad: Option<AlTerminarSinNovedad>) {
    diag::log(&format!("updater: revisando actualizaciones (versión local instalada: {APP_VERSION})"));
    let sin_novedad = |motivo: Option<&str>| {
        *REVISION_OK.lock().unwrap() = Some(motivo.is_none());
        if let Some(cb) = &al_terminar_sin_novedad {
            cb(motivo.map(str::to_string));
        }
    };

    // CONTROL_PASES_API_URL: solo para pruebas (servidor local que imita a GitHub).
    let url_oficial = format!("https://api.github.com/repos/{REPO}/releases/latest");
    // En release la URL es siempre la oficial (la variable no se lee).
    let url_api = if cfg!(debug_assertions) {
        std::env::var("CONTROL_PASES_API_URL").unwrap_or(url_oficial)
    } else {
        url_oficial
    };
    let release = match pedir_json(&url_api) {
        Ok(r) => r,
        Err(e) => {
            registrar_fallo(&e.to_string());
            return sin_novedad(Some("error"));
        }
    };
    let version_remota = release.get("tag_name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    diag::log(&format!("updater: GitHub respondió, última versión publicada = {version_remota:?}"));
    if version_a_tupla(&version_remota) <= version_a_tupla(APP_VERSION) {
        diag::log("updater: ya está al día, no hay nada más nuevo -> no hace nada");
        return sin_novedad(None);
    }

    let assets: Vec<(String, String)> = release
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|lista| {
            lista
                .iter()
                .filter_map(|a| {
                    Some((
                        a.get("name")?.as_str()?.to_string(),
                        a.get("browser_download_url")?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let buscar = |sufijo: &str| assets.iter().find(|(n, _)| n.to_lowercase().ends_with(sufijo)).cloned();
    let (Some((exe_nombre, exe_url)), Some((sha_nombre, sha_url))) = (buscar("_setup.exe"), buscar(".sha256"))
    else {
        registrar_fallo("faltan assets esperados en el release; no se instala sin verificar");
        return sin_novedad(Some("faltan_assets"));
    };

    let carpeta = data_dir().join("actualizaciones");
    let _ = std::fs::create_dir_all(&carpeta);
    let (ruta_exe, ruta_sha) = (carpeta.join(&exe_nombre), carpeta.join(&sha_nombre));

    diag::log(&format!("updater: descargando {sha_nombre}..."));
    let mut resultado = descargar(&sha_url, &ruta_sha);
    if resultado.is_ok() {
        diag::log(&format!("updater: descargando {exe_nombre}..."));
        resultado = descargar(&exe_url, &ruta_exe);
    }
    if let Err(e) = resultado {
        registrar_fallo(&e.to_string());
        return sin_novedad(Some("error"));
    }
    diag::log("updater: descarga completa, verificando checksum...");

    let esperado = std::fs::read_to_string(&ruta_sha)
        .ok()
        .and_then(|t| t.split_whitespace().next().map(|s| s.to_lowercase()))
        .unwrap_or_default();
    let real = sha256_de(&ruta_exe).unwrap_or_default();
    if real != esperado {
        registrar_fallo(&format!("checksum no coincide (esperado={esperado}, real={real}); se descarta la descarga"));
        let _ = std::fs::remove_file(&ruta_exe);
        let _ = std::fs::remove_file(&ruta_sha);
        return sin_novedad(Some("checksum")); // descarga corrupta o manipulada: NUNCA instalar esto
    }

    diag::log(&format!(
        "updater: checksum OK. Actualización {version_remota} lista para instalarse al cerrar la app"
    ));
    let ruta_txt = ruta_exe.to_string_lossy().to_string();
    *LISTO.lock().unwrap() = Some((ruta_txt.clone(), version_remota.clone()));
    guardar_marca(&ruta_txt, &version_remota);
    *REVISION_OK.lock().unwrap() = Some(true);
    al_terminar(version_remota);
}

/// Lanza la revisión en un hilo aparte para nunca demorar el arranque.
pub fn iniciar_revision_en_segundo_plano(
    al_terminar: AlTerminar,
    al_terminar_sin_novedad: Option<AlTerminarSinNovedad>,
) {
    std::thread::spawn(move || revisar_y_preparar(al_terminar, al_terminar_sin_novedad));
}

/// (ruta del instalador, versión) si ya hay una actualización verificada.
pub fn hay_actualizacion_lista() -> Option<(String, String)> {
    LISTO.lock().unwrap().clone()
}

fn lanzar_instalador_silencioso(ruta: &str) {
    let _ = Command::new(ruta)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn();
}

fn copiar_dir(origen: &Path, destino: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destino)?;
    for entrada in std::fs::read_dir(origen)? {
        let entrada = entrada?;
        let (de, a) = (entrada.path(), destino.join(entrada.file_name()));
        if entrada.file_type()?.is_dir() {
            copiar_dir(&de, &a)?;
        } else {
            std::fs::copy(&de, &a)?;
        }
    }
    Ok(())
}

/// Copia el helper empaquetado (junto a la app, en `updater\`) fuera de la
/// carpeta de instalación antes de lanzarlo: si corriera desde ahí, Inno Setup
/// no podría reemplazar esa carpeta mientras el helper sigue abierto. Devuelve
/// `false` (sin lanzar nada) si el helper no existe, para recurrir al método
/// silencioso sin ventana de progreso.
fn lanzar_con_ventana_de_progreso(ruta_instalador: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let Some(origen) = exe.parent().map(|d| d.join("updater")) else { return false };
    if !origen.join(HELPER_EXE).exists() {
        return false;
    }
    let destino = data_dir().join("actualizaciones").join("helper");
    let _ = std::fs::remove_dir_all(&destino);
    if copiar_dir(&origen, &destino).is_err() {
        return false;
    }
    Command::new(destino.join(HELPER_EXE))
        .args(["--installer", ruta_instalador, "--wait-pid", &std::process::id().to_string()])
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .is_ok()
}

/// Lanza la instalación ya verificada (la app está a punto de cerrarse, no se
/// espera a que termine). Limpia el estado: si se llama dos veces, la segunda
/// no relanza nada.
pub fn instalar_al_cerrar() {
    let Some((ruta, _)) = LISTO.lock().unwrap().take() else {
        diag::log("updater: instalar_al_cerrar() llamado pero no hay nada listo -> no hace nada");
        return;
    };
    diag::log(&format!("updater: lanzando instalador ({ruta})"));
    if !lanzar_con_ventana_de_progreso(&ruta) {
        diag::log(
            "updater: helper de actualización no disponible (¿modo desarrollo, o versión anterior a que \
             existiera?) -> instala directo, sin ventana de progreso propia",
        );
        lanzar_instalador_silencioso(&ruta);
    }
}

/// Compara APP_VERSION con la última versión registrada como ejecutada en
/// esta máquina. Si difieren (y no es la primera ejecución), la actualización
/// silenciosa se aplicó: devuelve la versión anterior para avisarle al usuario.
pub fn revisar_si_se_acaba_de_actualizar() -> Option<String> {
    let ruta = data_dir().join("ultima_version_ejecutada.txt");
    let anterior = std::fs::read_to_string(&ruta)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let _ = std::fs::write(&ruta, APP_VERSION);
    match anterior {
        Some(a) if a != APP_VERSION => {
            diag::log(&format!(
                "updater: versión ejecutada ({APP_VERSION}) distinta a la última registrada ({a}) -> \
                 la actualización silenciosa sí se aplicó"
            ));
            Some(a)
        }
        _ => None,
    }
}

/// Debe llamarse UNA vez al inicio, antes de crear la ventana: si una sesión
/// anterior dejó un instalador verificado que nunca se pudo aplicar, lo lanza.
pub fn reparar_si_quedo_pendiente() -> bool {
    let Some((ruta, version)) = leer_y_borrar_marca() else {
        diag::log("updater: reparar_si_quedo_pendiente() -> no había ninguna marca pendiente de una sesión anterior");
        return false;
    };
    // La marca sigue en disco después de una actualización que SÍ se aplicó:
    // sin esta comparación, la versión recién instalada se reinstalaba sola.
    if version_a_tupla(&version) <= version_a_tupla(APP_VERSION) {
        diag::log(&format!("updater: la marca pendiente ({version}) ya está instalada -> se descarta"));
        return false;
    }
    diag::log(&format!(
        "updater: había una actualización verificada de una sesión anterior ({version}) que nunca se pudo \
         aplicar -> se lanza ahora, antes de abrir la ventana"
    ));
    lanzar_instalador_silencioso(&ruta);
    true
}
