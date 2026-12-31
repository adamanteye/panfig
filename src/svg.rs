//! lift representable SVG text while keeping geometry in paint-ordered SVG slices.
use super::drawing::{rectangle, Result};
use kurbo::{Affine, BezPath, Rect};
use roxmltree::Node;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use svgtypes::{Color, Transform, ViewBox};

type Element<'a> = Node<'a, 'a>;

#[derive(Clone, Copy, PartialEq)]
pub enum Origin {
    Svg,
    Tex,
}

fn opening<'a>(source: &'a str, n: Element) -> &'a str {
    // an attribute value may contain a literal '>'.
    let tag = &source[n.range()];
    let mut quote = None;
    for (i, c) in tag.char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return &tag[..=i],
            _ => (),
        }
    }
    unreachable!("parsed XML element has an opening tag")
}

fn closing(open: &str) -> String {
    let name = open[1..].split([' ', '\t', '\r', '\n', '/', '>']).next().unwrap();
    format!("</{name}>")
}

fn number(s: &str) -> Option<f64> {
    s.trim().parse().ok().filter(|v: &f64| v.is_finite())
}

fn length(s: &str) -> Option<f64> {
    let len: svgtypes::Length = s.trim().parse().ok()?;
    use svgtypes::LengthUnit::*;
    let factor = match len.unit {
        None | Px => 1.,
        Pt => 96. / 72.,
        Pc => 16.,
        In => 96.,
        Cm => 96. / 2.54,
        Mm => 96. / 25.4,
        _ => return Option::None,
    };
    Some(len.number * factor)
}

#[derive(Clone, Default)]
struct Paint<'a> {
    matrix: Affine,
    clip: Option<Rect>,
    props: HashMap<&'a str, &'a str>,
}

