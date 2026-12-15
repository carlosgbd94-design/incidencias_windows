//! Lienzo mínimo para dibujar una página PDF con las operaciones que usa el
//! formato oficial (texto Helvetica, líneas, rectángulos e imagen del logo).
//! Reemplaza a `reportlab.pdfgen.canvas.Canvas`.
use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};

use super::metricas::{HELVETICA, HELVETICA_BOLD};

pub const PAGE_W: f64 = 595.28;
pub const PAGE_H: f64 = 841.89;

/// Imagen ya decodificada (RGB + canal alfa opcional) lista para incrustar.
pub struct Imagen {
    pub ancho: u32,
    pub alto: u32,
    pub rgb: Vec<u8>,
    pub alfa: Option<Vec<u8>>,
}

impl Imagen {
    pub fn desde_png(bytes: &[u8]) -> Result<Imagen, String> {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|e| format!("logo inválido: {e}"))?
            .to_rgba8();
        let (ancho, alto) = img.dimensions();
        let mut rgb = Vec::with_capacity((ancho * alto * 3) as usize);
        let mut alfa = Vec::with_capacity((ancho * alto) as usize);
        for px in img.pixels() {
            rgb.extend_from_slice(&px.0[..3]);
            alfa.push(px.0[3]);
        }
        let hay_transparencia = alfa.iter().any(|&a| a != 255);
        Ok(Imagen { ancho, alto, rgb, alfa: hay_transparencia.then_some(alfa) })
    }
}

/// Unicode -> byte WinAnsi (cp1252); lo que no existe se imprime como "?".
pub fn a_winansi(c: char) -> u8 {
    let u = c as u32;
    if (0x20..0x80).contains(&u) || (0xA0..=0xFF).contains(&u) {
        return u as u8;
    }
    match c {
        '€' => 0x80, '‚' => 0x82, 'ƒ' => 0x83, '„' => 0x84, '…' => 0x85, '†' => 0x86, '‡' => 0x87,
        'ˆ' => 0x88, '‰' => 0x89, 'Š' => 0x8A, '‹' => 0x8B, 'Œ' => 0x8C, 'Ž' => 0x8E, '‘' => 0x91,
        '’' => 0x92, '“' => 0x93, '”' => 0x94, '•' => 0x95, '–' => 0x96, '—' => 0x97, '˜' => 0x98,
        '™' => 0x99, 'š' => 0x9A, '›' => 0x9B, 'œ' => 0x9C, 'ž' => 0x9E, 'Ÿ' => 0x9F,
        c if (c as u32) < 0x20 => b' ',
        _ => b'?',
    }
}

pub fn ancho_texto(texto: &str, negrita: bool, tamano: f64) -> f64 {
    let tabla = if negrita { &HELVETICA_BOLD } else { &HELVETICA };
    let suma: u32 = texto.chars().map(|c| tabla[a_winansi(c) as usize] as u32).sum();
    suma as f64 * tamano / 1000.0
}

fn comprimir(datos: &[u8]) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
    let _ = e.write_all(datos);
    e.finish().unwrap_or_default()
}

pub struct Lienzo {
    contenido: Content,
    negrita: bool,
    tamano: f64,
    usa_imagen: bool,
}

impl Lienzo {
    pub fn nuevo() -> Self {
        Lienzo { contenido: Content::new(), negrita: false, tamano: 12.0, usa_imagen: false }
    }

    pub fn set_font(&mut self, negrita: bool, tamano: f64) {
        self.negrita = negrita;
        self.tamano = tamano;
    }

    /// Dibuja `texto` con la fuente indicada, con su línea base en (x, y).
    pub fn texto_en(&mut self, x: f64, y: f64, texto: &str, negrita: bool, tamano: f64) {
        if texto.is_empty() {
            return;
        }
        let bytes: Vec<u8> = texto.chars().map(a_winansi).collect();
        let c = &mut self.contenido;
        c.begin_text();
        c.set_font(Name(if negrita { b"F2" } else { b"F1" }), tamano as f32);
        c.next_line(x as f32, y as f32);
        c.show(Str(&bytes));
        c.end_text();
    }

