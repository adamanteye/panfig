//! resolve standard PostScript faces and execute embedded Type 3 glyphs.
use super::{
    drawing::Path,
    machine::{Value, Value::*, Vm},
    Result,
};
use kurbo::{Affine, Vec2};
use std::rc::Rc;

pub(super) struct Face {
    pub units: u16,
    pub widths: [u16; 256],
    pub paths: &'static [u8],
    names: &'static str,
}

pub(super) const SYMBOL: usize = 12;
pub(super) const FACES: &[Face] = include!(concat!(env!("OUT_DIR"), "/faces.rs"));

fn face(name: &str) -> usize {
    let family = if name.starts_with("Courier") {
        8
    } else if name.starts_with("Times")
        || name.starts_with("Palatino")
        || name.starts_with("Bookman")
        || name.starts_with("NewCentury")
    {
        4
    } else if name.starts_with("Symbol") {
        return SYMBOL;
    } else if name == "ZapfDingbats" {
        return 13;
    } else {
        0
    };
    family
        + usize::from(name.contains("Bold"))
        + 2 * usize::from(name.contains("Italic") || name.contains("Oblique"))
}

// Matplotlib AFM files use Adobe glyph names. gnuplot also emits Unicode
// names for individual Greek letters and mathematical operators.
fn named(id: usize, key: &str) -> Result<(usize, u8)> {
    const SYMBOLS: [u16; 256] = include!(concat!(env!("OUT_DIR"), "/symbols.rs"));
    if let Some(n) = key
        .strip_prefix("uni")
        .filter(|s| s.len() == 4)
        .and_then(|s| u16::from_str_radix(s, 16).ok())
        .filter(|&n| n != 0)
    {
        if id < SYMBOL && (32..=255).contains(&n) {
            return Ok((id, n as u8));
        }
        if let Some(code) = SYMBOLS.iter().position(|&v| v == n) {
            return Ok((SYMBOL, code as u8));
        }
    }
    for i in [id, SYMBOL] {
        if let Some(code) = FACES[i].names.split(' ').position(|s| s == key) {
            return Ok((i, code as u8));
        }
    }
    Err(format!("unknown glyph {key}"))
}