impl<'a> Paint<'a> {
    fn get(&self, key: &str, default: &'a str) -> &'a str {
        self.props.get(key).copied().unwrap_or(default)
    }

    fn apply(&mut self, node: Element<'a>, ignore: &[&str]) -> Option<()> {
        let mut property = |k: &'a str, v: &'a str| {
            match k {
                "color" | "fill" | "fill-opacity" | "stroke" | "font-family"
                | "font-size" | "font-weight" | "font-style" | "text-anchor"
                | "space" => {
                    self.props.insert(k, v);
                }
                // benign geometry stroke/fill hints on ancestor groups do not prevent lifting text.
                "fill-rule" | "stroke-width" | "stroke-linejoin" | "stroke-linecap"
                | "stroke-miterlimit" | "stroke-opacity" | "stroke-dasharray"
                | "stroke-dashoffset" => {}
                _ => return None,
            }
            Some(())
        };
        for a in node.attributes() {
            // editor metadata does not participate in SVG painting.
            if matches!(
                a.namespace(),
                Some(
                    "http://www.inkscape.org/namespaces/inkscape"
                        | "http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd"
                )
            ) {
                continue;
            }
            match a.name() {
                "id" | "style" => (),
                "transform" => {
                    let t: Transform = a.value().parse().ok()?;
                    self.matrix *= Affine::new([t.a, t.b, t.c, t.d, t.e, t.f]);
                }
                k if ignore.contains(&k) => (),
                k => property(k, a.value())?,
            }
        }
        for decl in node
            .attribute("style")
            .unwrap_or("")
            .split(';')
            .filter(|s| !s.trim().is_empty())
        {
            let (k, v) = decl.split_once(':')?;
            property(k.trim(), v.trim())?;
        }
        Some(())
    }

    fn color(&self, key: &str, default: &'a str) -> Option<Color> {
        let s = self.get(key, default);
        (if s == "currentColor" { self.get("color", "black") } else { s })
            .parse()
            .ok()
    }

    // place-box applies scale, horizontal skew and rotation, in that order.
    // gnuplot creates Symbol-Oblique by shearing the font matrix.
    fn placement(&self) -> Option<[f64; 4]> {
        let [a, b, c, d, _, _] = self.matrix.as_coeffs();
        let sx = a.hypot(b);
        let sy = self.matrix.determinant() / sx;
        let shear = (a * c + b * d) / (sx * sy);
        // singular transforms cannot produce a finite native text or image box.
        if !sy.is_finite() || !shear.is_finite() {
            return None;
        }
        let shear = if shear.abs() < 1e-12 { 0. } else { shear };
        Some([sx, sy, shear, b.atan2(a).to_degrees()])
    }
}

fn text_layer<'a>(n: Element<'a>, mut paint: Paint<'a>, origin: Origin) -> Option<Value> {
    paint.apply(n, &["x", "y", "data-panfig-label"])?;
    // a positioned tspan is common in single-line Inkscape labels.
    let span = n.first_element_child().filter(|c| {
        c.has_tag_name("tspan")
            && n.last_element_child() == Some(*c)
            && n.children()
                .all(|s| !s.is_text() || s.text().unwrap_or("").trim().is_empty())
    });
    let marker = n.attribute("data-panfig-label").filter(|_| origin == Origin::Tex);
    let span = span.filter(|_| marker.is_none());
    if let Some(span) = span {
        if span.has_attribute("transform") {
            return None;
        }
        paint.apply(span, &["x", "y"])?;
    }
    let coord = |key| {
        span.and_then(|s| s.attribute(key))
            .or_else(|| n.attribute(key))
            .unwrap_or("0")
    };
    let x = length(coord("x"))?;
    let y = length(coord("y"))?;
    let [sx, sy, shear, angle] = paint.placement()?;
    // outlined text requires SVG's stroke painter.
    if paint.get("stroke", "none") != "none" {
        return None;
    }
    let pt = paint.matrix * kurbo::Point::new(x, y);
    let at = [pt.x, pt.y];
    let c = paint.color("fill", "black")?;
    let alpha =
        f64::from(c.alpha) * number(paint.get("fill-opacity", "1"))?.clamp(0., 1.);
    let color = [c.red, c.green, c.blue, alpha.round() as u8];
    if let Some(id) = marker {
        // TeX rounds image sizes to scaled points before emitting the placement.
        let snap = |s: f64| if (s - 1.).abs() < 0.001 { 1. } else { s };
        return Some(json!({
            "kind": "host-text",
            "id": id,
            "at": at,
            "color": color,
            "scale": [snap(sx), snap(sy)],
            "shear": shear,
            "angle": angle,
        }));
    }
    let n = span.unwrap_or(n);
    if n.children().any(|n| n.is_element()) {
        return None;
    }
    let raw: String = n
        .children()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .collect();
    let text = if paint.get("space", "default") == "preserve" {
        raw.replace(['\t', '\r', '\n'], " ")
    } else {
        raw.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
    };
    let anchor = match paint.get("text-anchor", "start") {
        "start" => "base-west",
        "middle" => "base",
        "end" => "base-east",
        _ => return None,
    };
    let bold = match paint.get("font-weight", "normal") {
        "bold" | "700" => true,
        "normal" | "400" => false,
        _ => return None,
    };
    let italic = match paint.get("font-style", "normal") {
        "italic" => true,
        "normal" => false,
        _ => return None,
    };
    let size = length(paint.get("font-size", "16"))? * sx;
    if size <= 0. {
        return None;
    }
    let font = paint.props.get("font-family").map(|s| {
        s.split(',')
            .map(|s| s.trim().trim_matches(['\'', '"']))
            .collect::<Vec<_>>()
    });
    Some(json!({
        "kind": "text",
        "at": at,
        "anchor": anchor,
        "scale": [1., sy / sx],
        "shear": shear,
        "angle": angle,
        "runs": [{"text": text, "bold": bold, "italic": italic, "fill": color}],
        "size": size,
        "font": font,
    }))
}

fn has_labels(n: Element, origin: Origin) -> bool {
    n.descendants().any(|d| {
        d.has_tag_name("text")
            || (origin == Origin::Tex
                && d.has_tag_name("image")
                && d.has_attribute("data-panfig-eps"))
    })
}

// the TeX driver puts the original file key on an otherwise drawable SVG image.
// express its placement in the same units as a native PGF image layer.
fn embedded_eps<'a>(n: Element<'a>, mut paint: Paint<'a>) -> Option<Value> {
    let file = n.attribute("data-panfig-eps")?;
    paint.apply(
        n,
        &["data-panfig-eps", "x", "y", "width", "height", "preserveAspectRatio", "href"],
    )?;
    let coord = |key| length(n.attribute(key)?);
    let at = paint.matrix * kurbo::Point::new(coord("x")?, coord("y")?);
    let [sx, sy, shear, angle] = paint.placement()?;
    let (width, height) = (coord("width")?, coord("height")?);
    // the host needs positive intrinsic dimensions to scale an EPS viewport.
    if width <= 0. || height <= 0. {
        return None;
    }
    Some(json!({
        "kind": "image",
        "file": file,
        "width": width, "height": height,
        "at": [at.x, at.y], "anchor": "north-west",
        "angle": angle, "scale": [sx, sy], "shear": shear,
    }))
}

