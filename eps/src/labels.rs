//! report PostScript advances to the interpreter and let Typst shape the text.
use super::{
    drawing::matrix,
    font::{FACES, SYMBOL},
    machine::Vm,
    Result,
};
use kurbo::{Affine, Point, Vec2};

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
        let units: f64 = bytes.iter().map(|&b| f64::from(face.widths[b as usize])).sum();
        let width = units / f64::from(face.units);
        let delta =
            mat.with_translation(Vec2::ZERO) * Point::new(width, 0.) - Point::ORIGIN;
        if measure
            || bytes.is_empty()
            || self.drawing.measuring
            || self.drawing.state.null_device
        {
            return Ok(delta);
        }
        let s = &self.drawing.state;
        let color = s.rgb();
        let origin = s.path.current()?;
        let t = s.ctm.with_translation(origin.to_vec2()) * mat;
        // the SVG copy stays drawable for clips that cannot be expressed as a Typst box.
        let mut label = String::with_capacity(bytes.len());
        for &c in bytes {
            let code = face.chars[c as usize];
            match char::from_u32(code.into()).unwrap_or(char::REPLACEMENT_CHARACTER) {
                '&' => label.push_str("&amp;"),
                '<' => label.push_str("&lt;"),
                '>' => label.push_str("&gt;"),
                c => label.push(c),
            }
        }
        let weight = if id < SYMBOL && id % 2 == 1 { "bold" } else { "normal" };
        let style = if id < SYMBOL && id % 4 >= 2 { "italic" } else { "normal" };
        let transform = matrix(t * Affine::scale_non_uniform(1., -1.));
        self.drawing.emit(&format!(r#"<text transform="{transform}" font-size="1" font-weight="{weight}" font-style="{style}" fill="{color}" xml:space="preserve">{label}</text>"#))?;
        Ok(delta)
    }
}
