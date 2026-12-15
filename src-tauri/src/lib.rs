//! Control de Pases e Incidencias SESEQ -- versión Rust (Tauri + WebView2).
pub mod backend;
pub mod db;
pub mod diag;
pub mod festivos;
pub mod pdf;
pub mod reglas;
pub mod rutas;
pub mod telemetria;
pub mod updater;
pub mod ventana;
pub mod version;

pub fn run() {
    ventana::run();
}
