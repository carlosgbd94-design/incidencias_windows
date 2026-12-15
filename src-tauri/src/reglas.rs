//! Reglas de negocio: tiempo de pases, límites, días hábiles y días especiales.
use std::collections::HashSet;

use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::Connection;

pub const MAX_MINUTOS_DIA: i64 = 120;
pub const MAX_MINUTOS_MES: i64 = 360;
pub const DIAS_ORDINARIO: i64 = 10;
pub const ORDEN_TIPOS: [&str; 6] = [
    "primero", "segundo", "riesgo_alto", "riesgo_mediano", "riesgo_bajo", "extraordinario",
];

const ORDINALES: [&str; 10] = [
    "Primero", "Segundo", "Tercero", "Cuarto", "Quinto",
    "Sexto", "Séptimo", "Octavo", "Noveno", "Décimo",
];

pub fn dias_para_riesgo(nivel: &str) -> Option<i64> {
    match nivel {
        "Alto" => Some(12),
        "Mediano" => Some(8),
        "Bajo" => Some(5),
        _ => None,
    }
}

/// Equivalente a `datetime.strptime(hora, "%H:%M")` (1-2 dígitos por campo):
/// devuelve los minutos desde la medianoche, o `None` si no coincide.
pub fn parse_hora(hora: &str) -> Option<i64> {
    let (h, m) = hora.split_once(':')?;
    let valido = |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !valido(h) || !valido(m) {
        return None;
    }
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    if h > 23 || m > 59 {
        return None;
    }
    Some(h * 60 + m)
}

fn hora_o_error(hora: &str) -> Result<i64, String> {
    parse_hora(hora).ok_or_else(|| format!("time data '{hora}' does not match format '%H:%M'"))
}

/// - Si regresa: minutos = hora_regreso - hora_salida.
/// - Si no regresa: minutos = hora_fin_turno - hora_salida (el pase consume el
///   resto del turno porque el trabajador ya no vuelve).
pub fn calcular_minutos_pase(
    hora_salida: &str,
    regresa: bool,
    hora_regreso: Option<&str>,
    hora_fin_turno: &str,
) -> Result<i64, String> {
    let salida = hora_o_error(hora_salida)?;
    if regresa {
        let Some(hr) = hora_regreso.filter(|s| !s.is_empty()) else {
            return Err("Falta la hora de regreso.".into());
        };
        let regreso = hora_o_error(hr)?;
        if regreso <= salida {
            return Err("La hora de regreso debe ser posterior a la hora de salida.".into());
        }
        Ok(regreso - salida)
    } else {
        let fin = hora_o_error(hora_fin_turno)?;
        if fin <= salida {
            return Err("La hora de salida del pase debe ser antes del fin de tu turno.".into());
        }
        Ok(fin - salida)
    }
}

/// Verifica que el pase no exceda 2 h/día ni 6 h/mes. `Err(motivo)` si excede.
pub fn validar_limite_pase(
    conn: &Connection,
    fecha: &str,
    minutos_nuevos: i64,
    excluir_id: Option<i64>,
) -> rusqlite::Result<Result<(), String>> {
    let mes: String = fecha.chars().take(7).collect();
    let excluir = excluir_id.unwrap_or(-1);
    // `id != -1` siempre es cierto (los ids son positivos), así que equivale
    // a no excluir nada cuando no se pasa `excluir_id`.
    let acumulado_dia: i64 = conn.query_row(
        "SELECT COALESCE(SUM(minutos), 0) FROM pases_particulares WHERE fecha = ?1 AND id != ?2",
        rusqlite::params![fecha, excluir],
        |r| r.get(0),
    )?;
    let acumulado_mes: i64 = conn.query_row(
        "SELECT COALESCE(SUM(minutos), 0) FROM pases_particulares WHERE substr(fecha, 1, 7) = ?1 AND id != ?2",
        rusqlite::params![mes, excluir],
        |r| r.get(0),
    )?;
    if acumulado_dia + minutos_nuevos > MAX_MINUTOS_DIA {
        return Ok(Err(format!(
            "Este pase excede el límite de 2 horas por día. Ya tienes {acumulado_dia} min usados ese día."
        )));
    }
    if acumulado_mes + minutos_nuevos > MAX_MINUTOS_MES {
        return Ok(Err(format!(
            "Este pase excede el límite de 6 horas mensuales. Ya tienes {acumulado_mes} min usados ese mes."
        )));
    }
    Ok(Ok(()))
}

pub fn ordinal_es(n: usize) -> String {
    if (1..=ORDINALES.len()).contains(&n) {
        ORDINALES[n - 1].to_string()
    } else {
        format!("{n}°")
    }
}

pub fn es_dia_habil(d: NaiveDate, festivos: &HashSet<String>) -> bool {
    d.weekday().num_days_from_monday() < 5 && !festivos.contains(&d.format("%Y-%m-%d").to_string())
}

pub fn dias_habiles(inicio: NaiveDate, fin: NaiveDate, festivos: &HashSet<String>) -> i64 {
    if fin < inicio {
        return 0;
    }
    let mut total = 0;
    let mut d = inicio;
    while d <= fin {
        if es_dia_habil(d, festivos) {
            total += 1;
        }
        d += Duration::days(1);
    }
    total
}

/// Fecha del n-ésimo día hábil contando desde `inicio` (inclusive).
pub fn fecha_fin_por_dias_habiles(inicio: NaiveDate, n: i64, festivos: &HashSet<String>) -> NaiveDate {
    if n <= 0 {
        return inicio;
    }
    let mut d = inicio;
    let mut contados = 0;
    loop {
        if es_dia_habil(d, festivos) {
            contados += 1;
            if contados == n {
                return d;
            }
        }
        d += Duration::days(1);
    }
}

/// Regla del formato F03: si cae en fin de semana o festivo oficial, no se otorga.
pub fn validar_dia_especial(fecha: NaiveDate, festivos: &HashSet<String>) -> (bool, &'static str) {
    if fecha.weekday().num_days_from_monday() >= 5 {
        return (false, "Ese día cae en fin de semana, así que no se otorga según la regla del formato.");
    }
    if festivos.contains(&fecha.format("%Y-%m-%d").to_string()) {
        return (false, "Ese día es festivo oficial, así que no se otorga según la regla del formato.");
    }
    (true, "")
}

/// '1 hora, 30 minutos', '2 horas', '45 minutos'.
pub fn formatear_duracion(minutos: i64) -> String {
    let (horas, mins) = (minutos.div_euclid(60), minutos.rem_euclid(60));
    let mut partes = Vec::new();
    if horas != 0 {
        partes.push(format!("{horas} hora{}", if horas != 1 { "s" } else { "" }));
    }
    if mins != 0 || partes.is_empty() {
        partes.push(format!("{mins} minuto{}", if mins != 1 { "s" } else { "" }));
    }
    partes.join(", ")
}
