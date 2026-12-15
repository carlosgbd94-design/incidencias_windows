//! Generación de los PDF oficiales (Pases U400-DRHSRL-P18-F02 y Vacaciones
//! U400-DRHSRL-P18-F03). Puerto de app/pdf_export.py.
//!
//! El layout (tamaño A4, márgenes, columnas, alto de fila, tamaño y posición
//! del logo) fue medido punto por punto sobre los PDF oficiales originales
//! para que la plantilla quede calcada 1 a 1 -- el código solo debe llenarla
//! con los datos capturados, nunca alterar su estructura ni agregar
//! líneas/divisiones que el original no tiene. Las tablas de pases y
//! comisiones oficiales siempre pintan como mínimo los renglones que trae el
//! formato en blanco (4 particulares, 5 oficiales) y solo crecen más allá de
//! eso si hay más datos capturados. TODAS las constantes numéricas son las
//! mismas que en la versión Python; no modificar sin re-medir.
mod lienzo;
mod metricas;
mod parrafo;
mod tabla;

use std::collections::HashMap;

use crate::db::Fila;
use crate::reglas::{formatear_duracion, ordinal_es, ORDEN_TIPOS};

use lienzo::{Imagen, Lienzo, PAGE_H, PAGE_W};
use parrafo::{esc, Alinea, Estilo, Parrafo};
use tabla::{dibujar_tabla, EstiloTabla};

static LOGO_PNG: &[u8] = include_bytes!("../../../assets/logo_seseq.png");

const MESES_ES: [&str; 13] = [
    "", "Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio",
    "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre",
];

const MARGEN_IZQ: f64 = 28.2;
const MARGEN_DER: f64 = 572.6;

const MIN_FILAS_PARTICULARES: usize = 4;
const MIN_FILAS_OFICIALES: usize = 5;

/// Convierte una coordenada medida desde arriba de la página (como se mide
/// en el PDF original) a la coordenada Y de PDF (origen abajo).
#[allow(non_snake_case)]
fn Y(y_desde_arriba: f64) -> f64 {
    PAGE_H - y_desde_arriba
}

fn mayus(texto: &str) -> String {
    texto.to_uppercase()
}

// Tamaños de fuente medidos directamente del texto real del PDF oficial; no
// son los mismos entre Pases y Vacaciones para cada rol (ver los _VAC).
const CELDA: Estilo = Estilo::new(false, 8.0, 9.5, Alinea::Izq);
// Solo para el nombre/firma del jefe: esa columna centra el texto.
const CELDA_CENTRADA: Estilo = Estilo::new(false, 8.0, 9.5, Alinea::Centro);
const CELDA_B: Estilo = Estilo::new(true, 8.0, 9.5, Alinea::Izq);
const CELDA_B_VAC: Estilo = Estilo::new(true, 9.0, 10.6, Alinea::Centro);
const ENCAB: Estilo = Estilo::new(true, 8.0, 9.4, Alinea::Centro);
const PERFIL: Estilo = Estilo::new(false, 10.0, 11.8, Alinea::Izq);
const NOTA: Estilo = Estilo::new(false, 7.0, 8.8, Alinea::Izq);
const NOTA_VAC: Estilo = Estilo::new(false, 8.0, 10.0, Alinea::Izq);
const TITULO_PDF: Estilo = Estilo::new(true, 10.0, 12.0, Alinea::Der);

fn p(marcado: &str, estilo: Estilo) -> Parrafo {
    Parrafo::nuevo(marcado, estilo)
}

fn fecha_es(fecha_iso: &str) -> String {
    let mut partes = fecha_iso.splitn(3, '-');
    let (anio, mes, dia) = (
        partes.next().unwrap_or(""),
        partes.next().unwrap_or(""),
        partes.next().unwrap_or(""),
    );
    format!("{dia}/{mes}/{anio}")
}

fn txt<'a>(f: &'a Fila, k: &str) -> &'a str {
    f.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

fn entero(f: &Fila, k: &str) -> i64 {
    f.get(k).and_then(|v| v.as_i64()).unwrap_or(0)
}

