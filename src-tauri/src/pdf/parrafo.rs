//! Párrafos con el mismo ajuste de líneas y posicionamiento que
//! `reportlab.platypus.Paragraph` (solo el subconjunto que usa el formato:
//! <b>, <br/>, &nbsp;, alineación izquierda/centro/derecha).
use super::lienzo::{ancho_texto, Lienzo};

#[derive(Clone, Copy, PartialEq)]
pub enum Alinea {
    Izq,
    Centro,
    Der,
}

#[derive(Clone, Copy)]
pub struct Estilo {
    pub negrita: bool,
    pub tamano: f64,
    pub leading: f64,
    pub alinea: Alinea,
}

impl Estilo {
    pub const fn new(negrita: bool, tamano: f64, leading: f64, alinea: Alinea) -> Self {
        Estilo { negrita, tamano, leading, alinea }
    }
}

/// Escapa texto del usuario para insertarlo dentro del marcado de un párrafo.
pub fn esc(texto: &str) -> String {
    texto.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

type Corrida = (bool, String); // (negrita, texto)
type Palabra = Vec<Corrida>;

struct Linea {
    corridas: Vec<Corrida>,
    ancho: f64,
}

pub struct Parrafo {
    estilo: Estilo,
    /// Líneas "duras" (separadas por <br/>), cada una como lista de palabras.
    duras: Vec<Vec<Palabra>>,
    lineas: Vec<Linea>,
    ancho_disp: f64,
    alto: f64,
}

fn ancho_palabra(p: &Palabra, tamano: f64) -> f64 {
    p.iter().map(|(n, t)| ancho_texto(t, *n, tamano)).sum()
}

impl Parrafo {
    pub fn nuevo(marcado: &str, estilo: Estilo) -> Parrafo {
        let mut duras: Vec<Vec<Palabra>> = vec![vec![]];
        let mut palabra: Palabra = vec![];
        let mut negrita = estilo.negrita;
        let cierra_palabra = |duras: &mut Vec<Vec<Palabra>>, palabra: &mut Palabra| {
            if !palabra.is_empty() {
                duras.last_mut().unwrap().push(std::mem::take(palabra));
            }
        };
        let mut resto = marcado;
        while let Some(c) = resto.chars().next() {
            if c == '<' {
                if let Some(fin) = resto.find('>') {
                    let etiqueta = resto[1..fin].trim().to_lowercase();
                    match etiqueta.as_str() {
                        "b" => negrita = true,
                        "/b" => negrita = estilo.negrita,
                        "br/" | "br" | "br /" => {
                            cierra_palabra(&mut duras, &mut palabra);
                            duras.push(vec![]);
                        }
                        _ => {}
                    }
                    resto = &resto[fin + 1..];
                    continue;
                }
            }
            let (ch, avance) = if c == '&' {
                let entidad = [("&nbsp;", '\u{a0}'), ("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>')]
                    .into_iter()
                    .find(|(e, _)| resto.starts_with(e));
                match entidad {
                    Some((e, r)) => (r, e.len()),
                    None => ('&', 1),
                }
            } else {
                (c, c.len_utf8())
            };
            resto = &resto[avance..];
            if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                cierra_palabra(&mut duras, &mut palabra);
            } else {
                match palabra.last_mut() {
                    Some((n, t)) if *n == negrita => t.push(ch),
                    _ => palabra.push((negrita, ch.to_string())),
                }
            }
        }
        cierra_palabra(&mut duras, &mut palabra);
        Parrafo { estilo, duras, lineas: vec![], ancho_disp: 0.0, alto: 0.0 }
    }

    fn corridas_de(&self, palabras: &[Palabra]) -> Linea {
        let mut corridas: Vec<Corrida> = vec![];
        for (i, p) in palabras.iter().enumerate() {
            if i > 0 {
                // El espacio entre palabras toma la fuente de lo que le precede.
                let n = corridas.last().map(|c| c.0).unwrap_or(self.estilo.negrita);
                match corridas.last_mut() {
                    Some((_, t)) => t.push(' '),
                    None => corridas.push((n, " ".into())),
                }
            }
            for (n, t) in p {
                match corridas.last_mut() {
                    Some((ln, lt)) if ln == n => lt.push_str(t),
                    _ => corridas.push((*n, t.clone())),
                }
            }
        }
        let ancho = corridas.iter().map(|(n, t)| ancho_texto(t, *n, self.estilo.tamano)).sum();
        Linea { corridas, ancho }
    }

    /// Parte una palabra más ancha que la línea en trozos que sí caben.
    fn partir_palabra(&self, p: &Palabra, max: f64) -> Vec<Palabra> {
        let mut trozos: Vec<Palabra> = vec![];
        let mut actual: Palabra = vec![];
        let mut ancho_actual = 0.0;
        for (n, t) in p {
            for ch in t.chars() {
                let w = ancho_texto(&ch.to_string(), *n, self.estilo.tamano);
                if ancho_actual + w > max && !actual.is_empty() {
                    trozos.push(std::mem::take(&mut actual));
                    ancho_actual = 0.0;
                }
                match actual.last_mut() {
                    Some((ln, lt)) if ln == n => lt.push(ch),
                    _ => actual.push((*n, ch.to_string())),
                }
                ancho_actual += w;
            }
        }
        if !actual.is_empty() {
            trozos.push(actual);
        }
        trozos
    }

    /// Calcula las líneas para el ancho disponible; devuelve (ancho, alto)
    /// igual que `Paragraph.wrapOn`.
    pub fn wrap_on(&mut self, ancho_disp: f64) -> (f64, f64) {
        let tam = self.estilo.tamano;
        let espacio = ancho_texto(" ", self.estilo.negrita, tam);
        let mut lineas: Vec<Linea> = vec![];
        for dura in &self.duras {
            let mut actual: Vec<Palabra> = vec![];
            let mut ancho_actual = 0.0;
            let mut pendientes: std::collections::VecDeque<Palabra> = dura.iter().cloned().collect();
            while let Some(p) = pendientes.pop_front() {
                let w = ancho_palabra(&p, tam);
                if actual.is_empty() {
                    if w > ancho_disp + 1e-6 {
                        let mut trozos: std::collections::VecDeque<Palabra> =
                            self.partir_palabra(&p, ancho_disp).into();
                        if trozos.len() > 1 {
                            // Todos los trozos menos el último ocupan una línea completa.
                            while trozos.len() > 1 {
                                lineas.push(self.corridas_de(&[trozos.pop_front().unwrap()]));
                            }
                            let ultimo = trozos.pop_front().unwrap();
                            ancho_actual = ancho_palabra(&ultimo, tam);
                            actual.push(ultimo);
                            continue;
                        }
                    }
                    actual.push(p);
                    ancho_actual = w;
                } else if ancho_actual + espacio + w <= ancho_disp + 1e-6 {
                    ancho_actual += espacio + w;
                    actual.push(p);
                } else {
                    lineas.push(self.corridas_de(&actual));
                    actual.clear();
                    pendientes.push_front(p);
                }
            }
            lineas.push(self.corridas_de(&actual));
        }
        // Un párrafo vacío mide 0 (reportlab no cuenta la línea vacía única).
        if lineas.len() == 1 && lineas[0].corridas.is_empty() {
            lineas.clear();
        }
        self.ancho_disp = ancho_disp;
        self.alto = lineas.len() as f64 * self.estilo.leading;
        self.lineas = lineas;
        (ancho_disp, self.alto)
    }

    /// `Paragraph.drawOn`: (x, y) es la esquina inferior izquierda del
    /// párrafo; la primera línea base queda a `alto - tamaño` sobre ella.
    pub fn draw_on(&self, c: &mut Lienzo, x: f64, y: f64) {
        for (i, linea) in self.lineas.iter().enumerate() {
            let base = y + self.alto - self.estilo.tamano - i as f64 * self.estilo.leading;
            let mut cursor = x + match self.estilo.alinea {
                Alinea::Izq => 0.0,
                Alinea::Centro => (self.ancho_disp - linea.ancho) / 2.0,
                Alinea::Der => self.ancho_disp - linea.ancho,
            };
            for (n, t) in &linea.corridas {
                c.texto_en(cursor, base, t, *n, self.estilo.tamano);
                cursor += ancho_texto(t, *n, self.estilo.tamano);
            }
        }
    }
}