    pub fn draw_string(&mut self, x: f64, y: f64, texto: &str) {
        let (n, t) = (self.negrita, self.tamano);
        self.texto_en(x, y, texto, n, t);
    }

    pub fn draw_centred_string(&mut self, x: f64, y: f64, texto: &str) {
        let w = ancho_texto(texto, self.negrita, self.tamano);
        self.draw_string(x - w / 2.0, y, texto);
    }

    pub fn draw_right_string(&mut self, x: f64, y: f64, texto: &str) {
        let w = ancho_texto(texto, self.negrita, self.tamano);
        self.draw_string(x - w, y, texto);
    }

    pub fn guardar_estado(&mut self) {
        self.contenido.save_state();
    }

    pub fn restaurar_estado(&mut self) {
        self.contenido.restore_state();
    }

    pub fn set_line_width(&mut self, w: f64) {
        self.contenido.set_line_width(w as f32);
    }

    pub fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) {
        let c = &mut self.contenido;
        c.move_to(x1 as f32, y1 as f32);
        c.line_to(x2 as f32, y2 as f32);
        c.stroke();
    }

    /// Rectángulo solo con contorno (x, y = esquina inferior izquierda).
    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let c = &mut self.contenido;
        c.rect(x as f32, y as f32, w as f32, h as f32);
        c.stroke();
    }

    pub fn draw_image(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let c = &mut self.contenido;
        c.save_state();
        c.transform([w as f32, 0.0, 0.0, h as f32, x as f32, y as f32]);
        c.x_object(Name(b"Im1"));
        c.restore_state();
        self.usa_imagen = true;
    }

    pub fn guardar(self, logo: Option<&Imagen>) -> Vec<u8> {
        let (catalogo, paginas, pagina, contenido_id) = (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4));
        let (f1, f2, img_id, mascara_id) = (Ref::new(5), Ref::new(6), Ref::new(7), Ref::new(8));
        let mut pdf = Pdf::new();
        pdf.catalog(catalogo).pages(paginas);
        pdf.pages(paginas).kids([pagina]).count(1);

        let con_imagen = self.usa_imagen && logo.is_some();
        {
            let mut p = pdf.page(pagina);
            p.media_box(Rect::new(0.0, 0.0, PAGE_W as f32, PAGE_H as f32))
                .parent(paginas)
                .contents(contenido_id);
            let mut recursos = p.resources();
            recursos.fonts().pair(Name(b"F1"), f1).pair(Name(b"F2"), f2);
            if con_imagen {
                recursos.x_objects().pair(Name(b"Im1"), img_id);
            }
            recursos.finish();
            p.finish();
        }
        pdf.type1_font(f1)
            .base_font(Name(b"Helvetica"))
            .encoding_predefined(Name(b"WinAnsiEncoding"));
        pdf.type1_font(f2)
            .base_font(Name(b"Helvetica-Bold"))
            .encoding_predefined(Name(b"WinAnsiEncoding"));

        let datos = self.contenido.finish();
        pdf.stream(contenido_id, &comprimir(&datos)).filter(Filter::FlateDecode);

        if let (true, Some(logo)) = (con_imagen, logo) {
            let tiene_mascara = logo.alfa.is_some();
            let rgb_comprimido = comprimir(&logo.rgb);
            let mut im = pdf.image_xobject(img_id, &rgb_comprimido);
            im.filter(Filter::FlateDecode);
            im.width(logo.ancho as i32);
            im.height(logo.alto as i32);
            im.color_space().device_rgb();
            im.bits_per_component(8);
            if tiene_mascara {
                im.s_mask(mascara_id);
            }
            im.finish();
            if let Some(alfa) = &logo.alfa {
                let alfa_comprimido = comprimir(alfa);
                let mut m = pdf.image_xobject(mascara_id, &alfa_comprimido);
                m.filter(Filter::FlateDecode);
                m.width(logo.ancho as i32);
                m.height(logo.alto as i32);
                m.color_space().device_gray();
                m.bits_per_component(8);
                m.finish();
            }
        }
        pdf.finish()
    }
}