fn clip_rectangle(n: Element) -> Option<Rect> {
    // other coordinate systems, transforms and composite paths require SVG clipping.
    if n.attributes().any(|a| a.name() != "id") {
        return None;
    }
    let mut children = n.children().filter(Node::is_element);
    let child = children.next()?;
    if children.next().is_some()
        || child.attributes().any(|a| {
            !matches!(a.name(), "d" | "clip-rule" | "x" | "y" | "width" | "height" | "id")
        })
    {
        return None;
    }
    match child.tag_name().name() {
        "path" => {
            let mut p = BezPath::new();
            for el in svgtypes::SimplifyingPathParser::from(child.attribute("d")?) {
                use svgtypes::SimplePathSegment::*;
                match el.ok()? {
                    MoveTo { x, y } => p.move_to((x, y)),
                    LineTo { x, y } if !p.elements().is_empty() => p.line_to((x, y)),
                    ClosePath if !p.elements().is_empty() => p.close_path(),
                    _ => return None,
                }
            }
            rectangle(&p)
        }
        "rect" => {
            let dim = |k| length(child.attribute(k).unwrap_or("0"));
            let (x, y, w, h) = (dim("x")?, dim("y")?, dim("width")?, dim("height")?);
            (w >= 0. && h >= 0.).then(|| Rect::new(x, y, x + w, y + h))
        }
        _ => None,
    }
}

// consecutive SVG elements share ancestor wrappers and the original definitions.
struct Slices<'a> {
    source: &'a str,
    root: Element<'a>,
    defs: String,
    clips: HashMap<&'a str, Rect>,
    groups: Vec<Element<'a>>,
    body: String,
    layers: Vec<Value>,
    rect: [f64; 4],
}

