//! Bitácora de arranque (startup.log): texto plano con fecha/hora que
//! sobrevive aunque el proceso termine matado. Si escribir el log falla, se
//! ignora en silencio: nunca debe ser "otra cosa más que se puede romper".
use std::io::Write;

use chrono::Local;

use crate::rutas::data_dir;

const MAX_BYTES: u64 = 300_000;

fn abrir_append(nombre: &str) -> Option<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(data_dir().join(nombre))
        .ok()
}

/// Marca el inicio de una nueva sesión sin borrar las anteriores; recorta por
/// el principio si el archivo crece demasiado.
pub fn reiniciar() {
    let ruta = data_dir().join("startup.log");
    if let Ok(meta) = std::fs::metadata(&ruta) {
        if meta.len() > MAX_BYTES {
            if let Ok(bytes) = std::fs::read(&ruta) {
                let inicio = bytes.len().saturating_sub(MAX_BYTES as usize);
                let _ = std::fs::write(&ruta, &bytes[inicio..]);
            }
        }
    }
    if let Some(mut f) = abrir_append("startup.log") {
        let marca = Local::now().format("%Y-%m-%dT%H:%M:%S");
        let _ = writeln!(f, "\n===== NUEVA SESIÓN: {marca} =====");
    }
}

pub fn log(mensaje: &str) {
    if let Some(mut f) = abrir_append("startup.log") {
        let marca = Local::now().format("%Y-%m-%dT%H:%M:%S%.3f");
        let _ = writeln!(f, "[{marca}] {mensaje}");
    }
}

/// Agrega una entrada a debug.log (errores de métodos y de JS).
pub fn debug(texto: &str) {
    if let Some(mut f) = abrir_append("debug.log") {
        let marca = Local::now().format("%Y-%m-%dT%H:%M:%S");
        let _ = writeln!(f, "[{marca}] {texto}");
    }
}
