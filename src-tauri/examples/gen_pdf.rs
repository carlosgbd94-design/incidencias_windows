//! Herramienta de verificación (no forma parte de la app): genera un PDF a
//! partir de un fixture JSON para compararlo contra el que produce la versión
//! Python con los mismos datos.
//!   cargo run --example gen_pdf -- fixture.json salida.pdf
use std::collections::HashMap;

use control_pases_lib::db::Fila;
use control_pases_lib::pdf;
use serde_json::Value;

fn filas(v: &Value) -> Vec<Fila> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_object().cloned()).collect())
        .unwrap_or_default()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let fx: Value = serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let perfil: Fila = fx["perfil"].as_object().cloned().unwrap();
    let jefe = fx["jefe"].as_str().unwrap().to_string();
    let bytes = if fx["tipo"] == "pases" {
        pdf::generar_pdf_pases(
            &perfil,
            &filas(&fx["particulares"]),
            &filas(&fx["oficiales"]),
            &jefe,
            fx["mes"].as_u64().unwrap() as u32,
            fx["anio"].as_i64().unwrap() as i32,
        )
    } else {
        let por_tipo: HashMap<String, Vec<Fila>> = fx["periodos_por_tipo"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), filas(v)))
            .collect();
        let dia = fx["dia_especial"].as_object().cloned();
        pdf::generar_pdf_vacaciones(&perfil, &por_tipo, dia.as_ref(), &jefe, fx["anio"].as_i64().unwrap() as i32)
    }
    .expect("no se pudo generar el PDF");
    std::fs::write(&args[2], bytes).unwrap();
}
