//! unfiltered grayscale and interleaved RGB image data, including readhexstring
//! source procedures emitted by Matplotlib.
use super::{
    drawing::{inverse, matrix},
    machine::{Value::*, Vm},
    Result,
};
use base64::{engine::general_purpose::STANDARD, Engine};

impl Vm<'_> {
    pub fn image(&mut self, name: &str) -> Result<()> {
        let channels = match name {
            "currentfile" => {
                self.stack.push(File);
                return Ok(());
            }
            "readhexstring" => {
                let len = self.pop()?.bytes()?.len();
                // the only stream exposed to PostScript is the input cursor.
                if !matches!(self.pop()?, File) {
                    return Err("expected currentfile".into());
                }
                self.alloc(len + 24)?;
                let data = self.input.hex(Some(len))?;
                self.stack.extend([Str(data.into()), Bool(true)]);
                return Ok(());
            }
            "colorimage" => {
                let channels = self.pop()?.index()?;
                // separate planes and CMYK require a different stream layout.
                if self.pop()?.boolean()? || channels != 3 {
                    return Err("expected interleaved RGB".into());
                }
                channels
            }
            "image" => 1,
            _ => return Err(format!("unsupported PostScript operator {name}")),
        };
        let source = self.pop()?;
        let matrix_id = self.pop()?.array()?;
        let ctm = self.drawing.state.ctm * inverse(self.matrix(matrix_id)?)?;
        let bits = self.pop()?.index()?;
        let height = self.pop()?.index()?;
        let width = self.pop()?.index()?;
        // bound the decoded raster before allocating or invoking the source procedure.
        let len = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(channels))
            .ok_or("image overflow")?;
        if len == 0 || len > 16 << 20 || bits != 8 {
            return Err("expected a bounded 8-bit image".into());
        }
        self.alloc(len * 2)?;
        let mut buf = Vec::with_capacity(len);
        while buf.len() < len {
            self.execute(source.clone())?;
            let chunk = self.pop()?.bytes()?;
            // continuing without input would repeat the source indefinitely.
            if chunk.is_empty() {
                return Err("empty image data".into());
            }
            buf.extend_from_slice(&chunk[..chunk.len().min(len - buf.len())]);
        }
        let mut data = Vec::new();
        let mut png = png::Encoder::new(&mut data, width as u32, height as u32);
        png.set_color(if channels == 3 {
            png::ColorType::Rgb
        } else {
            png::ColorType::Grayscale
        });
        png.set_compression(png::Compression::Fast);
        png.write_header()
            .and_then(|mut w| w.write_image_data(&buf))
            .map_err(|e| e.to_string())?;
        let payload = STANDARD.encode(data);
        let transform = matrix(ctm);
        self.drawing.emit(&format!(r#"<image transform="{transform}" width="{width}" height="{height}" preserveAspectRatio="none" xlink:href="data:image/png;base64,{payload}"/>"#))
    }
}
