//! EPS framing and PostScript tokens. keep the source cursor live for image data.
use super::{Result, Value};
use std::rc::Rc;

pub(super) fn page(data: &[u8]) -> Result<(&[u8], [f64; 4])> {
    // the DOS header gives byte offsets into the entire file, including previews.
    let data = if data.starts_with(&[0xc5, 0xd0, 0xd3, 0xc6]) {
        let word = |at| {
            data.get(at..at + 4)
                .map(|s| u32::from_le_bytes(s.try_into().unwrap()) as usize)
                .ok_or("truncated EPS header")
        };
        let start = word(4)?;
        data.get(start..start.saturating_add(word(8)?))
            .ok_or("invalid EPS section")?
    } else {
        data
    };
    let mut lines = data.split(|c| matches!(c, b'\r' | b'\n'));
    // don't execute an arbitrary PostScript file as a single figure.
    let header = lines.next().unwrap_or_default();
    if !header.starts_with(b"%!PS-Adobe-") || !header.windows(4).any(|s| s == b"EPSF") {
        return Err("expected an EPSF header and %%BoundingBox".into());
    }
    let (mut bounds, mut hires) = (None, None);
    let mut nested = 0usize;
    for line in lines {
        if line.starts_with(b"%%BeginDocument") {
            nested += 1;
        }
        if line.starts_with(b"%%EndDocument") {
            nested = nested.saturating_sub(1);
        }
        // nested documents have independent bounds. leave (atend) open for the trailer.
        if nested != 0 {
            continue;
        }
        let (slot, raw) = if let Some(s) = line.strip_prefix(b"%%BoundingBox:") {
            (&mut bounds, s)
        } else if let Some(s) = line.strip_prefix(b"%%HiResBoundingBox:") {
            (&mut hires, s)
        } else {
            continue;
        };
        let s = std::str::from_utf8(raw).map_err(|_| "invalid EPS bounding box")?;
        if slot.is_some() || s.trim() == "(atend)" {
            continue;
        }
        let mut nums = s.split_ascii_whitespace();
        let mut rect = [0.0_f64; 4];
        for coord in &mut rect {
            *coord = nums
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or("invalid EPS bounding box")?;
        }
        *slot = Some(rect);
    }
    let rect @ [x, y, r, t] =
        hires.or(bounds).ok_or("expected an EPSF header and %%BoundingBox")?;
    // the SVG viewport needs finite, positive extents. cap rasterization by downstream renderers.
    if !rect.iter().all(|v| v.is_finite())
        || r <= x
        || t <= y
        || (r - x).ceil() * (t - y).ceil() > 16777216.
    {
        return Err("invalid or oversized EPS bounding box".into());
    }
    Ok((data, rect))
}

pub(super) struct Input<'a> {
    pub rest: &'a [u8],
}

fn space(c: u8) -> bool {
    c.is_ascii_whitespace() || c == 0
}
fn delim(c: u8) -> bool {
    space(c) || b"(){}[]<>/%".contains(&c)
}

impl Input<'_> {
    fn take(&mut self) -> Result<u8> {
        let (&c, rest) = self.rest.split_first().ok_or("unexpected end of EPS")?;
        self.rest = rest;
        Ok(c)
    }

    fn string(&mut self) -> Result<Vec<u8>> {
        let (mut out, mut depth) = (Vec::new(), 1);
        loop {
            let mut c = self.take()?;
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(out);
                    }
                }
                b'\\' => {
                    c = self.take()?;
                    c = match c {
                        b'n' => 10,
                        b'r' => 13,
                        b't' => 9,
                        b'b' => 8,
                        b'f' => 12,
                        b'\n' => continue,
                        b'\r' => {
                            self.rest =
                                self.rest.strip_prefix(b"\n").unwrap_or(self.rest);
                            continue;
                        }
                        b'0'..=b'7' => {
                            let mut n = c - b'0';
                            for _ in 0..2 {
                                if !matches!(self.rest.first(), Some(b'0'..=b'7')) {
                                    break;
                                }
                                n = (n << 3) | (self.take()? - b'0');
                            }
                            n
                        }
                        _ => c,
                    }
                }
                _ => {}
            }
            out.push(c);
        }
    }

    pub fn hex(&mut self, len: Option<usize>) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut high = None;
        while Some(bytes.len()) != len {
            let c = self.take()?;
            if space(c) {
                continue;
            }
            if c == b'>' && len.is_none() {
                if let Some(n) = high {
                    bytes.push(n << 4);
                }
                break;
            }
            let n = (c as char).to_digit(16).ok_or("invalid EPS hex string")? as u8;
            match high.take() {
                Some(h) => bytes.push((h << 4) | n),
                None => high = Some(n),
            }
        }
        Ok(bytes)
    }

    pub fn next(&mut self, depth: usize, left: &mut usize) -> Result<Option<Value>> {
        use Value::*;
        let c = loop {
            let Some(&c) = self.rest.first() else {
                return if depth == 0 {
                    Ok(None)
                } else {
                    Err("unterminated procedure".into())
                };
            };
            self.rest = &self.rest[1..];
            if c == b'%' {
                let n = self
                    .rest
                    .iter()
                    .position(|b| matches!(b, b'\n' | b'\r'))
                    .unwrap_or(self.rest.len());
                self.rest = &self.rest[n..];
            } else if !space(c) {
                break c;
            }
        };
        // procedures are parsed before execution, so bound their depth and token count independently.
        *left = left.checked_sub(1).ok_or("EPS token limit")?;
        Ok(Some(match c {
            b'{' => {
                if depth >= 48 {
                    return Err("EPS procedure nesting limit".into());
                }
                let mut body = Vec::new();
                while let Some(t) = self.next(depth + 1, left)? {
                    body.push(t);
                }
                Proc(body.into())
            }
            b'}' if depth > 0 => return Ok(None),
            b'}' | b')' => return Err("unexpected closing delimiter".into()),
            b'(' => Str(self.string()?.into()),
            b'<' | b'>' if self.rest.first() == Some(&c) => {
                self.take()?;
                Op(if c == b'<' { "<<" } else { ">>" }.into())
            }
            b'<' => Str(self.hex(None)?.into()),
            b'[' | b']' => Op(if c == b'[' { "[" } else { "]" }.into()),
            _ => {
                let n =
                    self.rest.iter().position(|&b| delim(b)).unwrap_or(self.rest.len());
                // a bounded name keeps lookup and error messages cheap inside loops.
                if n > 255 {
                    return Err("EPS name limit".into());
                }
                let mut name = Vec::with_capacity(n + 1);
                if c != b'/' {
                    name.push(c);
                }
                name.extend_from_slice(&self.rest[..n]);
                self.rest = &self.rest[n..];
                let s =
                    std::str::from_utf8(&name).map_err(|_| "invalid PostScript name")?;
                if c == b'/' {
                    Name(Rc::from(s))
                } else if let Ok(x) = s.parse::<f64>() {
                    super::number(x)?
                } else {
                    Op(Rc::from(s))
                }
            }
        }))
    }
}
