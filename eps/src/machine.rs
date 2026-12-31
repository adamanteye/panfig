//! stack machine for EPS prologs and drawing programs. arrays and dictionaries
//! use indices so even cyclic PostScript objects are freed with the document.
use super::{drawing::Drawing, input::Input, Result};
use kurbo::Affine;
use std::{collections::HashMap, rc::Rc};

#[derive(Clone)]
pub(super) enum Value {
    Num(f64),
    Bool(bool),
    Name(Rc<str>),
    Op(Rc<str>),
    Str(Rc<[u8]>),
    Proc(Rc<[Value]>),
    Dict(usize),
    Array(usize),
    Mark,
    Null,
    File,
    Save(usize),
}

use Value::*;

pub(super) fn number(n: f64) -> Result<Value> {
    // the downstream renderer represents coordinates in single precision.
    if !(n as f32).is_finite() {
        return Err("EPS number out of range".into());
    }
    Ok(Num(n))
}

pub(super) type DictMap = HashMap<Rc<str>, Value>;

pub(super) struct Vm<'a> {
    pub input: Input<'a>,
    pub stack: Vec<Value>,
    pub scopes: Vec<usize>,
    pub dicts: Vec<DictMap>,
    pub arrays: Vec<Vec<Value>>,
    pub fonts: HashMap<Rc<str>, usize>,
    pub outlines: HashMap<usize, Vec<String>>,
    pub drawing: Drawing,
    pub advance: Option<(f64, f64)>,
    left: usize,
    depth: usize,
    memory: usize,
}

impl Value {
    pub fn num(self) -> Result<f64> {
        if let Num(x) = self {
            Ok(x)
        } else {
            Err("expected number".into())
        }
    }
    pub fn index(self) -> Result<usize> {
        let n = self.num()?;
        // indices can be used to size arrays or address operands.
        if n.fract() != 0. || !(0.0..=16777216.).contains(&n) {
            return Err("invalid index".into());
        }
        Ok(n as usize)
    }
    pub fn name(self) -> Result<Rc<str>> {
        match self {
            Name(n) | Op(n) => Ok(n),
            Str(b) if b.len() <= 256 => {
                Ok(std::str::from_utf8(&b).map_err(|_| "invalid name")?.into())
            }
            _ => Err("expected name".into()),
        }
    }
    pub fn boolean(self) -> Result<bool> {
        if let Bool(b) = self {
            Ok(b)
        } else {
            Err("expected boolean".into())
        }
    }
    pub fn dict(self) -> Result<usize> {
        if let Dict(d) = self {
            Ok(d)
        } else {
            Err("expected dictionary".into())
        }
    }
    pub fn array(self) -> Result<usize> {
        if let Array(d) = self {
            Ok(d)
        } else {
            Err("expected array".into())
        }
    }
    pub fn bytes(self) -> Result<Rc<[u8]>> {
        if let Str(b) = self {
            Ok(b)
        } else {
            Err("expected string".into())
        }
    }
}

impl<'a> Vm<'a> {
    pub fn new(data: &'a [u8], rect: [f64; 4], text: bool) -> Self {
        Self {
            input: Input { rest: data },
            stack: vec![],
            scopes: vec![0],
            dicts: vec![DictMap::new()],
            arrays: vec![],
            fonts: HashMap::new(),
            outlines: HashMap::new(),
            drawing: Drawing::new(rect, text),
            advance: None,
            left: 5_000_000,
            depth: 0,
            memory: 64 << 20,
        }
    }

    pub fn run(mut self) -> Result<Vec<u8>> {
        let mut tokens = 1_000_000;
        while let Some(v) = self.input.next(0, &mut tokens)? {
            self.step(v)?;
        }
        Ok(self.drawing.finish())
    }

    // charge allocations separately from instructions: a short loop can create
    // many large strings or repeatedly save an already large path.
    pub fn alloc(&mut self, n: usize) -> Result<()> {
        self.memory = self.memory.checked_sub(n).ok_or("EPS memory limit")?;
        Ok(())
    }
    pub fn tick(&mut self, n: usize) -> Result<()> {
        // even a for loop with an empty body can grow the operand stack.
        if self.stack.len() > 16384 {
            return Err("EPS stack limit".into());
        }
        self.left = self.left.checked_sub(n).ok_or("EPS instruction limit")?;
        Ok(())
    }

    pub fn pop(&mut self) -> Result<Value> {
        self.stack.pop().ok_or_else(|| "stack underflow".into())
    }
    pub fn num(&mut self) -> Result<f64> {
        self.pop()?.num()
    }
    pub fn nums<const N: usize>(&mut self) -> Result<[f64; N]> {
        let mut values = [0.; N];
        for item in values.iter_mut().rev() {
            *item = self.num()?;
        }
        Ok(values)
    }
    pub fn array(&mut self, items: Vec<Value>) -> Result<Value> {
        self.alloc(48 + items.len() * std::mem::size_of::<Value>())?;
        let id = self.arrays.len();
        self.arrays.push(items);
        Ok(Array(id))
    }
    pub fn dict(&mut self) -> Result<usize> {
        self.alloc(96)?;
        self.dicts.push(DictMap::new());
        Ok(self.dicts.len() - 1)
    }
    pub fn define(&mut self, id: usize, key: Rc<str>, value: Value) -> Result<()> {
        if !self.dicts[id].contains_key(&key) {
            self.alloc(104)?
        }
        self.dicts[id].insert(key, value);
        Ok(())
    }
    pub fn matrix(&self, id: usize) -> Result<Affine> {
        let mut m = [0.; 6];
        // PostScript matrices contain exactly six numeric coefficients.
        if self.arrays[id].len() != 6 {
            return Err("invalid matrix".into());
        }
        for (dst, src) in m.iter_mut().zip(&self.arrays[id]) {
            *dst = src.clone().num()?;
        }
        Ok(Affine::new(m))
    }
    pub fn lookup(&self, key: &str) -> Option<(usize, Value)> {
        self.scopes
            .iter()
            .rev()
            .find_map(|&i| self.dicts[i].get(key).map(|v| (i, v.clone())))
    }
    pub fn execute(&mut self, v: Value) -> Result<()> {
        // indirect names and recursive procedures both grow the host call stack.
        self.tick(1)?;
        if self.depth >= 48 {
            return Err("EPS recursion limit".into());
        }
        self.depth += 1;
        match v {
            Proc(body) => {
                for token in body.iter() {
                    self.step(token.clone())?
                }
            }
            Op(name) => self.op(&name)?,
            value => self.stack.push(value),
        }
        self.depth -= 1;
        Ok(())
    }
    fn step(&mut self, v: Value) -> Result<()> {
        self.tick(1)?;
        if let Op(name) = v {
            if let Some((_, v)) = self.lookup(&name) {
                self.execute(v)?
            } else {
                self.op(&name).map_err(|e| format!("{name}: {e}"))?
            }
        } else {
            self.stack.push(v)
        }
        Ok(())
    }
}