/// Título y folio arriba a la derecha; logo con el tamaño y posición reales
/// medidos del PDF oficial.
fn dibujar_encabezado(c: &mut Lienzo, titulo: &str, folio: &str, logo_x: f64, logo_w: f64, logo_h: f64) {
    c.draw_image(logo_x, Y(14.2 + logo_h), logo_w, logo_h);

    let ancho_bloque = MARGEN_DER - 220.0;
    let mut p_titulo = p(&esc(titulo), TITULO_PDF);
    let (_, h) = p_titulo.wrap_on(ancho_bloque);
    p_titulo.draw_on(c, MARGEN_DER - ancho_bloque, Y(14.0) - h);

    let mut p_folio = p(&esc(folio), TITULO_PDF);
    let (_, h2) = p_folio.wrap_on(ancho_bloque);
    p_folio.draw_on(c, MARGEN_DER - ancho_bloque, Y(8.0) - h - h2 - 6.6);
}

fn campo(etiqueta: &str, valor: &str) -> Parrafo {
    p(&format!("<b>{}</b> {}", esc(etiqueta), esc(&mayus(valor))), PERFIL)
}

fn horario_texto(perfil: &Fila) -> String {
    let dias: Vec<&str> = txt(perfil, "dias_laborables").split(',').collect();
    let rango = if dias.len() >= 2 {
        format!("{} A {}", dias[0], dias[dias.len() - 1])
    } else {
        dias.first().copied().unwrap_or("").to_string()
    };
    format!("{rango} {}-{}", txt(perfil, "hora_entrada"), txt(perfil, "hora_fin_turno"))
}

/// Caja de datos del trabajador: 5 filas separadas por líneas horizontales a
/// todo lo ancho (la última va en blanco -- así es el formato oficial). El
/// original NO tiene ninguna línea vertical divisoria dentro de la caja;
/// `x_col_der` es la posición horizontal (medida del original) donde arranca
/// el texto de la columna derecha.
#[allow(clippy::too_many_arguments)]
fn dibujar_caja_perfil(
    c: &mut Lienzo,
    perfil: &Fila,
    etiqueta_no: &str,
    x0: f64,
    x1: f64,
    y0_arriba: f64,
    y1_arriba: f64,
    x_col_der: f64,
) {
    let alto_r1 = 25.4;
    let alto_rn = 12.7; // filas 2-5, todas iguales
    let y_r1_bottom = y0_arriba + alto_r1;
    let y_r2_bottom = y_r1_bottom + alto_rn;
    let y_r3_bottom = y_r2_bottom + alto_rn;
    let y_r4_bottom = y_r3_bottom + alto_rn;
    let col_der_x = x_col_der;

    c.set_line_width(0.75);
    c.rect(x0, Y(y1_arriba), x1 - x0, y1_arriba - y0_arriba);
    for y in [y_r1_bottom, y_r2_bottom, y_r3_bottom, y_r4_bottom] {
        c.line(x0, Y(y), x1, Y(y));
    }

    let pad = 5.0;

    // Fila 1 (Nombre / No. Empleado): el valor NO arranca justo después de la
    // etiqueta sino en una columna fija medida del PDF de referencia real, y
    // se asienta 5.8 más abajo que las demás filas.
    let alto_r1 = y_r1_bottom - y0_arriba;
    let fila_fija = |c: &mut Lienzo, etiqueta: &str, valor: &str, x_etiqueta: f64, x_valor: f64| {
        let mut et = p(&format!("<b>{}</b>", esc(etiqueta)), PERFIL);
        let (_, h) = et.wrap_on(x1 - x_etiqueta);
        et.draw_on(c, x_etiqueta, Y(y_r1_bottom) + (alto_r1 - h) / 2.0 - 5.8);
        let mut val = p(&esc(&mayus(valor)), PERFIL);
        let ancho_val = (if x_etiqueta == x0 { col_der_x } else { x1 }) - x_valor - pad;
        let (_, h2) = val.wrap_on(ancho_val);
        val.draw_on(c, x_valor, Y(y_r1_bottom) + (alto_r1 - h2) / 2.0 - 5.8);
    };
    fila_fija(c, "Nombre:", txt(perfil, "nombre"), x0 + pad, x0 + 68.2);
    fila_fija(c, &format!("{etiqueta_no}:"), txt(perfil, "no_empleado"), col_der_x + pad, col_der_x + 72.1);

    let turno_horario = p(
        &format!(
            "<b>Turno:</b> {}    <b>Horario:</b> {}",
            esc(&mayus(txt(perfil, "turno"))),
            esc(&horario_texto(perfil))
        ),
        PERFIL,
    );
    let filas: Vec<(f64, f64, Parrafo, Option<Parrafo>)> = vec![
        (y_r1_bottom, y_r2_bottom, campo("Centro de trabajo:", txt(perfil, "centro_trabajo")), None),
        (
            y_r2_bottom,
            y_r3_bottom,
            campo("Área y Dirección a la que pertenece:", txt(perfil, "area_direccion")),
            None,
        ),
        (y_r3_bottom, y_r4_bottom, turno_horario, Some(campo("Recurso:", txt(perfil, "recurso")))),
        // Fila 5: en blanco a propósito, tal como el formato oficial.
    ];
    for (y_top, y_bot, mut izq, der) in filas {
        let alto_fila = y_bot - y_top;
        match der {
            Some(mut der) => {
                let (_, h) = izq.wrap_on(col_der_x - x0 - 2.0 * pad);
                izq.draw_on(c, x0 + pad, Y(y_bot) + (alto_fila - h) / 2.0);
                let (_, h2) = der.wrap_on(x1 - col_der_x - 2.0 * pad);
                der.draw_on(c, col_der_x + pad, Y(y_bot) + (alto_fila - h2) / 2.0);
            }
            None => {
                let (_, h) = izq.wrap_on(x1 - x0 - 2.0 * pad);
                izq.draw_on(c, x0 + pad, Y(y_bot) + (alto_fila - h) / 2.0);
            }
        }
    }
}

