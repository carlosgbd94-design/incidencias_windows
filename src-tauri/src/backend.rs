//! Capa de servicio que la interfaz web llama por nombre (ver `llamar`).
//! Puerto 1 a 1 de app/backend.py: mismos métodos, mismas validaciones y
//! mismos mensajes, y el mismo contrato de respuesta {"ok","error","data"}.
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

use chrono::{Datelike, Local, NaiveDate};
use rusqlite::{params, params_from_iter, Connection};
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::db::{self, consultar, consultar_uno, contar, obtener_perfil, Fila};
use crate::festivos::{asegurar_festivos_para, obtener_festivos};
use crate::reglas::{
    calcular_minutos_pase, dias_habiles, dias_para_riesgo, fecha_fin_por_dias_habiles,
    formatear_duracion, validar_dia_especial, validar_limite_pase, DIAS_ORDINARIO,
    MAX_MINUTOS_DIA, MAX_MINUTOS_MES, ORDEN_TIPOS,
};
use crate::version::APP_VERSION;
use crate::{diag, pdf, telemetria, updater, ventana};

/// Error de un método. `Falla` es una validación deliberada (el equivalente
/// de `_fail(...)`: se le muestra tal cual al usuario). `Interno` es un bug o
/// fallo no previsto (el equivalente de una excepción de Python): queda en
/// debug.log y en la telemetría, y el usuario ve un mensaje genérico.
pub enum E {
    Falla(String),
    Interno(String),
}

type R = Result<Value, E>;

fn fail<T>(msg: impl Into<String>) -> Result<T, E> {
    Err(E::Falla(msg.into()))
}

impl From<rusqlite::Error> for E {
    fn from(e: rusqlite::Error) -> Self {
        E::Interno(format!("sqlite: {e}"))
    }
}

static NULL: Value = Value::Null;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&NULL)
}

/// Truthiness de Python (`bool(x)`, `x or ...`).
fn verdad(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `(valor or "")` como texto, sin recortar.
fn texto(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null | Value::Bool(false) => String::new(),
        otro if !verdad(otro) => String::new(),
        otro => otro.to_string(),
    }
}

fn texto_t(v: &Value) -> String {
    texto(v).trim().to_string()
}

fn opt_texto(v: &Value) -> Option<String> {
    let t = texto(v);
    (!t.is_empty()).then_some(t)
}

/// `int(x)` de Python: acepta números y cadenas numéricas.
fn entero(v: &Value) -> Result<i64, E> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .ok_or_else(|| E::Interno(format!("int({v})"))),
        Value::String(s) => s
            .trim()
            .parse::<i64>()
            .map_err(|_| E::Interno(format!("invalid literal for int(): {s:?}"))),
        Value::Bool(b) => Ok(*b as i64),
        otro => Err(E::Interno(format!("int({otro})"))),
    }
}

fn fecha_iso(s: &str) -> Result<NaiveDate, E> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| E::Interno(format!("Invalid isoformat string: {s:?}")))
}

fn fmt_fecha(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn mapa_bool(mut f: Fila, campo: &str) -> Fila {
    let v = f.get(campo).and_then(|v| v.as_i64()).unwrap_or(0) != 0;
    f.insert(campo.to_string(), Value::Bool(v));
    f
}

fn ok(data: Value) -> R {
    Ok(data)
}

fn ok_vacio() -> R {
    Ok(Value::Null)
}

fn riesgo_a_tipo(nivel: &str) -> Option<&'static str> {
    match nivel {
        "Alto" => Some("riesgo_alto"),
        "Mediano" => Some("riesgo_mediano"),
        "Bajo" => Some("riesgo_bajo"),
        _ => None,
    }
}

fn sql_exportado(incluir_exportados: bool) -> &'static str {
    if incluir_exportados { "" } else { "AND exportado=0" }
}

pub struct Backend {
    conn: Mutex<Connection>,
    app: AppHandle,
}

impl Backend {
    pub fn new(app: AppHandle) -> rusqlite::Result<Self> {
        let conn = db::abrir()?;
        db::init_db(&conn)?;
        Ok(Backend { conn: Mutex::new(conn), app })
    }

    pub fn perfil(&self) -> Option<Fila> {
        let conn = self.conn.lock().ok()?;
        obtener_perfil(&conn).ok()
    }

