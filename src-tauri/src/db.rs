//! Acceso a la base de datos local SQLite. El esquema es idéntico al de la
//! versión Python: una base creada por aquella se abre tal cual con esta.
use rusqlite::types::ValueRef;
use rusqlite::{Connection, Params};
use serde_json::{Map, Value};

use crate::rutas::db_path;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS perfil (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    nombre TEXT NOT NULL DEFAULT '',
    no_empleado TEXT NOT NULL DEFAULT '',
    centro_trabajo TEXT NOT NULL DEFAULT '',
    area_direccion TEXT NOT NULL DEFAULT '',
    turno TEXT NOT NULL DEFAULT '',
    recurso TEXT NOT NULL DEFAULT '',
    hora_entrada TEXT NOT NULL DEFAULT '',
    hora_fin_turno TEXT NOT NULL DEFAULT '',
    dias_laborables TEXT NOT NULL DEFAULT 'LUN,MAR,MIE,JUE,VIE',
    nivel_riesgo TEXT NOT NULL DEFAULT 'Ninguno',
    tipo_dia_especial TEXT,
    fecha_dia_especial TEXT,
    setup_completo INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS pases_particulares (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    fecha TEXT NOT NULL,
    hora_salida TEXT NOT NULL,
    regresa INTEGER NOT NULL,
    hora_regreso TEXT,
    minutos INTEGER NOT NULL,
    exportado INTEGER NOT NULL DEFAULT 0,
    fecha_exportado TEXT
);

CREATE TABLE IF NOT EXISTS pases_oficiales (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    fecha TEXT NOT NULL,
    asunto TEXT NOT NULL,
    dependencia TEXT NOT NULL,
    horario_comision TEXT NOT NULL,
    exportado INTEGER NOT NULL DEFAULT 0,
    fecha_exportado TEXT
);

CREATE TABLE IF NOT EXISTS periodos_vacacionales (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    anio INTEGER NOT NULL,
    tipo TEXT NOT NULL,
    fecha_inicio TEXT NOT NULL,
    fecha_fin TEXT NOT NULL,
    dias_habiles INTEGER NOT NULL,
    motivo TEXT,
    exportado INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS dias_especiales_otorgados (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    anio INTEGER NOT NULL UNIQUE,
    fecha_otorgada TEXT,
    aplico INTEGER NOT NULL,
    exportado INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS festivos (
    fecha TEXT PRIMARY KEY,
    descripcion TEXT NOT NULL,
    origen TEXT NOT NULL DEFAULT 'oficial'
);
";

pub type Fila = Map<String, Value>;

pub fn abrir() -> rusqlite::Result<Connection> {
    let conn = Connection::open(db_path())?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;",
    )?;
    Ok(conn)
}

pub fn init_db(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;
    let existe: Option<i64> = conn
        .query_row("SELECT id FROM perfil WHERE id = 1", [], |r| r.get(0))
        .ok();
    if existe.is_none() {
        conn.execute("INSERT INTO perfil (id) VALUES (1)", [])?;
    }
    Ok(())
}

/// Equivalente a `dict(sqlite3.Row)`: todas las columnas, con su tipo SQLite
/// (enteros siguen siendo enteros, NULL es null).
pub fn fila_a_mapa(row: &rusqlite::Row<'_>) -> rusqlite::Result<Fila> {
    let stmt = row.as_ref();
    let mut m = Map::new();
    for i in 0..stmt.column_count() {
        let nombre = stmt.column_name(i)?.to_string();
        let v = match row.get_ref(i)? {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(n) => Value::from(n),
            ValueRef::Real(f) => Value::from(f),
            ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
            ValueRef::Blob(_) => Value::Null,
        };
        m.insert(nombre, v);
    }
    Ok(m)
}

pub fn consultar<P: Params>(conn: &Connection, sql: &str, params: P) -> rusqlite::Result<Vec<Fila>> {
    let mut st = conn.prepare(sql)?;
    let filas = st.query_map(params, |r| fila_a_mapa(r))?;
    filas.collect()
}

pub fn consultar_uno<P: Params>(conn: &Connection, sql: &str, params: P) -> rusqlite::Result<Option<Fila>> {
    Ok(consultar(conn, sql, params)?.into_iter().next())
}

pub fn contar<P: Params>(conn: &Connection, sql: &str, params: P) -> rusqlite::Result<i64> {
    conn.query_row(sql, params, |r| r.get(0))
}

pub fn obtener_perfil(conn: &Connection) -> rusqlite::Result<Fila> {
    Ok(consultar_uno(conn, "SELECT * FROM perfil WHERE id = 1", [])?.unwrap_or_default())
}
