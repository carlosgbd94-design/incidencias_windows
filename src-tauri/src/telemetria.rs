//! Recolección de errores (Sentry) de todas las instalaciones de la app.
//! Igual que en la versión Python: totalmente inofensivo si algo falla (sin
//! internet, sin DSN...), nunca bloquea el arranque y nunca propaga errores.
//!
//! Captura bugs reales (errores de métodos, pánicos, errores de JS), pero NO
//! cuelgues sin excepción -- para eso sigue estando la bitácora (diag.rs).
use sentry::protocol::{Attachment, User};

use crate::db::Fila;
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
            ..Default::default()
        },
    ));
    guard.is_enabled().then_some(guard)
}

/// Asocia los reportes de esta sesión con el trabajador de este equipo (un
/// solo trabajador por instalación), para saber de quién es cada reporte.
pub fn establecer_usuario(perfil: &Fila) {
    let texto = |k: &str| {
        perfil
            .get(k)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("desconocido")
            .to_string()
    };
    sentry::configure_scope(|scope| {
        scope.set_user(Some(User {
            id: Some(texto("no_empleado")),
            username: Some(texto("nombre")),
            ..Default::default()
        }));
    });
}

/// Envía un error ya capturado, con el startup.log de la sesión adjunto.
pub fn reportar(mensaje: &str) {
    if sentry::Hub::current().client().is_none() {
        return;
    }
    let adjunto = std::fs::read(data_dir().join("startup.log")).ok().map(|bytes| {
        let inicio = bytes.len().saturating_sub(100_000);
        Attachment {
            buffer: bytes[inicio..].to_vec(),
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
            sentry::capture_message(mensaje, sentry::Level::Error);
        },
    );
}