fn titulo_seccion(c: &mut Lienzo, texto: &str, y_arriba: f64) {
    c.set_font(true, 10.0);
    c.draw_centred_string(PAGE_W / 2.0, Y(y_arriba), texto);
}

/// Alto de fila que garantiza que todas sus celdas quepan sin desbordar el
/// renglón; un nombre de jefe largo hace crecer la fila en vez de salirse.
fn altura_fila(fila: &mut [Parrafo], anchos: &[f64], alto_min: f64) -> f64 {
    let pad = 6.0;
    let mut alto = alto_min;
    for (celda, ancho) in fila.iter_mut().zip(anchos) {
        let (_, h) = celda.wrap_on(ancho - pad);
        alto = alto.max(h + pad);
    }
    alto
}

// ---------------------------------------------------------------------------
// PASES DE SALIDA (U400-DRHSRL-P18-F02)
// ---------------------------------------------------------------------------

// Anchos de columna medidos directamente del PDF oficial. COLS_PARTICULARES
// suma 544.4 (llega hasta MARGEN_DER), pero la tabla de Oficiales NO llega
// hasta MARGEN_DER en el original -- su borde derecho real está en x=567.2.
const COLS_PARTICULARES: [f64; 7] = [43.6, 54.4, 108.9, 54.4, 87.1, 98.0, 98.0];
const COLS_OFICIALES: [f64; 6] = [54.5, 81.6, 70.8, 70.8, 125.2, 136.1];

const LOGO_PASES: (f64, f64, f64) = (31.0, 106.1, 32.1);
const LOGO_VACACIONES: (f64, f64, f64) = (36.7, 103.8, 31.4);

/// El texto 'Regresa: SI ( ) No ( )' / 'Hora de salida:' / 'Hora de regreso:'
/// es parte fija del formato impreso: se muestra siempre, con o sin datos.
fn detalle_pase(pase: Option<&Fila>) -> String {
    match pase {
        None => "Regresa: SI ( &nbsp; ) No ( &nbsp; )<br/>Hora de salida:<br/>Hora de regreso:".into(),
        Some(pase) => {
            let regresa = entero(pase, "regresa") != 0;
            let (si, no) = if regresa { ("X", "&nbsp;") } else { ("&nbsp;", "X") };
            format!(
                "Regresa: SI ( {si} ) No ( {no} )<br/>Hora de salida: {}<br/>Hora de regreso: {}",
                esc(txt(pase, "hora_salida")),
                esc(txt(pase, "hora_regreso"))
            )
        }
    }
}

fn nueva_pagina() -> Result<(Lienzo, Imagen), String> {
    Ok((Lienzo::nuevo(), Imagen::desde_png(LOGO_PNG)?))
}

