//! Carpeta de datos local (misma que usaba la versión Python, así la base de
//! datos, la bitácora y las actualizaciones descargadas siguen siendo las
//! mismas tras migrar): %LOCALAPPDATA%\ControlPasesSESEQ.
use std::path::PathBuf;

pub const APP_DIR_NAME: &str = "ControlPasesSESEQ";

pub fn data_dir() -> PathBuf {
    // CONTROL_PASES_DATA_DIR: solo para pruebas/desarrollo, para no tocar la
    // base de datos real del usuario.
    if let Some(dir) = std::env::var_os("CONTROL_PASES_DATA_DIR") {
        let dir = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join(APP_DIR_NAME);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn db_path() -> PathBuf {
    data_dir().join("control.db")
}
