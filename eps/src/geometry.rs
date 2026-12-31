//! PostScript paths and coordinate systems.
use super::{
    drawing::{inverse, Path},
    machine::{number, Value::*, Vm},
    Result,
};
use kurbo::{Affine, Point, Vec2};

impl Vm<'_> {
    fn coordinates(&mut self, relative: bool) -> Result<Point> {
        let [x, y] = self.nums()?;
        let s = &self.drawing.state;
        let p = if relative { s.point()? + Vec2::new(x, y) } else { Point::new(x, y) };
        Ok(s.ctm * p)
    }
    fn arc(&mut self, clockwise: bool) -> Result<()> {
        let [x, y, r, start, end] = self.nums()?;
        let mut angle = start.to_radians();
        let mut sweep = if clockwise { start - end } else { end - start };
        if sweep < 0. {
            sweep = sweep.rem_euclid(360.)
        }
        // split at most one revolution into short cubic arcs.
        let n = (sweep.min(360.) / 45.).ceil().max(1.) as usize;
        let delta =
            sweep.min(360.).to_radians() / n as f64 * if clockwise { -1. } else { 1. };
        let k = (delta / 4.).tan() * 4. / 3.;
        let s = &mut self.drawing.state;
        let ctm = s.ctm;
        let center = Point::new(x, y);
        let mut a = Vec2::from_angle(angle) * r;
        let start = ctm * (center + a);
        if s.path.at.is_some() {
            s.path.line(start)?
        } else {
            s.path.moveto(start)
        }
        for _ in 0..n {
            angle += delta;
            let b = Vec2::from_angle(angle) * r;
            s.path.curve(
                ctm * (center + a + a.turn_90() * k),
                ctm * (center + b - b.turn_90() * k),
                ctm * (center + b),
            )?;
            a = b;
        }
        Ok(())
    }
    fn write_matrix(&mut self, id: usize, m: Affine) -> Result<()> {
        // the destination can be a fresh 6 array with null elements.
        if self.arrays[id].len() != 6 {
            return Err("invalid matrix destination".into());
        }
        for (v, x) in self.arrays[id].iter_mut().zip(m.as_coeffs()) {
            *v = number(x)?;
        }
        self.stack.push(Array(id));
        Ok(())
    }
    pub fn geometry(&mut self, name: &str) -> Result<()> {
        let m = self.drawing.state.ctm;
        match name {
            "newpath" => self.drawing.state.path = Path::default(),
            "closepath" => self.drawing.state.path.close(),
            "moveto" | "rmoveto" | "lineto" | "rlineto" => {
                let p = self.coordinates(name.starts_with('r'))?;
                let path = &mut self.drawing.state.path;
                if name.ends_with("moveto") {
                    path.moveto(p)
                } else {
                    path.line(p)?;
                }
            }
            "curveto" | "rcurveto" => {
                let rel = name.starts_with('r');
                let c = self.coordinates(rel)?;
                let b = self.coordinates(rel)?;
                let a = self.coordinates(rel)?;
                self.drawing.state.path.curve(a, b, c)?;
            }
            "arc" | "arcn" => self.arc(name == "arcn")?,
            "currentpoint" => {
                let p = self.drawing.state.point()?;
                self.stack.extend([number(p.x)?, number(p.y)?]);
            }
            "stroke" | "fill" | "eofill" | "clip" | "eoclip" => {
                self.tick(self.drawing.state.path.data.elements().len())?;
                self.drawing.paint(name)?;
            }
            "rectfill" | "rectstroke" | "rectclip" => {
                let rect = Path::rect(m, self.nums()?);
                let prev = std::mem::replace(&mut self.drawing.state.path, rect);
                self.drawing.paint(&name[4..])?;
                self.drawing.state.path =
                    if name == "rectclip" { Path::default() } else { prev };
            }
            "initclip" => self.drawing.state.clips.clear(),
            "matrix" => {
                let array = self.array(Affine::IDENTITY.as_coeffs().map(Num).to_vec())?;
                self.stack.push(array);
            }
            "setmatrix" | "concat" => {
                let id = self.pop()?.array()?;
                self.drawing.state.ctm =
                    if name == "concat" { m } else { self.drawing.page }
                        * self.matrix(id)?;
            }
            "initmatrix" => self.drawing.state.ctm = self.drawing.page,
            "currentmatrix" | "defaultmatrix" | "identmatrix" => {
                let id = self.pop()?.array()?;
                let mat = if name == "currentmatrix" {
                    inverse(self.drawing.page)? * m
                } else {
                    Affine::IDENTITY
                };
                self.write_matrix(id, mat)?;
            }
            "concatmatrix" | "invertmatrix" => {
                let dst = self.pop()?.array()?;
                let id = self.pop()?.array()?;
                let b = self.matrix(id)?;
                let mat = if name == "invertmatrix" {
                    inverse(b)?
                } else {
                    let id = self.pop()?.array()?;
                    b * self.matrix(id)?
                };
                self.write_matrix(dst, mat)?;
            }
            "translate" | "scale" | "rotate" => {
                let dest = if matches!(self.stack.last(), Some(Array(_))) {
                    Some(self.pop()?.array()?)
                } else {
                    None
                };
                let t = if name == "rotate" {
                    Affine::rotate(self.num()?.to_radians())
                } else {
                    let [x, y] = self.nums()?;
                    if name == "scale" {
                        Affine::scale_non_uniform(x, y)
                    } else {
                        Affine::translate((x, y))
                    }
                };
                if let Some(id) = dest {
                    self.write_matrix(id, t)?
                } else {
                    self.drawing.state.ctm = m * t;
                }
            }
            "transform" | "itransform" | "dtransform" | "idtransform" => {
                let mut mat = if matches!(self.stack.last(), Some(Array(_))) {
                    let id = self.pop()?.array()?;
                    self.matrix(id)?
                } else {
                    inverse(self.drawing.page)? * m
                };
                if name.starts_with('i') {
                    mat = inverse(mat)?
                }
                let [x, y] = self.nums()?;
                let mut p = mat * Point::new(x, y);
                if name.contains('d') {
                    p -= mat.translation();
                }
                self.stack.extend([number(p.x)?, number(p.y)?]);
            }
            // show also updates the current path.
            _ => self.text(name)?,
        }
        // every path eventually becomes an SVG string. cap it before formatting.
        let s = &self.drawing.state;
        if s.path.data.elements().len() > 200_000
            || !s.ctm.as_coeffs().iter().all(|&v| (v as f32).is_finite())
            || s.path
                .at
                .is_some_and(|p| !(p.x as f32).is_finite() || !(p.y as f32).is_finite())
        {
            return Err("invalid or oversized EPS path".into());
        }
        Ok(())
    }
}