impl Vm<'_> {
    fn find_font(&mut self, name: Rc<str>) -> Result<usize> {
        if let Some(id) = self.fonts.get(&name) {
            return Ok(*id);
        }
        let id = self.dict()?;
        self.define(id, "FontName".into(), Name(name.clone()))?;
        let mat = self.array(Affine::scale(0.001).as_coeffs().map(Num).to_vec())?;
        self.define(id, "FontMatrix".into(), mat)?;
        self.fonts.insert(name, id);
        Ok(id)
    }
    fn font_matrix(&self, id: usize) -> Result<Affine> {
        let m = self.dicts[id].get("FontMatrix").ok_or("missing FontMatrix")?.clone();
        self.matrix(m.array()?)
    }
    fn make_font(&mut self, id: usize, transform: Affine) -> Result<usize> {
        let m = transform * self.font_matrix(id)?;
        self.alloc(self.dicts[id].len() * 104)?;
        let new = self.dict()?;
        self.dicts[new] = self.dicts[id].clone();
        let mat = self.array(m.as_coeffs().map(Num).to_vec())?;
        self.define(new, "FontMatrix".into(), mat)?;
        Ok(new)
    }
    fn glyph(
        &mut self,
        id: usize,
        mat: Affine,
        key: Value,
        offset: Vec2,
    ) -> Result<Vec2> {
        let font = &self.dicts[id];
        let (body, key) = match key {
            Num(_) if font.contains_key("BuildChar") => (font["BuildChar"].clone(), key),
            key => {
                let body = font.get("BuildGlyph").ok_or("missing Type 3 BuildGlyph")?;
                let name = if matches!(key, Num(_)) {
                    let encoding = font.get("Encoding").ok_or("missing Encoding")?;
                    self.get(encoding.clone(), key)?.name()?
                } else {
                    key.name()?
                };
                (body.clone(), Name(name))
            }
        };
        // stringwidth is legal before the first moveto.
        let origin = if self.drawing.measuring {
            kurbo::Point::ORIGIN
        } else {
            self.drawing.state.path.current()?
        };
        let stack = self.stack.len();
        let level = self.drawing.saved.len();
        self.save()?;
        let s = &mut self.drawing.state;
        s.ctm =
            s.ctm.with_translation(origin.to_vec2()) * Affine::translate(offset) * mat;
        s.path = Path::default();
        let previous = self.advance.take();
        self.stack.extend([Dict(id), key]);
        self.execute(body)?;
        // a glyph cannot consume the caller's operands or graphics state.
        if self.stack.len() < stack || self.drawing.saved.len() != level + 1 {
            return Err("unbalanced font procedure".into());
        }
        self.stack.truncate(stack);
        self.restore()?;
        let (x, y) = self.advance.take().ok_or("missing glyph advance")?;
        self.advance = previous;
        Ok(mat.with_translation(Vec2::ZERO) * kurbo::Point::new(x, y)
            - kurbo::Point::ORIGIN)
    }

    fn show(&mut self, op: &str) -> Result<()> {
        let id = self.drawing.state.font.ok_or("font not set")?;
        let mat = self.font_matrix(id)?;
        let value = self.pop()?;
        let font = &self.dicts[id];
        let delta = if font.contains_key("BuildGlyph") || font.contains_key("BuildChar") {
            if op == "glyphshow" {
                self.glyph(id, mat, Name(value.name()?), Vec2::ZERO)?
            } else {
                let measuring = self.drawing.measuring;
                self.drawing.measuring |= op == "stringwidth";
                let mut shift = Vec2::ZERO;
                for &byte in value.bytes()?.iter() {
                    shift += self.glyph(id, mat, Num(byte.into()), shift)?;
                }
                self.drawing.measuring = measuring;
                shift
            }
        } else {
            let name = self.dicts[id]
                .get("FontName")
                .ok_or("missing FontName")?
                .clone()
                .name()?;
            let id = face(&name);
            let em = mat * Affine::scale(1000.);
            if op == "glyphshow" {
                let (id, code) = named(id, &value.name()?)?;
                self.standard_text(id, em, &[code], false)?
            } else {
                self.standard_text(id, em, &value.bytes()?, op == "stringwidth")?
            }
        };
        if op == "stringwidth" {
            self.stack.extend([Num(delta.x), Num(delta.y)]);
            Ok(())
        } else {
            self.move_text(delta)
        }
    }
    fn move_text(&mut self, delta: Vec2) -> Result<()> {
        let s = &mut self.drawing.state;
        let p = s.ctm * (s.point()? + delta);
        s.path.moveto(p);
        Ok(())
    }

    pub fn text(&mut self, name: &str) -> Result<()> {
        match name {
            "findfont" => {
                let key = self.pop()?.name()?;
                let id = self.find_font(key)?;
                self.stack.push(Dict(id));
            }
            "definefont" => {
                let id = self.pop()?.dict()?;
                let key = self.pop()?.name()?;
                // treating an embedded Type 1 or TrueType program as a built-in
                // face would silently substitute outlines and widths.
                if let Some(Num(kind)) = self.dicts[id].get("FontType") {
                    if *kind != 3. {
                        return Err(format!("unsupported embedded FontType {kind}"));
                    }
                }
                self.alloc(104)?;
                self.fonts.insert(key, id);
                self.stack.push(Dict(id));
            }
            "scalefont" | "makefont" | "selectfont" => {
                let t = if name == "makefont"
                    || matches!(self.stack.last(), Some(Array(_)))
                {
                    let i = self.pop()?.array()?;
                    self.matrix(i)?
                } else {
                    Affine::scale(self.num()?)
                };
                let operand = self.pop()?;
                let id = if name == "selectfont" {
                    self.find_font(operand.name()?)?
                } else {
                    operand.dict()?
                };
                let font = self.make_font(id, t)?;
                if name == "selectfont" {
                    self.drawing.state.font = Some(font)
                } else {
                    self.stack.push(Dict(font));
                }
            }
            "setfont" => self.drawing.state.font = Some(self.pop()?.dict()?),
            "currentfont" => {
                self.stack.push(Dict(self.drawing.state.font.ok_or("font not set")?))
            }
            "setcachedevice" | "setcharwidth" => {
                if name == "setcachedevice" {
                    self.nums::<4>()?;
                }
                self.advance = Some(self.nums::<2>()?.into());
            }
            "show" | "stringwidth" | "glyphshow" => return self.show(name),
            _ => return self.image(name),
        }
        Ok(())
    }
}
