//! graphics state, stroke parameters and colors.
use super::{
    machine::{Value::*, Vm},
    Result,
};

impl Vm<'_> {
    pub fn save(&mut self) -> Result<()> {
        let s = &self.drawing.state;
        // gsave snapshots the current path as well as the pen and clip.
        self.alloc(1024 + s.dash.len() + s.path.data.elements().len() * 64)?;
        self.drawing.saved.push(self.drawing.state.clone());
        Ok(())
    }
    pub fn restore(&mut self) -> Result<()> {
        self.drawing.state = self.drawing.saved.pop().ok_or("unmatched grestore")?;
        Ok(())
    }
    pub fn draw(&mut self, name: &str) -> Result<()> {
        match name {
            "gsave" => self.save()?,
            "grestore" => self.restore()?,
            "save" => {
                self.stack.push(Save(self.drawing.saved.len()));
                self.save()?
            }
            "restore" => {
                let Save(at) = self.pop()? else {
                    return Err("expected save object".into());
                };
                // a save object becomes invalid once its state has been popped.
                if at >= self.drawing.saved.len() {
                    return Err("invalid restore".into());
                }
                self.drawing.saved.truncate(at + 1);
                self.restore()?;
            }
            "initgraphics" => self.drawing.reset(),
            // gnuplot measures mixed-font strings by showing them on a null
            // device and reading currentpoint before grestore.
            "nulldevice" => self.drawing.state.null_device = true,
            "showpage" | "copypage" => {
                // the EPS protocol can return only a single page.
                if self.drawing.ended {
                    return Err("expected a single EPS page".into());
                }
                self.drawing.ended = true;
            }
            "setlinewidth" => self.drawing.state.width = self.num()?.abs(),
            "currentlinewidth" => self.stack.push(Num(self.drawing.state.width)),
            "setmiterlimit" => self.drawing.state.miter = self.num()?.max(1.),
            "currentmiterlimit" => self.stack.push(Num(self.drawing.state.miter)),
            "setlinecap" | "setlinejoin" => {
                let style = self.pop()?.index()?;
                // the PostScript style index selects one of three SVG keywords.
                if style > 2 {
                    return Err("invalid line style".into());
                }
                if name == "setlinecap" {
                    self.drawing.state.cap = style
                } else {
                    self.drawing.state.join = style
                }
            }
            "currentlinecap" => self.stack.push(Num(self.drawing.state.cap as f64)),
            "currentlinejoin" => self.stack.push(Num(self.drawing.state.join as f64)),
            "setdash" => {
                let phase = self.num()?;
                let id = self.pop()?.array()?;
                // a dash array is copied into every stroked path.
                self.tick(self.arrays[id].len())?;
                let values = &self.arrays[id];
                if values.len() > 256 {
                    return Err("dash pattern limit".into());
                }
                let list = values
                    .iter()
                    .map(|v| v.clone().num().map(|n| n.to_string()))
                    .collect::<Result<Vec<_>>>()?;
                self.drawing.state.dash = if list.is_empty() {
                    String::new()
                } else {
                    format!(
                        r#" stroke-dasharray="{}" stroke-dashoffset="{phase}""#,
                        list.join(" ")
                    )
                }
            }
            "setgray" => self.drawing.state.color = [self.num()?; 3],
            "setrgbcolor" => self.drawing.state.color = self.nums()?,
            "setcmykcolor" => {
                let [c, m, y, k] = self.nums()?;
                self.drawing.state.color = [c, m, y].map(|v| 1. - (v + k).min(1.));
            }
            "sethsbcolor" => {
                let [h, s, b] = self.nums()?;
                self.drawing.state.color = [0., 4., 2.].map(|n| {
                    let k = (n + h * 6.).rem_euclid(6.);
                    b * (1. - s * k.min(4. - k).clamp(0., 1.))
                });
            }
            "currentrgbcolor" => self.stack.extend(self.drawing.state.color.map(Num)),
            "currentgray" => {
                let [r, g, b] = self.drawing.state.color;
                self.stack.push(Num(0.3 * r + 0.59 * g + 0.11 * b));
            }
            "setflat" => {
                self.num()?;
            }
            "makepattern" => {
                // pattern resources can be declared in a prolog without being
                // painted. setpattern remains an explicit unsupported operation.
                self.pop()?.array()?;
                self.stack.last().ok_or("missing pattern")?.clone().dict()?;
            }
            "languagelevel" => self.stack.push(Num(1.)),
            _ => return self.geometry(name),
        }
        Ok(())
    }
}