pub fn generar_pdf_pases(
    perfil: &Fila,
    particulares: &[Fila],
    oficiales: &[Fila],
    jefe_nombre: &str,
    _mes: u32,
    _anio: i32,
) -> Result<Vec<u8>, String> {
    let (mut c, logo) = nueva_pagina()?;
    // A diferencia de "asunto"/"dependencia" (que sí van en mayúsculas en el
    // formato oficial), el nombre del jefe se imprime tal cual se capturó.
    let jefe = esc(jefe_nombre);

    dibujar_encabezado(
        &mut c,
        "Control Mensual de Pases de Salida Particulares y Oficiales",
        "U400-DRHSRL-P18-F02",
        LOGO_PASES.0,
        LOGO_PASES.1,
        LOGO_PASES.2,
    );
    dibujar_caja_perfil(&mut c, perfil, "No. Empleado", MARGEN_IZQ, MARGEN_DER, 61.3, 137.3, 410.0);

    titulo_seccion(&mut c, "Particulares", 158.0);

    let mut filas: Vec<Vec<Parrafo>> = vec![vec![
        p("<b>Pase</b>", ENCAB),
        p("<b>Fecha<br/>Día/Mes<br/>/Año</b>", ENCAB),
        p("", ENCAB),
        p("<b>Tiempo<br/>utilizado</b>", ENCAB),
        p("<b>Firma del Trabajador</b>", ENCAB),
        p("<b>Autorización Nombre y<br/>Firma Jefe Inmediato</b>", ENCAB),
        p("<b>Firma y Fecha de<br/>recibido (RRHUA)</b>", ENCAB),
    ]];
    let mut alturas = vec![30.0];
    let mut ordenados: Vec<&Fila> = particulares.iter().collect();
    ordenados.sort_by(|a, b| (txt(a, "fecha"), txt(a, "hora_salida")).cmp(&(txt(b, "fecha"), txt(b, "hora_salida"))));
    let n_filas = MIN_FILAS_PARTICULARES.max(ordenados.len());
    for i in 0..n_filas {
        let pase = ordenados.get(i).copied();
        let mut fila = vec![
            // Ordinal ("Primero"/"Segundo"/...), no el número.
            p(&esc(&ordinal_es(i + 1)), CELDA_B),
            p(&pase.map(|x| esc(&fecha_es(txt(x, "fecha")))).unwrap_or_default(), CELDA),
            p(&detalle_pase(pase), CELDA),
            p(&pase.map(|x| esc(&formatear_duracion(entero(x, "minutos")))).unwrap_or_default(), CELDA),
            p("", CELDA),
            p(if pase.is_some() { &jefe } else { "" }, CELDA_CENTRADA),
            p("", CELDA),
        ];
        alturas.push(altura_fila(&mut fila, &COLS_PARTICULARES, 30.0));
        filas.push(fila);
    }

    // Columna "Autorización Nombre y Firma Jefe Inmediato" (índice 5): centrada
    // verticalmente (a diferencia de las demás celdas, alineadas arriba).
    let estilo_part = EstiloTabla { centrar_vertical: vec![(5, 1)], ..Default::default() };
    let mut y_fin = dibujar_tabla(&mut c, &mut filas, &COLS_PARTICULARES, &alturas, MARGEN_IZQ, 171.6, &estilo_part);

    let mut nota = p(
        "-Aplica: Personal de Base Federal, Estatal, Regularizado y Formalizado. Art. 92 fracciones I, III de las C.G.T.",
        NOTA,
    );
    let (_, h) = nota.wrap_on(MARGEN_DER - MARGEN_IZQ);
    nota.draw_on(&mut c, 22.7, Y(y_fin) - h - 15.3);
    y_fin += h + 11.8;

    titulo_seccion(&mut c, "Oficiales", y_fin + 26.0);

    let mut filas_of: Vec<Vec<Parrafo>> = vec![vec![
        p("<b>Fecha<br/>Día/Mes<br/>/Año</b>", ENCAB),
        p("<b>Asunto</b>", ENCAB),
        p("<b>Dependencia<br/>a la que asiste</b>", ENCAB),
        p("<b>Horario<br/>de comisión</b>", ENCAB),
        p("<b>Nombre y firma de<br/>autorización</b>", ENCAB),
        p("<b>Sello de Permanencia</b>", ENCAB),
    ]];
    let mut alturas_of = vec![38.0];
    let mut of_ordenados: Vec<&Fila> = oficiales.iter().collect();
    of_ordenados.sort_by(|a, b| txt(a, "fecha").cmp(txt(b, "fecha")));
    let n_filas_of = MIN_FILAS_OFICIALES.max(of_ordenados.len());
    for i in 0..n_filas_of {
        let of = of_ordenados.get(i).copied();
        let mut fila = vec![
            p(&of.map(|x| esc(&fecha_es(txt(x, "fecha")))).unwrap_or_default(), CELDA),
            p(&of.map(|x| esc(&mayus(txt(x, "asunto")))).unwrap_or_default(), CELDA),
            p(&of.map(|x| esc(&mayus(txt(x, "dependencia")))).unwrap_or_default(), CELDA),
            p(&of.map(|x| esc(txt(x, "horario_comision"))).unwrap_or_default(), CELDA),
            p(if of.is_some() { &jefe } else { "" }, CELDA_CENTRADA),
            p("", CELDA),
        ];
        alturas_of.push(altura_fila(&mut fila, &COLS_OFICIALES, 50.0));
        filas_of.push(fila);
    }
    let estilo_of = EstiloTabla { centrar_vertical: vec![(4, 1)], ..Default::default() };
    dibujar_tabla(&mut c, &mut filas_of, &COLS_OFICIALES, &alturas_of, MARGEN_IZQ, y_fin + 42.0, &estilo_of);

    c.set_font(false, 10.0);
    // La línea va ARRIBA del texto, con margen suficiente para no cruzarlo.
    c.line(207.9, Y(712.4), 389.3, Y(712.4));
    c.draw_centred_string(PAGE_W / 2.0, Y(731.1), "Firma del Trabajador");
    c.set_font(false, 7.0);
    // "Actulización" (sin la segunda "a") es el texto real del formato
    // oficial, no un error de este código: se conserva para que la réplica
    // sea 1:1. El ancho de bloque (561.5) también se midió del original.
    c.draw_right_string(561.5, Y(765.7), "Actulización, julio 2019");

    Ok(c.guardar(Some(&logo)))
}

