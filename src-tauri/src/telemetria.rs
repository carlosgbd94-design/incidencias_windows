//! Recolección de errores (Sentry) de todas las instalaciones de la app.
//! Igual que en la versión Python: totalmente inofensivo si algo falla (sin
//! internet, sin DSN...), nunca bloquea el arranque y nunca propaga errores.
//!
//! Captura bugs reales (errores de métodos, pánicos, errores de JS), pero NO
//! cuelgues sin excepción -- para eso sigue estando la bitácora (diag.rs).
use std::hash::{BuildHasher, Hasher};

use sentry::protocol::{Attachment, User};

use crate::rutas::data_dir;
use crate::version::APP_VERSION;

/// El DSN de un cliente está pensado para ir embebido en la app: no es un
/// secreto, solo identifica a dónde mandar los reportes.
const SENTRY_DSN: &str =
    "https://f2e244051acd6fa415c2102e1aee08de@o4511548180267008.ingest.us.sentry.io/4511966828691456";

/// Debe llamarse al inicio de `run()`; el guard devuelto debe vivir hasta el
/// final del proceso (al soltarse, vacía la cola de envío).
pub fn iniciar() -> Option<sentry::ClientInitGuard> {
    // Las ejecuciones de prueba (datos o carpeta de exportación alternativos)
    // nunca reportan: sus errores provocados a propósito no son del trabajador.
    if std::env::var_os("CONTROL_PASES_DATA_DIR").is_some()
        || std::env::var_os("CONTROL_PASES_DIR_PRUEBA").is_some()
    {
        return None;
    }
    let guard = sentry::init((
        SENTRY_DSN,
        sentry::ClientOptions {
            release: Some(format!("control-pases-seseq@{APP_VERSION}").into()),
            send_default_pii: false,
            // Sin esto se envía el nombre del equipo.
            server_name: Some("equipo".into()),
            ..Default::default()
        },
    ));
    guard.is_enabled().then_some(guard)
}

/// Identifica la instalación, no a la persona: un número al azar guardado junto
/// a los datos. Ningún reporte lleva nombre, número de empleado ni nombre del
/// equipo. El mismo número queda en startup.log, para poder relacionar un
/// reporte con un equipo cuando su dueño lo comparte.
pub fn identificar_instalacion() {
    if sentry::Hub::current().client().is_none() {
        return;
    }
    let ruta = data_dir().join("id_instalacion.txt");
    let guardado = std::fs::read_to_string(&ruta)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let id = guardado.unwrap_or_else(|| {
        // RandomState trae semillas al azar del sistema: basta para distinguir equipos.
        let azar = || std::collections::hash_map::RandomState::new().build_hasher().finish();
        let nuevo = format!("{:016x}{:016x}", azar(), azar());
        let _ = std::fs::write(&ruta, &nuevo);
        nuevo
    });
    crate::diag::log(&format!("telemetria: instalación {id}"));
    sentry::configure_scope(|scope| {
        scope.set_user(Some(User {
            id: Some(id),
            ..Default::default()
        }));
    });
}

/// Quita la carpeta del usuario de Windows (suele llevar su nombre) de
/// cualquier texto antes de enviarlo.
fn anonimizar(texto: &str) -> String {
    let Ok(perfil) = std::env::var("USERPROFILE") else { return texto.to_string() };
    if perfil.is_empty() {
        return texto.to_string();
    }
    [perfil.replace('\\', "\\\\"), perfil.replace('\\', "/"), perfil]
        .iter()
        .fold(texto.to_string(), |acc, forma| acc.replace(forma.as_str(), "%USERPROFILE%"))
}

/// Envía un error ya capturado, con el startup.log de la sesión adjunto.
pub fn reportar(mensaje: &str) {
    if sentry::Hub::current().client().is_none() {
        return;
    }
    let adjunto = std::fs::read(data_dir().join("startup.log")).ok().map(|bytes| {
        let inicio = bytes.len().saturating_sub(100_000);
        Attachment {
            buffer: anonimizar(&String::from_utf8_lossy(&bytes[inicio..])).into_bytes(),
            filename: "startup.log".into(),
            content_type: Some("text/plain".into()),
            ..Default::default()
        }
    });
    sentry::with_scope(
        |scope| {
            if let Some(a) = adjunto {
                scope.add_attachment(a);
            }
        },
        || {
            sentry::capture_message(&anonimizar(mensaje), sentry::Level::Error);
        },
    );
}
