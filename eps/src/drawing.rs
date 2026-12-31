//! record paths in page coordinates. the pen follows the transform at stroke
//! time, even if the program changed its transform since constructing the path.
use super::Result;
use kurbo::{Affine, BezPath, Point};
use std::fmt::Write;

#[derive(Clone, Default)]
pub(super) struct Path {
    pub data: BezPath,
    pub at: Option<Point>,
    start: Option<Point>,
}

impl Path {
    pub fn current(&self) -> Result<Point> {
        self.at.ok_or_else(|| "no current point".into())
    }
    pub fn moveto(&mut self, p: Point) {
        self.data.move_to(p);
        self.at = Some(p);
        self.start = Some(p);
    }
    pub fn line(&mut self, p: Point) -> Result<()> {
        self.current()?;
        self.data.line_to(p);
        self.at = Some(p);
        Ok(())
    }
    pub fn curve(&mut self, a: Point, b: Point, p: Point) -> Result<()> {
        self.current()?;
        self.data.curve_to(a, b, p);
        self.at = Some(p);
        Ok(())
    }
    pub fn close(&mut self) {
        if self.start.is_some() {
            self.data.close_path();
            self.at = self.start;
        }
    }
    pub fn rect(ctm: Affine, [x, y, w, h]: [f64; 4]) -> Self {
        let mut p = Self::default();
        p.moveto(ctm * Point::new(x, y));
        for xy in [(x + w, y), (x + w, y + h), (x, y + h)] {
            p.line(ctm * Point::from(xy)).unwrap();
        }
        p.close();
        p
    }
}

#[derive(Clone)]
pub(super) struct State {
    pub ctm: Affine,
    pub path: Path,
    pub color: [f64; 3],
    pub width: f64,
    pub cap: usize,
    pub join: usize,
    pub miter: f64,
    pub dash: String,
    pub clips: Vec<usize>,
    pub font: Option<usize>,
    pub null_device: bool,
}
impl State {
    fn new(ctm: Affine) -> Self {
        Self {
            ctm,
            path: Path::default(),
            color: [0.; 3],
            width: 1.,
            cap: 0,
            join: 0,
            miter: 10.,
            dash: String::new(),
            clips: vec![],
            font: None,
            null_device: false,
        }
    }
    pub fn rgb(&self) -> String {
        let [r, g, b] = self.color.map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
    pub fn point(&self) -> Result<Point> {
        Ok(inverse(self.ctm)? * self.path.current()?)
    }
}

pub(super) fn inverse(m: Affine) -> Result<Affine> {
    // user coordinates cannot be recovered from a singular transform.
    if m.determinant() == 0. || !m.inverse().is_finite() {
        return Err("singular EPS transform".into());
    }
    Ok(m.inverse())
}
pub(super) fn matrix(m: Affine) -> String {
    let [a, b, c, d, e, f] = m.as_coeffs();
    format!("matrix({a} {b} {c} {d} {e} {f})")
}

pub(super) struct Drawing {
    pub state: State,
    pub page: Affine,
    pub saved: Vec<State>,
    pub text: bool,
    pub ended: bool,
    pub measuring: bool,
    clips: usize,
    svg: String,
}

impl Drawing {
    pub fn new([x, y, r, t]: [f64; 4], text: bool) -> Self {
        let (w, h) = (r - x, t - y);
        let page = Affine::new([1., 0., 0., -1., -x, t]);
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{w}pt" height="{h}pt" viewBox="0 0 {w} {h}">"#
        );
        Self {
            page,
            state: State::new(page),
            saved: vec![],
            text,
            ended: false,
            measuring: false,
            clips: 0,
            svg,
        }
    }
    pub fn finish(mut self) -> Vec<u8> {
        self.svg.push_str("</svg>");
        self.svg.into_bytes()
    }
    pub fn reset(&mut self) {
        self.state = State::new(self.page);
    }
    pub fn emit(&mut self, body: &str) -> Result<()> {
        // stringwidth can run arbitrary glyph procedures without marking the page.
        if self.measuring || self.state.null_device {
            return Ok(());
        }
        // a second page can start with a mark even if it lacks a final showpage.
        if self.ended {
            return Err("expected a single EPS page".into());
        }
        for id in &self.state.clips {
            write!(self.svg, r#"<g clip-path="url(#c{id})">"#).unwrap();
        }
        self.svg.push_str(body);
        for _ in &self.state.clips {
            self.svg.push_str("</g>");
        }
        self.limit()
    }
    fn limit(&self) -> Result<()> {
        // bound the output independently of the number of source instructions.
        if self.svg.len() > 32 << 20 {
            return Err("EPS output limit".into());
        }
        Ok(())
    }
    pub fn paint(&mut self, op: &str) -> Result<()> {
        let s = &mut self.state;
        let clip = matches!(op, "clip" | "eoclip");
        if self.measuring || s.null_device {
            if !clip {
                s.path = Path::default();
            }
            return Ok(());
        }
        let rule = if op.starts_with("eo") { "evenodd" } else { "nonzero" };
        if clip {
            // nested clips intersect. keep SVG nesting within the host parser's limit.
            if s.clips.len() >= 64 {
                return Err("EPS clipping limit".into());
            }
            self.clips += 1;
            s.clips.push(self.clips);
            write!(
                self.svg,
                r#"<clipPath id="c{}"><path d="{}" clip-rule="{rule}"/></clipPath>"#,
                self.clips,
                s.path.data.to_svg()
            )
            .unwrap();
            return self.limit();
        }
        let mut p = std::mem::take(&mut s.path);
        if p.data.is_empty() {
            return Ok(());
        }
        let color = s.rgb();
        if op == "stroke" {
            let mut m = s.ctm;
            let mut width = s.width;
            // a zero-width PostScript stroke is a device hairline.
            if width == 0. {
                width = 0.5;
                m = Affine::IDENTITY;
            }
            p.data.apply_affine(inverse(m)?);
            let cap = ["butt", "round", "square"][s.cap];
            let join = ["miter", "round", "bevel"][s.join];
            let tag = format!(
                r#"<path d="{}" transform="{}" fill="none" stroke="{color}" stroke-width="{width}" stroke-linecap="{cap}" stroke-linejoin="{join}" stroke-miterlimit="{}"{}/>"#,
                p.data.to_svg(),
                matrix(m),
                s.miter,
                s.dash
            );
            self.emit(&tag)
        } else {
            self.emit(&format!(
                r#"<path d="{}" fill="{color}" fill-rule="{rule}"/>"#,
                p.data.to_svg()
            ))
        }
    }
}
