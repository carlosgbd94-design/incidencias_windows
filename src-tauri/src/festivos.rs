//! Calendario oficial de días festivos de México (Art. 74 LFT). Se usa solo
//! para sembrar la tabla `festivos` la primera vez que se necesita un año;
//! después el usuario puede editarla libremente.
use std::collections::HashSet;

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use rusqlite::Connection;

fn n_esimo_lunes(anio: i32, mes: u32, n: u32) -> NaiveDate {
    let mut d = NaiveDate::from_ymd_opt(anio, mes, 1).expect("fecha válida");
    let mut encontrados = 0;
    loop {
        if d.weekday() == Weekday::Mon {
            encontrados += 1;
            if encontrados == n {
                return d;
            }
        }
        d += Duration::days(1);
    }
}

fn ymd(anio: i32, mes: u32, dia: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(anio, mes, dia).expect("fecha válida")
}

pub fn festivos_oficiales_anio(anio: i32) -> Vec<(NaiveDate, &'static str)> {
    let mut f = vec![
        (ymd(anio, 1, 1), "Año Nuevo"),
        (n_esimo_lunes(anio, 2, 1), "Día de la Constitución"),
        (n_esimo_lunes(anio, 3, 3), "Natalicio de Benito Juárez"),
        (ymd(anio, 5, 1), "Día del Trabajo"),
        (ymd(anio, 9, 16), "Día de la Independencia"),
        (n_esimo_lunes(anio, 11, 3), "Día de la Revolución"),
        (ymd(anio, 12, 25), "Navidad"),
    ];
    if (anio - 2024).rem_euclid(6) == 0 {
        f.push((ymd(anio, 12, 1), "Transmisión del Poder Ejecutivo Federal"));
    }
    f
}

/// Siembra festivos oficiales para anio-1, anio y anio+1 si aún no existen.
pub fn asegurar_festivos_para(conn: &Connection, anio: i32) -> rusqlite::Result<()> {
    for a in [anio - 1, anio, anio + 1] {
        for (fecha, descripcion) in festivos_oficiales_anio(a) {
            conn.execute(
                "INSERT INTO festivos (fecha, descripcion, origen) VALUES (?1, ?2, 'oficial') \
                 ON CONFLICT(fecha) DO NOTHING",
                rusqlite::params![fecha.format("%Y-%m-%d").to_string(), descripcion],
            )?;
        }
    }
    Ok(())
}

pub fn obtener_festivos(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    let mut st = conn.prepare("SELECT fecha FROM festivos")?;
    let filas = st.query_map([], |r| r.get::<_, String>(0))?;
    filas.collect()
}