impl<'a> Slices<'a> {
    fn groups(&mut self, groups: &[Element<'a>]) {
        let common = groups.iter().zip(&self.groups).take_while(|(a, b)| a == b).count();
        for old in self.groups.drain(common..).rev() {
            self.body.push_str(&closing(opening(self.source, old)));
        }
        for &g in &groups[common..] {
            self.body.push_str(opening(self.source, g));
            self.groups.push(g);
        }
    }
    fn fallback(&mut self, groups: &[Element<'a>], n: Element) {
        self.groups(groups);
        self.body.push_str(&self.source[n.range()]);
    }
    fn flush(&mut self) {
        if self.body.is_empty() {
            return;
        }
        self.groups(&[]);
        let root = opening(self.source, self.root);
        let svg = format!("{}{}{}{}", root, self.defs, self.body, closing(root));
        self.layers
            .push(json!({"kind": "svg", "rect": self.rect, "svg": svg}));
        self.body.clear();
    }
    fn walk(
        &mut self,
        n: Element<'a>,
        groups: &mut Vec<Element<'a>>,
        paint: &Paint<'a>,
        origin: Origin,
    ) {
        if n.has_tag_name("clipPath") {
            if let (Some(id), Some(rect)) = (n.attribute("id"), clip_rectangle(n)) {
                self.clips.insert(id, rect);
            }
            for &g in groups.iter() {
                self.defs.push_str(opening(self.source, g));
            }
            self.defs.push_str(&self.source[n.range()]);
            for &g in groups.iter().rev() {
                self.defs.push_str(&closing(opening(self.source, g)));
            }
            return;
        }
        if !has_labels(n, origin) {
            self.fallback(groups, n);
            return;
        }
        if n.has_tag_name("g") && groups.len() < 128 {
            let mut next = paint.clone();
            let clip = n
                .attribute("clip-path")
                .and_then(|v| v.trim().strip_prefix("url(#")?.strip_suffix(')'))
                .and_then(|id| self.clips.get(id));
            let ignore: &[&str] = if clip.is_some() { &["clip-path"] } else { &[] };
            if next.apply(n, ignore).is_some() {
                if let Some(&rect) = clip {
                    // clips are in the referencing group's user coordinates.
                    // a rotated or skewed box cannot be clipped by its bounding box.
                    let [a, b, c, d, _, _] = next.matrix.as_coeffs();
                    if !(a == 0. && d == 0. || b == 0. && c == 0.) {
                        self.fallback(groups, n);
                        return;
                    }
                    let rect = next.matrix.transform_rect_bbox(rect);
                    next.clip = Some(next.clip.map_or(rect, |r| r.intersect(rect)));
                }
                groups.push(n);
                for child in n.children().filter(Node::is_element) {
                    self.walk(child, groups, &next, origin);
                }
                groups.pop();
                return;
            }
        }
        let layer = match n.tag_name().name() {
            "text" => text_layer(n, paint.clone(), origin),
            "image" if origin == Origin::Tex => embedded_eps(n, paint.clone()),
            _ => None,
        };
        if let Some(mut layer) = layer {
            if let Some(rect) = paint.clip {
                if rect.is_zero_area() {
                    return;
                }
                // the outer canvas already clips the entire viewport.
                if rect.x0 > 0.
                    || rect.y0 > 0.
                    || rect.x1 < self.rect[2]
                    || rect.y1 < self.rect[3]
                {
                    layer["clip"] =
                        json!([rect.x0, rect.y0, rect.width(), rect.height()]);
                }
            }
            self.flush();
            self.layers.push(layer);
            return;
        }
        self.fallback(groups, n);
    }
}

pub fn read(source: &str, origin: Origin) -> Result<Vec<u8>> {
    let doc = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .map_err(|e| format!("invalid SVG: {e}"))?;
    let root = doc.root_element();
    if !root.has_tag_name("svg") {
        return Err("expected an SVG root element".into());
    }
    let vb = root
        .attribute("viewBox")
        .map(str::parse::<ViewBox>)
        .transpose()
        .map_err(|_| "invalid SVG viewBox")?;
    let physical = |key| root.attribute(key).and_then(length).map(|v| v * 0.75);
    let (w, h) = match (physical("width"), physical("height"), vb.as_ref()) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(v)) => (w, w * v.h / v.w),
        (None, Some(h), Some(v)) => (h * v.w / v.h, h),
        (None, None, Some(v)) => (v.w * 0.75, v.h * 0.75),
        (w, h, None) => (w.unwrap_or(225.), h.unwrap_or(112.5)),
    };
    if ![w, h].iter().all(|v| v.is_finite() && *v > 0.) {
        return Err("invalid intrinsic dimensions for SVG".into());
    }
    let viewport = [0., 0., w, h];
    // Typst already owns these bytes. only serialize SVG fragments when slicing.
    let whole = || {
        super::json(&json!({
            "viewport": viewport,
            "layers": [{"kind": "source", "rect": viewport}],
        }))
    };
    if !has_labels(root, origin) {
        return whole();
    }
    let mut paint = Paint::default();
    // preserve global CSS, entity declarations and references to painted elements as one SVG.
    let defs: Vec<_> = root.children().filter(|n| n.has_tag_name("defs")).collect();
    let ids: HashSet<_> = defs
        .iter()
        .flat_map(|d| d.descendants())
        .filter_map(|n| n.attribute("id"))
        .collect();
    for n in root.descendants().filter(Node::is_element) {
        if (matches!(
            n.tag_name().name(),
            "mask"
                | "linearGradient"
                | "radialGradient"
                | "filter"
                | "pattern"
                | "marker"
                | "defs"
        ) && !defs.iter().any(|d| n.ancestors().any(|p| p == *d)))
            || n.has_tag_name("style")
            || n.attributes().any(|a| {
                a.name() == "href"
                    && a.value().strip_prefix('#').is_some_and(|id| !ids.contains(id))
            })
        {
            return whole();
        }
    }
    if source.contains("<!ENTITY")
        || source.contains("mix-blend-mode")
        || source.contains("BackgroundImage")
        || source.contains("BackgroundAlpha")
        || paint
            .apply(
                root,
                &["width", "height", "viewBox", "version", "preserveAspectRatio"],
            )
            .is_none()
        || root.attribute("transform").is_some()
    {
        return whole();
    }
    paint.matrix = if let Some(v) = vb {
        let (sx, sy) = (w / v.w, h / v.h);
        let align = root.attribute("preserveAspectRatio").unwrap_or("xMidYMid meet");
        let (sx, sy) = match align.trim() {
            "none" => (sx, sy),
            "xMidYMid" | "xMidYMid meet" => (sx.min(sy), sx.min(sy)),
            _ => return whole(),
        };
        Affine::new([
            sx,
            0.,
            0.,
            sy,
            (w - v.w * sx) / 2. - v.x * sx,
            (h - v.h * sy) / 2. - v.y * sy,
        ])
    } else {
        Affine::scale(0.75)
    };
    let mut slices = Slices {
        source,
        root,
        rect: viewport,
        defs: defs.iter().map(|d| &source[d.range()]).collect(),
        clips: HashMap::new(),
        groups: Vec::new(),
        body: String::new(),
        layers: Vec::new(),
    };
    for n in root.children().filter(Node::is_element) {
        if n.tag_name().namespace() == root.tag_name().namespace()
            && !matches!(n.tag_name().name(), "defs" | "metadata" | "title" | "desc")
        {
            slices.walk(n, &mut Vec::new(), &paint, origin);
        }
    }
    slices.flush();
    super::json(&json!({"viewport": viewport, "layers": slices.layers}))
}
