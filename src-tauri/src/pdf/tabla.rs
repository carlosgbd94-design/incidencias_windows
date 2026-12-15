//! Tabla con celdas de párrafo en coordenadas exactas (equivale a la
//! `reportlab.platypus.Table` con el estilo base del formato oficial: borde
//! exterior de 0.75, cuadrícula interior de 0.5 y relleno de 3 en todos los
//! lados).
use super::lienzo::{Lienzo, PAGE_H};
use super::parrafo::Parrafo;

const RELLENO: f64 = 3.0;

#[derive(Default)]
pub struct EstiloTabla {
    /// (columna, desde_fila): esa columna va centrada verticalmente desde esa fila.
    pub centrar_vertical: Vec<(usize, usize)>,
    /// (columna, desde_fila, relleno): relleno izquierdo distinto del base.
    pub relleno_izq: Vec<(usize, usize, f64)>,
}

/// Dibuja la tabla con su borde superior en `y0_arriba` (medido desde arriba
/// de la página) y devuelve la coordenada Y (desde arriba) donde termina.
pub fn dibujar_tabla(
    c: &mut Lienzo,
    filas: &mut [Vec<Parrafo>],
    anchos: &[f64],
    alturas: &[f64],
    x0: f64,
    y0_arriba: f64,
    estilo: &EstiloTabla,
) -> f64 {
    let ancho_total: f64 = anchos.iter().sum();
    let alto_total: f64 = alturas.iter().sum();
    let y_sup = PAGE_H - y0_arriba; // borde superior en coordenadas PDF
    let y_inf = y_sup - alto_total;

    // Contenido de las celdas.
    let mut y_fila_sup = y_sup;
    for (r, fila) in filas.iter_mut().enumerate() {
        let alto_fila = alturas[r];
        let y_fila_inf = y_fila_sup - alto_fila;
        let mut x_col = x0;
        for (col, celda) in fila.iter_mut().enumerate() {
            let relleno_izq = estilo
                .relleno_izq
                .iter()
                .filter(|(cc, desde, _)| *cc == col && r >= *desde)
                .last()
                .map(|(_, _, p)| *p)
                .unwrap_or(RELLENO);
            let centrado = estilo.centrar_vertical.iter().any(|(cc, desde)| *cc == col && r >= *desde);
            let ancho_disp = anchos[col] - relleno_izq - RELLENO;
            let (_, h) = celda.wrap_on(ancho_disp);
            let y_base = if centrado {
                y_fila_inf + (alto_fila - h) / 2.0
            } else {
                y_fila_sup - RELLENO - h
            };
            celda.draw_on(c, x_col + relleno_izq, y_base);
            x_col += anchos[col];
        }
        y_fila_sup = y_fila_inf;
    }

    // Borde exterior (0.75) y cuadrícula interior (0.5), trazados como
    // reportlab: el borde como 4 líneas sueltas y las líneas verticales de
    // abajo hacia arriba.
    // Como Table.draw de reportlab, el grosor de línea de la tabla no se
    // arrastra a lo que se dibuja después (se guarda y restaura el estado).
    let x1 = x0 + ancho_total;
    c.guardar_estado();
    c.set_line_width(0.75);
    c.line(x0, y_sup, x1, y_sup);
    c.line(x0, y_inf, x1, y_inf);
    c.line(x0, y_inf, x0, y_sup);
    c.line(x1, y_inf, x1, y_sup);
    c.set_line_width(0.5);
    let mut x = x0;
    for a in &anchos[..anchos.len() - 1] {
        x += a;
        c.line(x, y_inf, x, y_sup);
    }
    let mut y = y_sup;
    for h in &alturas[..alturas.len() - 1] {
        y -= h;
        c.line(x0, y, x1, y);
    }
    c.restaurar_estado();

    y0_arriba + alto_total
}