    /// Punto de entrada del puente JS: despacha por nombre, con los
    /// argumentos y la respuesta codificados como JSON (igual que el
    /// `Puente.llamar` de la versión Qt).
    pub fn llamar(&self, metodo: &str, args_json: &str) -> String {
        let args: Vec<Value> = match serde_json::from_str(args_json) {
            Ok(Value::Array(a)) => a,
            Ok(_) | Err(_) => {
                return json!({"ok": false, "error": "Argumentos inválidos.", "data": null}).to_string();
            }
        };
        let resultado = catch_unwind(AssertUnwindSafe(|| self.despachar(metodo, &args)))
            .unwrap_or_else(|p| {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "pánico desconocido".into());
                Err(E::Interno(format!("panic: {msg}")))
            });
        let respuesta = match resultado {
            Ok(data) => json!({"ok": true, "error": null, "data": data}),
            Err(E::Falla(m)) => json!({"ok": false, "error": m, "data": null}),
            Err(E::Interno(detalle)) => {
                telemetria::reportar(&format!("{metodo}: {detalle}"));
                diag::debug(&format!("{metodo}{args:?}\n{detalle}\n"));
                json!({
                    "ok": false,
                    "error": "Ocurrió un error inesperado. Ya quedó registrado para revisión.",
                    "data": null
                })
            }
        };
        respuesta.to_string()
    }

    fn despachar(&self, metodo: &str, a: &[Value]) -> R {
        let arg = |i: usize| a.get(i).unwrap_or(&NULL);
        match metodo {
            // ---------------- Meta ----------------
            "version_actual" => ok(json!(APP_VERSION)),
            "actualizacion_lista" => ok(match updater::hay_actualizacion_lista() {
                Some((ruta, version)) => json!({"ruta": ruta, "version": version}),
                None => Value::Null,
            }),
            "estado_revision" => ok(json!(updater::estado_revision())),
            "actualizar_ahora" => self.actualizar_ahora(),
            "revisar_actualizaciones_ahora" => self.revisar_actualizaciones_ahora(),
            // ---------------- Perfil ----------------
            "perfil_obtener" => {
                let conn = self.conn.lock().unwrap();
                ok(Value::Object(obtener_perfil(&conn)?))
            }
            "perfil_guardar" => self.perfil_guardar(arg(0)),
            // ---------------- Pases particulares ----------------
            "pases_listar" => self.pases_listar(arg(0), arg(1)),
            "pases_registrar" => self.pases_registrar(arg(0)),
            "pases_eliminar" => self.pases_eliminar(arg(0)),
            "pases_editar" => self.pases_editar(arg(0), arg(1)),
            // ---------------- Pases oficiales ----------------
            "oficiales_listar" => self.oficiales_listar(arg(0), arg(1)),
            "oficiales_registrar" => self.oficiales_registrar(arg(0)),
            "oficiales_eliminar" => self.oficiales_eliminar(arg(0)),
            "oficiales_editar" => self.oficiales_editar(arg(0), arg(1)),
            // ---------------- Vacaciones ----------------
            "vacaciones_listar" => self.vacaciones_listar(arg(0)),
            "vacaciones_sugerir_fin_ordinario" => self.vacaciones_sugerir_fin_ordinario(arg(0), arg(1), arg(2)),
            "vacaciones_registrar_ordinario" => {
                self.vacaciones_registrar_ordinario(arg(0), arg(1), arg(2), arg(3))
            }
            "vacaciones_registrar_riesgo" => self.vacaciones_registrar_riesgo(arg(0), arg(1)),
            "vacaciones_registrar_extraordinario" => {
                self.vacaciones_registrar_extraordinario(arg(0), arg(1), arg(2), arg(3))
            }
            "vacaciones_eliminar_periodo" => self.vacaciones_eliminar_periodo(arg(0)),
            "dia_especial_solicitar" => self.dia_especial_solicitar(arg(0)),
            "dia_especial_quitar" => self.dia_especial_quitar(arg(0)),
            // ---------------- Festivos ----------------
            "festivos_listar" => self.festivos_listar(arg(0)),
            "festivos_agregar" => self.festivos_agregar(arg(0), arg(1)),
            "festivos_eliminar" => self.festivos_eliminar(arg(0)),
            // ---------------- Exportar ----------------
            "exportar_contar_pendientes_pases" => {
                self.exportar_contar_pendientes_pases(arg(0), arg(1), arg(2))
            }
            "exportar_contar_pendientes_vacaciones" => {
                self.exportar_contar_pendientes_vacaciones(arg(0), arg(1))
            }
            "exportar_pases" => self.exportar_pases(arg(0), arg(1), arg(2), arg(3)),
            "exportar_vacaciones" => self.exportar_vacaciones(arg(0), arg(1), arg(2), arg(3)),
            // ---------------- Respaldo ----------------
            "respaldo_generar" => self.respaldo_generar(),
            "respaldo_restaurar" => self.respaldo_restaurar(),
            "obtener_ruta_bd" => ok(json!(crate::rutas::db_path().to_string_lossy())),
            "registrar_error_js" => {
                let msg = texto(arg(0));
                diag::debug(&msg);
                telemetria::reportar(&format!("JS: {msg}"));
                ok_vacio()
            }
            otro => fail(format!("Método de API no encontrado: {otro}")),
        }
    }

    // ---------------- Meta ----------------
    fn actualizar_ahora(&self) -> R {
        if updater::hay_actualizacion_lista().is_none() {
            return fail("No hay ninguna actualización lista para instalar todavía.");
        }
        // Se pide cerrar la ventana en vez de salir directo: el evento de
        // cierre es el que muestra la transición y lanza la instalación.
        ventana::solicitar_cierre(&self.app);
        ok_vacio()
    }

    /// Botón "Buscar actualizaciones": a diferencia de la revisión automática
    /// de al abrir la app (silenciosa siempre), esta la pidió el usuario a
    /// propósito, así que sí necesita respuesta aunque no haya nada nuevo.
    fn revisar_actualizaciones_ahora(&self) -> R {
        if let Some((_, version)) = updater::hay_actualizacion_lista() {
            ventana::mostrar_dialogo_actualizacion(&self.app, &version);
            return ok_vacio();
        }
        let app_si = self.app.clone();
        let app_no = self.app.clone();
        updater::iniciar_revision_en_segundo_plano(
            Box::new(move |version| ventana::mostrar_dialogo_actualizacion(&app_si, &version)),
            Some(Box::new(move |motivo| {
                ventana::mostrar_resultado_revision_manual(&app_no, motivo.as_deref())
            })),
        );
        ok_vacio()
    }

    // ---------------- Perfil ----------------
    fn perfil_guardar(&self, datos: &Value) -> R {
        const OBLIGATORIOS: [&str; 8] = [
            "nombre", "no_empleado", "centro_trabajo", "area_direccion",
            "turno", "recurso", "hora_entrada", "hora_fin_turno",
        ];
        for campo in OBLIGATORIOS {
            if texto_t(get(datos, campo)).is_empty() {
                return fail(format!("Falta el campo '{campo}'."));
            }
        }
        let he = crate::reglas::parse_hora(&texto(get(datos, "hora_entrada")));
        let hf = crate::reglas::parse_hora(&texto(get(datos, "hora_fin_turno")));
        let (Some(he), Some(hf)) = (he, hf) else {
            return fail("El horario debe tener formato HH:MM.");
        };
        if hf <= he {
            return fail("La hora de fin de turno debe ser posterior a la hora de entrada.");
        }
        let dias_sel: Vec<String> = match get(datos, "dias_laborables") {
            Value::Array(a) => a.iter().map(texto).collect(),
            _ => vec![],
        };
        if dias_sel.is_empty() {
            return fail("Selecciona al menos un día laborable.");
        }

        let tipo_dia = Some(texto_t(get(datos, "tipo_dia_especial"))).filter(|s| !s.is_empty());
        let fecha_dia = Some(texto_t(get(datos, "fecha_dia_especial"))).filter(|s| !s.is_empty());
        if let (Some(_), Some(fd)) = (&tipo_dia, &fecha_dia) {
            let partes: Vec<&str> = fd.split('/').collect();
            let valida = partes.len() == 2
                && match (partes[0].trim().parse::<u32>(), partes[1].trim().parse::<u32>()) {
                    // 2000 es bisiesto: "29/02" es una fecha válida de cumpleaños.
                    (Ok(dia), Ok(mes)) => NaiveDate::from_ymd_opt(2000, mes, dia).is_some(),
                    _ => false,
                };
            if !valida {
                return fail("La fecha de día especial debe tener formato DD/MM válido.");
            }
        }

        let nivel = {
            let n = texto(get(datos, "nivel_riesgo"));
            if n.is_empty() { "Ninguno".to_string() } else { n }
        };
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE perfil SET nombre=?1, no_empleado=?2, centro_trabajo=?3, area_direccion=?4, turno=?5, \
             recurso=?6, hora_entrada=?7, hora_fin_turno=?8, dias_laborables=?9, nivel_riesgo=?10, \
             tipo_dia_especial=?11, fecha_dia_especial=?12, setup_completo=1 WHERE id=1",
            params![
                texto_t(get(datos, "nombre")),
                texto_t(get(datos, "no_empleado")),
                texto_t(get(datos, "centro_trabajo")),
                texto_t(get(datos, "area_direccion")),
                texto(get(datos, "turno")),
                texto(get(datos, "recurso")),
                texto(get(datos, "hora_entrada")),
                texto(get(datos, "hora_fin_turno")),
                dias_sel.join(","),
                nivel,
                tipo_dia,
                fecha_dia,
            ],
        )?;
        ok(Value::Object(obtener_perfil(&conn)?))
    }

    // ---------------- Pases particulares ----------------
    fn pases_listar(&self, anio: &Value, mes: &Value) -> R {
        let prefijo = format!("{:04}-{:02}", entero(anio)?, entero(mes)?);
        let conn = self.conn.lock().unwrap();
        let filas = consultar(
            &conn,
            "SELECT * FROM pases_particulares WHERE substr(fecha,1,7)=?1 ORDER BY fecha, hora_salida",
            [&prefijo],
        )?;
        let mut total_mes = 0;
        let mut pases = Vec::new();
        for f in &filas {
            let minutos = f["minutos"].as_i64().unwrap_or(0);
            total_mes += minutos;
            pases.push(json!({
                "id": f["id"], "fecha": f["fecha"], "hora_salida": f["hora_salida"],
                "regresa": f["regresa"].as_i64().unwrap_or(0) != 0,
                "hora_regreso": f["hora_regreso"],
                "minutos": minutos, "duracion_texto": formatear_duracion(minutos),
                "exportado": f["exportado"].as_i64().unwrap_or(0) != 0,
            }));
        }
        let restante = (MAX_MINUTOS_MES - total_mes).max(0);
        ok(json!({
            "pases": pases,
            "resumen": {
                "usado_min": total_mes, "restante_min": restante,
                "usado_texto": formatear_duracion(total_mes),
                "restante_texto": formatear_duracion(restante),
                "limite_dia_texto": formatear_duracion(MAX_MINUTOS_DIA),
                "limite_mes_texto": formatear_duracion(MAX_MINUTOS_MES),
            },
        }))
    }

    /// Validación y cálculo comunes a registrar y editar un pase.
    fn preparar_pase(
        &self,
        conn: &Connection,
        perfil: &Fila,
        datos: &Value,
        excluir_id: Option<i64>,
    ) -> Result<(String, String, bool, Option<String>, i64), E> {
        let fecha = texto(get(datos, "fecha"));
        let hora_salida = texto(get(datos, "hora_salida"));
        let regresa = verdad(get(datos, "regresa"));
        let hora_regreso = opt_texto(get(datos, "hora_regreso"));
        if fecha.is_empty() || hora_salida.is_empty() {
            return fail("Captura la fecha y la hora de salida.");
        }
        if regresa && hora_regreso.is_none() {
            return fail("Captura la hora de regreso, o marca que no regresa.");
        }
        let fin_turno = perfil.get("hora_fin_turno").and_then(|v| v.as_str()).unwrap_or("");
        let minutos = match calcular_minutos_pase(&hora_salida, regresa, hora_regreso.as_deref(), fin_turno) {
            Ok(m) => m,
            Err(msg) => return fail(msg),
        };
        if let Err(motivo) = validar_limite_pase(conn, &fecha, minutos, excluir_id)? {
            return fail(motivo);
        }
        Ok((fecha, hora_salida, regresa, hora_regreso, minutos))
    }

    fn pases_registrar(&self, datos: &Value) -> R {
        let conn = self.conn.lock().unwrap();
        let perfil = obtener_perfil(&conn)?;
        if perfil["setup_completo"].as_i64().unwrap_or(0) == 0 {
            return fail("Primero completa tu Perfil (horario) antes de registrar pases.");
        }
        let (fecha, salida, regresa, regreso, minutos) = self.preparar_pase(&conn, &perfil, datos, None)?;
        conn.execute(
            "INSERT INTO pases_particulares (fecha, hora_salida, regresa, hora_regreso, minutos) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![fecha, salida, regresa as i64, regreso, minutos],
        )?;
        ok(json!({"minutos": minutos, "duracion_texto": formatear_duracion(minutos)}))
    }

    fn pases_eliminar(&self, id_pase: &Value) -> R {
        let id = entero(id_pase)?;
        let conn = self.conn.lock().unwrap();
        if consultar_uno(&conn, "SELECT id FROM pases_particulares WHERE id=?1", [id])?.is_none() {
            return fail("El pase ya no existe.");
        }
        conn.execute("DELETE FROM pases_particulares WHERE id=?1", [id])?;
        ok_vacio()
    }

    fn pases_editar(&self, id_pase: &Value, datos: &Value) -> R {
        let id = entero(id_pase)?;
        let conn = self.conn.lock().unwrap();
        let perfil = obtener_perfil(&conn)?;
        if consultar_uno(&conn, "SELECT id FROM pases_particulares WHERE id=?1", [id])?.is_none() {
            return fail("El pase ya no existe.");
        }
        let (fecha, salida, regresa, regreso, minutos) = self.preparar_pase(&conn, &perfil, datos, Some(id))?;
        conn.execute(
            "UPDATE pases_particulares SET fecha=?1, hora_salida=?2, regresa=?3, hora_regreso=?4, minutos=?5 \
             WHERE id=?6",
            params![fecha, salida, regresa as i64, regreso, minutos, id],
        )?;
        ok(json!({"minutos": minutos, "duracion_texto": formatear_duracion(minutos)}))
    }

    // ---------------- Pases oficiales ----------------
    fn oficiales_listar(&self, anio: &Value, mes: &Value) -> R {
        let prefijo = format!("{:04}-{:02}", entero(anio)?, entero(mes)?);
        let conn = self.conn.lock().unwrap();
        let filas = consultar(
            &conn,
            "SELECT * FROM pases_oficiales WHERE substr(fecha,1,7)=?1 ORDER BY fecha",
            [&prefijo],
        )?;
        ok(Value::Array(
            filas.into_iter().map(|f| Value::Object(mapa_bool(f, "exportado"))).collect(),
        ))
    }

    fn oficial_completo(datos: &Value) -> bool {
        ["fecha", "asunto", "dependencia", "horario_comision"]
            .iter()
            .all(|c| !texto_t(get(datos, c)).is_empty())
    }

    fn oficiales_registrar(&self, datos: &Value) -> R {
        if !Self::oficial_completo(datos) {
            return fail("Completa fecha, asunto, dependencia y horario de comisión.");
        }
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO pases_oficiales (fecha, asunto, dependencia, horario_comision) VALUES (?1, ?2, ?3, ?4)",
            params![
                texto(get(datos, "fecha")),
                texto_t(get(datos, "asunto")),
                texto_t(get(datos, "dependencia")),
                texto_t(get(datos, "horario_comision")),
            ],
        )?;
        ok_vacio()
    }

    fn oficiales_eliminar(&self, id_oficial: &Value) -> R {
        let id = entero(id_oficial)?;
        let conn = self.conn.lock().unwrap();
        if consultar_uno(&conn, "SELECT id FROM pases_oficiales WHERE id=?1", [id])?.is_none() {
            return fail("La comisión ya no existe.");
        }
        conn.execute("DELETE FROM pases_oficiales WHERE id=?1", [id])?;
        ok_vacio()
    }

    fn oficiales_editar(&self, id_oficial: &Value, datos: &Value) -> R {
        let id = entero(id_oficial)?;
        let conn = self.conn.lock().unwrap();
        if consultar_uno(&conn, "SELECT id FROM pases_oficiales WHERE id=?1", [id])?.is_none() {
            return fail("La comisión ya no existe.");
        }
        if !Self::oficial_completo(datos) {
            return fail("Completa fecha, asunto, dependencia y horario de comisión.");
        }
        conn.execute(
            "UPDATE pases_oficiales SET fecha=?1, asunto=?2, dependencia=?3, horario_comision=?4 WHERE id=?5",
            params![
                texto(get(datos, "fecha")),
                texto_t(get(datos, "asunto")),
                texto_t(get(datos, "dependencia")),
                texto_t(get(datos, "horario_comision")),
                id,
            ],
        )?;
        ok_vacio()
    }

    // ---------------- Vacaciones ----------------
    fn festivos_para(&self, conn: &Connection, anio: i64) -> Result<HashSet<String>, E> {
        asegurar_festivos_para(conn, anio as i32)?;
        Ok(obtener_festivos(conn)?)
    }

    fn vacaciones_listar(&self, anio: &Value) -> R {
        let anio = entero(anio)?;
        let conn = self.conn.lock().unwrap();
        let filas = consultar(
            &conn,
            "SELECT * FROM periodos_vacacionales WHERE anio=?1 ORDER BY tipo, fecha_inicio",
            [anio],
        )?;
        let mut periodos: Map<String, Value> =
            ORDEN_TIPOS.iter().map(|t| (t.to_string(), Value::Array(vec![]))).collect();
        for f in filas {
            let tipo = f["tipo"].as_str().unwrap_or("").to_string();
            if let Value::Array(lista) = periodos.entry(tipo).or_insert_with(|| Value::Array(vec![])) {
                lista.push(Value::Object(mapa_bool(f, "exportado")));
            }
        }
        let registro_dia = consultar_uno(
            &conn,
            "SELECT * FROM dias_especiales_otorgados WHERE anio=?1",
            [anio],
        )?;
        let perfil = obtener_perfil(&conn)?;
        ok(json!({
            "periodos": periodos,
            "nivel_riesgo": perfil["nivel_riesgo"],
            "tipo_dia_especial": perfil["tipo_dia_especial"],
            "fecha_dia_especial": perfil["fecha_dia_especial"],
            "dia_especial": registro_dia.map(|r| Value::Object(mapa_bool(r, "aplico"))),
        }))
    }

    fn dias_usados_ordinario(conn: &Connection, anio: i64, tipo: &str) -> Result<i64, E> {
        Ok(conn.query_row(
            "SELECT COALESCE(SUM(dias_habiles), 0) FROM periodos_vacacionales WHERE anio=?1 AND tipo=?2",
            params![anio, tipo],
            |r| r.get(0),
        )?)
    }

    fn vacaciones_sugerir_fin_ordinario(&self, tipo: &Value, anio: &Value, fecha_inicio: &Value) -> R {
        let tipo = texto(tipo);
        if tipo != "primero" && tipo != "segundo" {
            return fail("Tipo de periodo inválido.");
        }
        let anio = entero(anio)?;
        let conn = self.conn.lock().unwrap();
        let restantes = DIAS_ORDINARIO - Self::dias_usados_ordinario(&conn, anio, &tipo)?;
        if restantes <= 0 {
            return fail(format!(
                "Ya se agotaron los {DIAS_ORDINARIO} días hábiles de este periodo en {anio}."
            ));
        }
        let inicio = fecha_iso(&texto(fecha_inicio))?;
        let festivos = self.festivos_para(&conn, anio)?;
        let fin = fecha_fin_por_dias_habiles(inicio, restantes, &festivos);
        ok(json!({"fecha_fin": fmt_fecha(fin), "dias_restantes": restantes}))
    }

    fn vacaciones_registrar_ordinario(
        &self,
        tipo: &Value,
        anio: &Value,
        fecha_inicio: &Value,
        fecha_fin: &Value,
    ) -> R {
        let tipo = texto(tipo);
        if tipo != "primero" && tipo != "segundo" {
            return fail("Tipo de periodo inválido.");
        }
        let anio = entero(anio)?;
        let inicio = fecha_iso(&texto(fecha_inicio))?;
        let fin = fecha_iso(&texto(fecha_fin))?;
        if fin < inicio {
            return fail("La fecha final debe ser igual o posterior a la fecha inicial.");
        }
        let conn = self.conn.lock().unwrap();
        let festivos = self.festivos_para(&conn, anio)?;
        let dias = dias_habiles(inicio, fin, &festivos);
        let previos = Self::dias_usados_ordinario(&conn, anio, &tipo)?;
        if previos + dias > DIAS_ORDINARIO {
            let restantes = DIAS_ORDINARIO - previos;
            return fail(format!(
                "Este fragmento ({dias} días hábiles) rebasa lo disponible: \
                 solo quedan {restantes} de los {DIAS_ORDINARIO} días hábiles de este periodo."
            ));
        }
        conn.execute(
            "INSERT INTO periodos_vacacionales (anio, tipo, fecha_inicio, fecha_fin, dias_habiles) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![anio, tipo, fmt_fecha(inicio), fmt_fecha(fin), dias],
        )?;
        ok(json!({
            "fecha_fin": fmt_fecha(fin), "dias_habiles": dias,
            "dias_restantes": DIAS_ORDINARIO - previos - dias,
        }))
    }

    fn vacaciones_registrar_riesgo(&self, anio: &Value, fecha_inicio: &Value) -> R {
        let anio = entero(anio)?;
        let conn = self.conn.lock().unwrap();
        let perfil = obtener_perfil(&conn)?;
        let nivel = perfil["nivel_riesgo"].as_str().unwrap_or("").to_string();
        let Some(tipo) = riesgo_a_tipo(&nivel) else {
            return fail("Configura tu nivel de riesgo en tu Perfil primero.");
        };
        if consultar_uno(
            &conn,
            "SELECT id FROM periodos_vacacionales WHERE anio=?1 AND tipo=?2",
            params![anio, tipo],
        )?
        .is_some()
        {
            return fail("Ya existe un periodo de riesgo registrado para este año.");
        }
        let dias_riesgo = dias_para_riesgo(&nivel).unwrap_or(0);
        let inicio = fecha_iso(&texto(fecha_inicio))?;
        let festivos = self.festivos_para(&conn, anio)?;
        let fin = fecha_fin_por_dias_habiles(inicio, dias_riesgo, &festivos);
        let dias = dias_habiles(inicio, fin, &festivos);
        conn.execute(
            "INSERT INTO periodos_vacacionales (anio, tipo, fecha_inicio, fecha_fin, dias_habiles) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![anio, tipo, fmt_fecha(inicio), fmt_fecha(fin), dias],
        )?;
        ok(json!({"fecha_fin": fmt_fecha(fin), "dias_habiles": dias}))
    }

    fn vacaciones_registrar_extraordinario(
        &self,
        anio: &Value,
        fecha_inicio: &Value,
        fecha_fin: &Value,
        motivo: &Value,
    ) -> R {
        let anio = entero(anio)?;
        let inicio = fecha_iso(&texto(fecha_inicio))?;
        let fin = fecha_iso(&texto(fecha_fin))?;
        if fin < inicio {
            return fail("La fecha final debe ser igual o posterior a la fecha inicial.");
        }
        let conn = self.conn.lock().unwrap();
        let festivos = self.festivos_para(&conn, anio)?;
        let dias = dias_habiles(inicio, fin, &festivos);
        conn.execute(
            "INSERT INTO periodos_vacacionales (anio, tipo, fecha_inicio, fecha_fin, dias_habiles, motivo) \
             VALUES (?1, 'extraordinario', ?2, ?3, ?4, ?5)",
            params![anio, fmt_fecha(inicio), fmt_fecha(fin), dias, texto_t(motivo)],
        )?;
        ok(json!({"dias_habiles": dias}))
    }

    fn vacaciones_eliminar_periodo(&self, id_periodo: &Value) -> R {
        let id = entero(id_periodo)?;
        let conn = self.conn.lock().unwrap();
        let Some(fila) = consultar_uno(&conn, "SELECT exportado FROM periodos_vacacionales WHERE id=?1", [id])?
        else {
            return fail("El periodo ya no existe.");
        };
        if fila["exportado"].as_i64().unwrap_or(0) != 0 {
            return fail("Este periodo ya fue exportado y no se puede eliminar.");
        }
        conn.execute("DELETE FROM periodos_vacacionales WHERE id=?1", [id])?;
        ok_vacio()
    }

    fn dia_especial_solicitar(&self, anio: &Value) -> R {
        let anio = entero(anio)?;
        let conn = self.conn.lock().unwrap();
        let perfil = obtener_perfil(&conn)?;
        let tipo = perfil["tipo_dia_especial"].as_str().unwrap_or("");
        let fecha_cfg = perfil["fecha_dia_especial"].as_str().unwrap_or("");
        if tipo.is_empty() || fecha_cfg.is_empty() {
            return fail("Configura tu día de cumpleaños/santoral en tu Perfil primero.");
        }
        if consultar_uno(&conn, "SELECT id FROM dias_especiales_otorgados WHERE anio=?1", [anio])?.is_some() {
            return fail("Ya hay una solicitud registrada para este año.");
        }
        let (dia, mes) = fecha_cfg
            .split_once('/')
            .ok_or_else(|| E::Interno(format!("fecha_dia_especial inválida: {fecha_cfg:?}")))?;
        let (dia, mes): (u32, u32) = (
            dia.trim().parse().map_err(|_| E::Interno("día inválido".into()))?,
            mes.trim().parse().map_err(|_| E::Interno("mes inválido".into()))?,
        );
        // 29/02 en un año no bisiesto: igual que en Python (ValueError), es un
        // error no previsto, no una validación con mensaje propio.
        let fecha = NaiveDate::from_ymd_opt(anio as i32, mes, dia)
            .ok_or_else(|| E::Interno(format!("day is out of range for month: {dia}/{mes}/{anio}")))?;
        let festivos = self.festivos_para(&conn, anio)?;
        let (aplica, motivo) = validar_dia_especial(fecha, &festivos);
        let fecha_txt = aplica.then(|| fmt_fecha(fecha));
        conn.execute(
            "INSERT INTO dias_especiales_otorgados (anio, fecha_otorgada, aplico) VALUES (?1, ?2, ?3)",
            params![anio, fecha_txt, aplica as i64],
        )?;
        ok(json!({"aplica": aplica, "motivo": motivo, "fecha": fecha_txt}))
    }

    fn dia_especial_quitar(&self, id_registro: &Value) -> R {
        let id = entero(id_registro)?;
        let conn = self.conn.lock().unwrap();
        let Some(fila) = consultar_uno(&conn, "SELECT exportado FROM dias_especiales_otorgados WHERE id=?1", [id])?
        else {
            return fail("El registro ya no existe.");
        };
        if fila["exportado"].as_i64().unwrap_or(0) != 0 {
            return fail("Esta solicitud ya fue exportada y no se puede quitar.");
        }
        conn.execute("DELETE FROM dias_especiales_otorgados WHERE id=?1", [id])?;
        ok_vacio()
    }

    // ---------------- Festivos ----------------
    fn festivos_listar(&self, anio: &Value) -> R {
        let anio = entero(anio)?;
        let conn = self.conn.lock().unwrap();
        asegurar_festivos_para(&conn, anio as i32)?;
        let filas = consultar(
            &conn,
            "SELECT * FROM festivos WHERE substr(fecha,1,4)=?1 ORDER BY fecha",
            [anio.to_string()],
        )?;
        ok(Value::Array(filas.into_iter().map(Value::Object).collect()))
    }

    fn festivos_agregar(&self, fecha: &Value, descripcion: &Value) -> R {
        let desc = texto_t(descripcion);
        if desc.is_empty() {
            return fail("Escribe una descripción para el festivo.");
        }
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO festivos (fecha, descripcion, origen) VALUES (?1, ?2, 'personalizado') \
             ON CONFLICT(fecha) DO UPDATE SET descripcion=excluded.descripcion",
            params![texto(fecha), desc],
        )?;
        ok_vacio()
    }

    fn festivos_eliminar(&self, fecha: &Value) -> R {
        let fecha = texto(fecha);
        let conn = self.conn.lock().unwrap();
        if let Some(f) = consultar_uno(&conn, "SELECT origen FROM festivos WHERE fecha=?1", [&fecha])? {
            if f["origen"].as_str() == Some("oficial") {
                return fail(
                    "Los festivos oficiales no se pueden eliminar (se agregarían de nuevo automáticamente).",
                );
            }
        }
        conn.execute("DELETE FROM festivos WHERE fecha=?1", [&fecha])?;
        ok_vacio()
    }

    // ---------------- Exportar ----------------
    fn exportar_contar_pendientes_pases(&self, inicio: &Value, fin: &Value, incluir: &Value) -> R {
        let clausula = sql_exportado(verdad(incluir));
        let (inicio, fin) = (texto(inicio), texto(fin));
        let conn = self.conn.lock().unwrap();
        let n_part = contar(
            &conn,
            &format!("SELECT COUNT(*) FROM pases_particulares WHERE fecha BETWEEN ?1 AND ?2 {clausula}"),
            [&inicio, &fin],
        )?;
        let n_ofic = contar(
            &conn,
            &format!("SELECT COUNT(*) FROM pases_oficiales WHERE fecha BETWEEN ?1 AND ?2 {clausula}"),
            [&inicio, &fin],
        )?;
        ok(json!({"total": n_part + n_ofic}))
    }

    fn exportar_contar_pendientes_vacaciones(&self, anio: &Value, incluir: &Value) -> R {
        let clausula = sql_exportado(verdad(incluir));
        let anio = entero(anio)?;
        let conn = self.conn.lock().unwrap();
        let n_periodos = contar(
            &conn,
            &format!("SELECT COUNT(*) FROM periodos_vacacionales WHERE anio=?1 {clausula}"),
            [anio],
        )?;
        let n_dia = contar(
            &conn,
            &format!("SELECT COUNT(*) FROM dias_especiales_otorgados WHERE anio=?1 {clausula}"),
            [anio],
        )?;
        ok(json!({"total": n_periodos + n_dia}))
    }

    /// Solo para pruebas automatizadas: si `CONTROL_PASES_DIR_PRUEBA` está
    /// definida, los diálogos de archivo se omiten y se usa esa carpeta (los
    /// diálogos nativos no se pueden automatizar sin simular el ratón real).
    fn dir_prueba() -> Option<std::path::PathBuf> {
        std::env::var_os("CONTROL_PASES_DIR_PRUEBA").map(std::path::PathBuf::from)
    }

    /// Diálogo "Guardar como" (reemplaza a QFileDialog.getSaveFileName).
    fn pedir_ruta_guardar(&self, titulo: &str, nombre: &str, filtro: &str, ext: &str) -> Option<std::path::PathBuf> {
        if let Some(dir) = Self::dir_prueba() {
            return Some(dir.join(nombre));
        }
        let mut dlg = self
            .app
            .dialog()
            .file()
            .set_title(titulo)
            .set_file_name(nombre)
            .add_filter(filtro, &[ext]);
        if let Some(w) = self.app.get_webview_window("main") {
            dlg = dlg.set_parent(&w);
        }
        dlg.blocking_save_file().and_then(|p| p.into_path().ok())
    }

    /// Escribe el PDF; la causa más común de fallo es que el archivo de
    /// destino ya esté abierto en otro programa (no un bug real).
    fn guardar_pdf(&self, ruta: &std::path::Path, bytes: Vec<u8>) -> Result<(), E> {
        std::fs::write(ruta, bytes).map_err(|_| {
            E::Falla(
                "No se pudo guardar el PDF: puede estar abierto en otro programa \
                 (ciérralo e intenta de nuevo) o la carpeta no tiene permiso de escritura."
                    .into(),
            )
        })
    }

    fn abrir_pdf(ruta: &std::path::Path) {
        if Self::dir_prueba().is_some() {
            return;
        }
        let _ = open::that(ruta);
    }

    fn exportar_pases(&self, inicio_v: &Value, fin_v: &Value, jefe: &Value, incluir: &Value) -> R {
        let jefe = texto_t(jefe);
        if jefe.is_empty() {
            return fail("Ingresa el nombre y firma del jefe inmediato.");
        }
        let (perfil, particulares, oficiales, inicio, fin) = {
            let conn = self.conn.lock().unwrap();
            let perfil = obtener_perfil(&conn)?;
            if perfil["setup_completo"].as_i64().unwrap_or(0) == 0 {
                return fail("Completa tu Perfil antes de exportar.");
            }
            let (Ok(inicio), Ok(fin)) = (
                NaiveDate::parse_from_str(&texto(inicio_v), "%Y-%m-%d"),
                NaiveDate::parse_from_str(&texto(fin_v), "%Y-%m-%d"),
            ) else {
                return fail("El rango de fechas no es válido.");
            };
            if fin < inicio {
                return fail("La fecha final debe ser igual o posterior a la fecha inicial.");
            }
            if (inicio.year(), inicio.month()) != (fin.year(), fin.month()) {
                return fail(
                    "El formato oficial es mensual: el rango debe caer dentro del mismo mes \
                     (por ejemplo, una quincena).",
                );
            }
            let clausula = sql_exportado(verdad(incluir));
            let rango = [texto(inicio_v), texto(fin_v)];
            let particulares = consultar(
                &conn,
                &format!(
                    "SELECT * FROM pases_particulares WHERE fecha BETWEEN ?1 AND ?2 {clausula} \
                     ORDER BY fecha, hora_salida"
                ),
                [&rango[0], &rango[1]],
            )?;
            let oficiales = consultar(
                &conn,
                &format!("SELECT * FROM pases_oficiales WHERE fecha BETWEEN ?1 AND ?2 {clausula} ORDER BY fecha"),
                [&rango[0], &rango[1]],
            )?;
            (perfil, particulares, oficiales, inicio, fin)
        };
        if particulares.is_empty() && oficiales.is_empty() {
            return fail("No hay pases pendientes por exportar en ese rango de fechas.");
        }
        let (anio, mes) = (inicio.year(), inicio.month());
        let no_empleado = perfil["no_empleado"].as_str().unwrap_or("");
        let nombre = format!(
            "Pases_{no_empleado}_{}-{}_{anio}.pdf",
            inicio.format("%d%m"),
            fin.format("%d%m")
        );
        let Some(ruta) = self.pedir_ruta_guardar("Guardar PDF de pases", &nombre, "Archivos PDF", "pdf") else {
            return ok(json!({"cancelado": true}));
        };

        let bytes = pdf::generar_pdf_pases(&perfil, &particulares, &oficiales, &jefe, mes, anio)
            .map_err(E::Interno)?;
        self.guardar_pdf(&ruta, bytes)?;

        let hoy = Local::now().date_naive().format("%Y-%m-%d").to_string();
        {
            let conn = self.conn.lock().unwrap();
            for p in particulares.iter().filter(|p| p["exportado"].as_i64().unwrap_or(0) == 0) {
                conn.execute(
                    "UPDATE pases_particulares SET exportado=1, fecha_exportado=?1 WHERE id=?2",
                    params![hoy, p["id"].as_i64()],
                )?;
            }
            for o in oficiales.iter().filter(|o| o["exportado"].as_i64().unwrap_or(0) == 0) {
                conn.execute(
                    "UPDATE pases_oficiales SET exportado=1, fecha_exportado=?1 WHERE id=?2",
                    params![hoy, o["id"].as_i64()],
                )?;
            }
        }
        Self::abrir_pdf(&ruta);
        ok(json!({"ruta": ruta.to_string_lossy()}))
    }

    /// A diferencia de exportar_pases() (que exporta todo un rango de fechas),
    /// aquí el usuario elige a mano cuáles periodos entran al PDF y si incluye
    /// o no la solicitud de día especial.
    fn exportar_vacaciones(&self, anio: &Value, jefe: &Value, ids_periodos: &Value, id_dia: &Value) -> R {
        let jefe = texto_t(jefe);
        if jefe.is_empty() {
            return fail("Ingresa el nombre y firma del jefe inmediato.");
        }
        let anio = entero(anio)?;
        let ids: Vec<i64> = match ids_periodos {
            Value::Array(a) => a.iter().map(entero).collect::<Result<_, _>>()?,
            _ => vec![],
        };
        let (perfil, filas, dia_especial) = {
            let conn = self.conn.lock().unwrap();
            let perfil = obtener_perfil(&conn)?;
            if perfil["setup_completo"].as_i64().unwrap_or(0) == 0 {
                return fail("Completa tu Perfil antes de exportar.");
            }
            if ids.is_empty() && !verdad(id_dia) {
                return fail("Selecciona al menos un periodo o el día especial para exportar.");
            }
            let mut filas = Vec::new();
            if !ids.is_empty() {
                let marcadores = vec!["?"; ids.len()].join(",");
                let sql = format!(
                    "SELECT * FROM periodos_vacacionales WHERE anio=? AND id IN ({marcadores}) \
                     ORDER BY tipo, fecha_inicio"
                );
                let parametros: Vec<i64> = std::iter::once(anio).chain(ids.iter().copied()).collect();
                filas = consultar(&conn, &sql, params_from_iter(parametros))?;
            }
            let dia_especial = if verdad(id_dia) {
                consultar_uno(
                    &conn,
                    "SELECT * FROM dias_especiales_otorgados WHERE anio=?1 AND id=?2",
                    params![anio, entero(id_dia)?],
                )?
            } else {
                None
            };
            (perfil, filas, dia_especial)
        };
        if filas.is_empty() && dia_especial.is_none() {
            return fail("Los periodos seleccionados ya no existen.");
        }
        let mut por_tipo: HashMap<String, Vec<Fila>> =
            ORDEN_TIPOS.iter().map(|t| (t.to_string(), vec![])).collect();
        for f in &filas {
            por_tipo.entry(f["tipo"].as_str().unwrap_or("").to_string()).or_default().push(f.clone());
        }

        let no_empleado = perfil["no_empleado"].as_str().unwrap_or("");
        let nombre = format!("Vacaciones_{no_empleado}_{anio}.pdf");
        let Some(ruta) = self.pedir_ruta_guardar("Guardar PDF de vacaciones", &nombre, "Archivos PDF", "pdf")
        else {
            return ok(json!({"cancelado": true}));
        };

        let bytes = pdf::generar_pdf_vacaciones(&perfil, &por_tipo, dia_especial.as_ref(), &jefe, anio as i32)
            .map_err(E::Interno)?;
        self.guardar_pdf(&ruta, bytes)?;

        {
            let conn = self.conn.lock().unwrap();
            for f in filas.iter().filter(|f| f["exportado"].as_i64().unwrap_or(0) == 0) {
                conn.execute(
                    "UPDATE periodos_vacacionales SET exportado=1 WHERE id=?1",
                    [f["id"].as_i64()],
                )?;
            }
            if let Some(d) = dia_especial.as_ref().filter(|d| d["exportado"].as_i64().unwrap_or(0) == 0) {
                conn.execute(
                    "UPDATE dias_especiales_otorgados SET exportado=1 WHERE id=?1",
                    [d["id"].as_i64()],
                )?;
            }
        }
        Self::abrir_pdf(&ruta);
        ok(json!({"ruta": ruta.to_string_lossy()}))
    }

    // ---------------- Respaldo ----------------
    fn respaldo_generar(&self) -> R {
        let nombre = format!("Respaldo_ControlPasesSESEQ_{}.db", Local::now().format("%Y%m%d_%H%M"));
        let Some(ruta) = self.pedir_ruta_guardar("Guardar respaldo", &nombre, "Base de datos SQLite", "db") else {
            return ok(json!({"cancelado": true}));
        };
        let mut destino = Connection::open(&ruta)?;
        {
            let conn = self.conn.lock().unwrap();
            let respaldo = rusqlite::backup::Backup::new(&conn, &mut destino)?;
            respaldo.run_to_completion(100, std::time::Duration::from_millis(0), None)?;
        }
        ok(json!({"ruta": ruta.to_string_lossy()}))
    }

    fn respaldo_restaurar(&self) -> R {
        let ruta_prueba = Self::dir_prueba().map(|d| d.join("restaurar.db"));
        let mut dlg = self
            .app
            .dialog()
            .file()
            .set_title("Restaurar respaldo")
            .add_filter("Base de datos SQLite", &["db"]);
        if let Some(w) = self.app.get_webview_window("main") {
            dlg = dlg.set_parent(&w);
        }
        let elegida = match ruta_prueba {
            Some(r) => r.exists().then_some(r),
            None => dlg.blocking_pick_file().and_then(|p| p.into_path().ok()),
        };
        let Some(ruta) = elegida else {
            return ok(json!({"cancelado": true}));
        };
        let invalido = || fail::<Value>("El archivo seleccionado no es un respaldo válido de esta aplicación.");
        let Ok(origen) = Connection::open(&ruta) else { return invalido() };
        let valido = origen
            .prepare("SELECT id FROM perfil LIMIT 1")
            .and_then(|mut st| {
                let mut filas = st.query([])?;
                filas.next()?;
                Ok(())
            })
            .is_ok();
        if !valido {
            return invalido();
        }
        let mut conn = self.conn.lock().unwrap();
        let respaldo = rusqlite::backup::Backup::new(&origen, &mut conn)?;
        respaldo.run_to_completion(100, std::time::Duration::from_millis(0), None)?;
        ok_vacio()
    }
}