// ---------------------------------------------------------------------------
// VACACIONES / CUMPLEAÑOS O SANTORAL (U400-DRHSRL-P18-F03)
// ---------------------------------------------------------------------------

fn tipo_etiqueta(tipo: &str) -> &'static str {
    match tipo {
        "primero" => "Primero (ordinario)",
        "segundo" => "Segundo (ordinario)",
        "riesgo_alto" => "Alto Riesgo (12 días)",
        "riesgo_mediano" => "Mediano Riesgo (8 días)",
        "riesgo_bajo" => "Bajo Riesgo (5 días)",
        "extraordinario" => "Extraordinarias",
        _ => "",
    }
}

// Esta tabla tampoco arranca en MARGEN_IZQ ni llega a MARGEN_DER en el
// original: su borde real va de x=33.9 a x=561.6 (suma 527.7).
const MARGEN_IZQ_TABLA_VAC: f64 = 33.9;
const COLS_VACACIONES: [f64; 4] = [110.8, 158.3, 153.1, 105.5];

// Posiciones X de la tabla de "Fecha que corresponde/solicita": el original
// divide la fecha en dos casillas chicas (Día, Mes).
const DIA_ESP_LABEL_X: (f64, f64) = (87.2, 247.1);
const DIA_ESP_DIA_X: (f64, f64) = (247.1, 273.8);
const DIA_ESP_MES_X: (f64, f64) = (284.4, 311.1);
const DIA_ESP_AUT_X: (f64, f64) = (321.7, 513.6);

/// Si el texto es 'DD/MM' (o 'DD/MM/AAAA'), devuelve (día, mes) para las
/// casillas separadas del formato; si no (ej. 'No aplica este año'), `None`.
fn valor_dia_mes(texto: &str) -> Option<(String, String)> {
    let partes: Vec<&str> = texto.split('/').collect();
    let es_num = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if partes.len() >= 2 && es_num(partes[0].trim()) && es_num(partes[1].trim()) {
        Some((partes[0].trim().to_string(), partes[1].trim().to_string()))
    } else {
        None
    }
}

