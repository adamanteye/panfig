//! keep direct labels as text, and outline labels in linked graphics.
use super::{
    drawing::matrix,
    font::{FACES, SYMBOL},
    machine::Vm,
    Result,
};
use flate2::read::ZlibDecoder;
use kurbo::{Affine, Point, Vec2};
use std::io::Read;

impl Vm<'_> {
    pub fn standard_text(
        &mut self,
        id: usize,
        mat: Affine,
        bytes: &[u8],
        measure: bool,
    ) -> Result<Vec2> {
        self.tick(bytes.len())?;
        let face = &FACES[id];
        let em = f64::from(face.units);
        let advance = |b: u8| f64::from(face.widths[b as usize]) / em;
        let width = bytes.iter().copied().map(advance).sum();
        let delta =
            mat.with_translation(Vec2::ZERO) * Point::new(width, 0.) - Point::ORIGIN;
        if measure || bytes.is_empty() {
            return Ok(delta);
        }
        let s = &self.drawing.state;
        let color = s.rgb();
        let origin = s.path.current()?;
        let t = s.ctm.with_translation(origin.to_vec2()) * mat;
        // symbolic encodings are glyph indices, not Unicode. retain their original paths.
        if self.drawing.text
            && id < SYMBOL
            && s.clips.is_empty()
            && bytes.iter().all(|b| *b >= 32)
        {
            let mut label = String::new();
            for &c in bytes {
                match c {
                    b'&' => label.push_str("&amp;"),
                    b'<' => label.push_str("&lt;"),
                    b'>' => label.push_str("&gt;"),
                    128 => label.push('−'),
                    _ => label.push(char::from(c)),
                }
            }
            let weight = if id % 2 == 1 { "bold" } else { "normal" };
            let style = if id % 4 >= 2 { "italic" } else { "normal" };
            let transform = matrix(t * Affine::scale_non_uniform(1., -1.));
            self.drawing.emit(&format!(r#"<text transform="{transform}" font-size="1" font-weight="{weight}" font-style="{style}" fill="{color}" xml:space="preserve">{label}</text>"#))?;
        } else {
            // inflate each used face only once per EPS document.
            if let std::collections::hash_map::Entry::Vacant(e) = self.outlines.entry(id)
            {
                let mut data = String::new();
                ZlibDecoder::new(face.paths)
                    .read_to_string(&mut data)
                    .map_err(|e| e.to_string())?;
                e.insert(data.split('\n').map(String::from).collect());
            }
            let glyphs = &self.outlines[&id];
            let mut x = 0.;
            for &c in bytes {
                let d = &glyphs[c as usize];
                if !d.is_empty() {
                    let transform = matrix(
                        t * Affine::translate((x, 0.)) * Affine::scale(em.recip()),
                    );
                    self.drawing.emit(&format!(
                        r#"<path transform="{transform}" fill="{color}" d="{d}"/>"#
                    ))?;
                }
                x += advance(c);
            }
        }
        Ok(delta)
    }
}
