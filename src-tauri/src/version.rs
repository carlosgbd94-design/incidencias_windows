//! Fuente única de verdad de la versión de la app en tiempo de ejecución.
//!
//! IMPORTANTE: debe coincidir siempre con `MyAppVersion` en
//! installer/setup_rust.iss y con `version` en Cargo.toml / tauri.conf.json.
pub const APP_VERSION: &str = "1.8.0";