/// Una fila del bloque 'Fecha que corresponde/solicita': celda de etiqueta,
/// casillas separadas de Día y Mes (con su leyenda debajo) y celda de
/// autorización/firma.
fn dibujar_fila_dia_especial(
    c: &mut Lienzo,
    etiqueta: &str,
    valor_texto: &str,
    lineas_autoriza: &[&str],
    y0_arriba: f64,
    alto_valor: f64,
    alto_caption: f64,
) {
    let y1_split = y0_arriba + alto_valor;
    let y1 = y1_split + alto_caption;
    let (lx0, lx1) = DIA_ESP_LABEL_X;
    let (dx0, dx1) = DIA_ESP_DIA_X;
    let (mx0, mx1) = DIA_ESP_MES_X;
    let (ax0, ax1) = DIA_ESP_AUT_X;

    c.set_line_width(0.75);
    c.rect(lx0, Y(y1), lx1 - lx0, y1 - y0_arriba);
    let mut et = p(&format!("<b>{}</b>", esc(etiqueta)), CELDA_B);
    let (_, h) = et.wrap_on(lx1 - lx0 - 8.0);
    et.draw_on(c, lx0 + 4.0, Y(y1) + (y1 - y0_arriba - h) / 2.0);

    c.rect(dx0, Y(y1), dx1 - dx0, y1 - y0_arriba);
    c.line(dx0, Y(y1_split), dx1, Y(y1_split));
    c.rect(mx0, Y(y1), mx1 - mx0, y1 - y0_arriba);
    c.line(mx0, Y(y1_split), mx1, Y(y1_split));

    if let Some((dia, mes)) = valor_dia_mes(valor_texto) {
        c.set_font(false, 10.0);
        // El texto debe quedar DENTRO de la casilla de arriba (restando a
        // y1_split), si no cae encimado con la línea divisoria.
        c.draw_centred_string((dx0 + dx1) / 2.0, Y(y1_split - 5.2), &dia);
        c.draw_centred_string((mx0 + mx1) / 2.0, Y(y1_split - 5.2), &mes);
    } else if !valor_texto.is_empty() {
        c.set_font(false, 7.5);
        c.draw_centred_string((dx0 + mx1) / 2.0, Y(y1_split - 5.2), valor_texto);
    }
    // La leyenda "Día"/"Mes" va DENTRO de la casilla, en la submitad que
    // alto_caption le reserva debajo de la línea divisoria.
    c.set_font(false, 8.0);
    let y_caption = y1_split + alto_caption / 2.0 + 3.0;
    c.draw_centred_string((dx0 + dx1) / 2.0, Y(y_caption), "Día");
    c.draw_centred_string((mx0 + mx1) / 2.0, Y(y_caption), "Mes");

    c.rect(ax0, Y(y1), ax1 - ax0, y1 - y0_arriba);
    let marcado = lineas_autoriza.join("<br/>");
    let mut aut = p(&marcado, CELDA);
    let (_, h) = aut.wrap_on(ax1 - ax0 - 8.0);
    aut.draw_on(c, ax0 + 4.0, Y(y1) + (y1 - y0_arriba - h) / 2.0);
}

pub fn generar_pdf_vacaciones(
    perfil: &Fila,
    periodos_por_tipo: &HashMap<String, Vec<Fila>>,
    dia_especial: Option<&Fila>,
    jefe_nombre: &str,
    anio: i32,
) -> Result<Vec<u8>, String> {
    let (mut c, logo) = nueva_pagina()?;
    let jefe = esc(jefe_nombre);

    dibujar_encabezado(
        &mut c,
        "Control Anual de Períodos Vacacionales, Cumpleaños o Santoral",
        "U400-DRHSRL-P18-F03",
        LOGO_VACACIONES.0,
        LOGO_VACACIONES.1,
        LOGO_VACACIONES.2,
    );
    dibujar_caja_perfil(&mut c, perfil, "Trabajador", MARGEN_IZQ, 567.2, 60.6, 136.7, 404.0);

    titulo_seccion(&mut c, "Períodos Vacacionales", 152.6);

    let mut filas: Vec<Vec<Parrafo>> = vec![vec![
        p(&format!("<b>Año: {anio}</b>"), ENCAB),
        p("<b>Período</b>", ENCAB),
        p("<b>Autorización Jefe Inmediato:<br/>Nombre y Firma</b>", ENCAB),
        p("<b>Firma y Fecha de<br/>recibido (RRHUA)</b>", ENCAB),
    ]];
    // El original tiene un pequeño salto en blanco entre el grupo de
    // ordinarios y el de riesgos, y entre el de riesgos y el de
    // extraordinarias. Como cada fila usa VALIGN=TOP, el salto se logra
    // sumando ese extra a la ÚLTIMA fila del grupo ANTERIOR.
    let mut alturas = vec![21.3];
    let inicio_grupo = ["riesgo_alto", "extraordinario"];
    for (i, tipo) in ORDEN_TIPOS.iter().enumerate() {
        let periodos: &[Fila] = periodos_por_tipo.get(*tipo).map(|v| v.as_slice()).unwrap_or(&[]);
        let siguiente = ORDEN_TIPOS.get(i + 1);
        let extra_al_final = if siguiente.is_some_and(|s| inicio_grupo.contains(s)) { 4.0 } else { 0.0 };
        let etiqueta = format!("<b>{}</b>", esc(tipo_etiqueta(tipo)));
        if periodos.is_empty() {
            filas.push(vec![
                p(&etiqueta, CELDA_B_VAC),
                p("Del ___/___/___ al ___/___/___", CELDA),
                p("", CELDA),
                p("", CELDA),
            ]);
            alturas.push(30.0 + extra_al_final);
        } else {
            for (j, per) in periodos.iter().enumerate() {
                let motivo = txt(per, "motivo");
                let extra = if motivo.is_empty() { String::new() } else { format!("<br/>Motivo: {}", esc(motivo)) };
                let mut fila = vec![
                    p(&etiqueta, CELDA_B_VAC),
                    p(
                        &format!(
                            "Del {} al {} ({} días hábiles){extra}",
                            esc(&fecha_es(txt(per, "fecha_inicio"))),
                            esc(&fecha_es(txt(per, "fecha_fin"))),
                            entero(per, "dias_habiles"),
                        ),
                        CELDA,
                    ),
                    p(&jefe, CELDA_CENTRADA),
                    p("", CELDA),
                ];
                let es_ultimo = j == periodos.len() - 1;
                let alto_min = 30.0 + if es_ultimo { extra_al_final } else { 0.0 };
                alturas.push(altura_fila(&mut fila, &COLS_VACACIONES, alto_min));
                filas.push(fila);
            }
        }
    }

    // Columna 1 (período) en las filas de datos tiene más margen izquierdo que
    // el resto de las tablas (medido del original). Columna 2 (jefe), igual
    // que en las tablas de Pases: centrada verticalmente.
    let estilo = EstiloTabla {
        centrar_vertical: vec![(2, 1)],
        relleno_izq: vec![(1, 1, 10.7)],
    };
    let y_fin = dibujar_tabla(&mut c, &mut filas, &COLS_VACACIONES, &alturas, MARGEN_IZQ_TABLA_VAC, 166.4, &estilo);

    // Texto exacto del formato oficial (asteriscos y puntuación incluidos).
    let notas = [
        "<b>*Ordinarias:</b>  Art. 144, 145 CGT En ningún caso, podrán acumularse entre sí cualquiera de los \
         períodos vacacionales enunciados ni tampoco podrán disfrutarse de manera continua en períodos \
         inmediatos a cualquier tipo de licencias o días económicos.",
        "<b>*Alto, mediano y bajo riesgo:</b>  Art. 140, 130 fracción XX de las CGT, y la fracción II de la \
         sección segunda del manual para prevenir y disminuir riesgos de trabajo e indicar el otorgamiento \
         de derechos adicionales.",
        "<b>**Extraordinarias:</b> Art. 213 fracción VII CGT y las normas para el otorgamiento de estímulos y \
         recompensas civiles.",
    ];
    let mut y_cursor = y_fin + 8.0;
    for texto in notas {
        let mut par = p(texto, NOTA_VAC);
        // Ancho medido del original (los saltos de línea caen en la misma
        // palabra que en el PDF de referencia real).
        let (_, h) = par.wrap_on(556.5 - 36.3);
        par.draw_on(&mut c, 36.3, Y(y_cursor) - h);
        y_cursor += h + 2.0;
    }

    y_cursor += 37.5;
    titulo_seccion(&mut c, "Cumpleaños o santoral", y_cursor);
    y_cursor += 12.0;

    // El original no envuelve esto como un solo párrafo corrido: cada oración
    // va en su propio renglón (solo la última, más larga, sí hace wrap real).
    let intro = [
        "  Este formato solo será válido para solicitar un día de acuerdo a lo establecido en el artículo \
         141, fracción I de las CGT.",
        "  Si el día de cumpleaños o santoral cae en los días de fin de semana para los que laboran de \
         lunes a viernes o festivo oficial no se otorgará.",
        "*Él trabajador determina desde el inicio de su relación laboral, si se considerará el cumpleaños \
         o el santoral, siendo esta elección inamovible.",
    ];
    for linea in intro {
        let mut par = p(linea, NOTA_VAC);
        // 499, no MARGEN_DER-MARGEN_IZQ: al ancho completo la tercera oración
        // no hace wrap, pero en el original "inamovible." cae sola.
        let (_, h) = par.wrap_on(499.0);
        par.draw_on(&mut c, MARGEN_IZQ, Y(y_cursor) - h);
        y_cursor += h;
    }
    y_cursor += 21.8;

    // Fila de casillas Cumpleaños/Santoral. La marca X y la fecha que
    // corresponde solo se llenan si el usuario de verdad incluyó el día
    // especial en esta exportación.
    let tipo_dia = if dia_especial.is_some() { txt(perfil, "tipo_dia_especial") } else { "" };
    c.set_font(false, 10.0);
    c.draw_string(168.7, Y(y_cursor + 9.0), "*Cumpleaños");
    c.rect(255.5, Y(y_cursor + 12.5), 21.1, 12.5);
    if tipo_dia == "Cumpleaños" {
        c.set_font(true, 10.0);
        c.draw_centred_string(266.1, Y(y_cursor + 9.0), "X");
        c.set_font(false, 10.0);
    }
    c.draw_string(321.7, Y(y_cursor + 9.0), "*Santoral");
    c.rect(371.6, Y(y_cursor + 12.5), 21.1, 12.5);
    if tipo_dia == "Santoral" {
        c.set_font(true, 10.0);
        c.draw_centred_string(382.2, Y(y_cursor + 9.0), "X");
    }
    y_cursor += 12.5 + 5.3;

    let fecha_corresponde = match dia_especial {
        Some(_) => {
            let f = txt(perfil, "fecha_dia_especial");
            if f.is_empty() { "-" } else { f }.to_string()
        }
        None => String::new(),
    };
    let fecha_solicita = match dia_especial {
        Some(d) if entero(d, "aplico") != 0 => fecha_es(txt(d, "fecha_otorgada")),
        Some(_) => "No aplica este año".to_string(),
        None => String::new(),
    };

    let y_fila1 = y_cursor;
    // Sin <br/>: en el original "Fecha (día que corresponde)" va en UNA sola línea.
    let autoriza = ["<b>Autoriza:</b>", "Jefe del Departamento", jefe.as_str()];
    dibujar_fila_dia_especial(&mut c, "Fecha (día que corresponde)", &fecha_corresponde, &autoriza, y_fila1, 18.0, 18.0);
    let y_fila2 = y_fila1 + 36.0 + 18.0; // 18pt de separación entre filas, medido del original
    dibujar_fila_dia_especial(&mut c, "Fecha (día que solicita)", &fecha_solicita, &["<b>Nombre y Firma</b>"], y_fila2, 12.5, 18.0);
    y_cursor = y_fila2 + 12.5 + 18.0 + 6.0;

    let mut pie = p(
        "Art. 141 Fracción I de las CGT y las normas para el otorgamiento del día de cumpleaños o santoral.",
        NOTA_VAC,
    );
    let (_, h) = pie.wrap_on(MARGEN_DER - MARGEN_IZQ);
    pie.draw_on(&mut c, MARGEN_IZQ, Y(y_cursor) - h);

    c.set_font(true, 10.0);
    c.line(189.9, Y(755.5), 405.4, Y(755.5));
    c.draw_centred_string(PAGE_W / 2.0, Y(774.2), "Firma del Trabajador");
    c.set_font(false, 7.0);
    c.draw_right_string(561.3, Y(783.6), "Actulización, julio 2019");

    Ok(c.guardar(Some(&logo)))
}

#[allow(dead_code)]
fn nombre_mes(mes: u32) -> &'static str {
    MESES_ES.get(mes as usize).copied().unwrap_or("")
}
