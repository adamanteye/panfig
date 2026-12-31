//! PostScript operands and composite objects.
use super::{
    machine::{Value, Vm},
    Result,
};
use Value::*;

impl Vm<'_> {
    fn mark(&self) -> Result<usize> {
        self.stack
            .iter()
            .rposition(|v| matches!(v, Mark))
            .ok_or_else(|| "missing mark".into())
    }
    pub fn get(&self, container: Value, key: Value) -> Result<Value> {
        let v = match container {
            Dict(i) => {
                let key = key.name()?;
                self.dicts[i]
                    .get(&key)
                    .cloned()
                    .or_else(|| (i == 0 && &*key == "cleartomark").then_some(Op(key)))
            }
            Array(i) => self.arrays[i].get(key.index()?).cloned(),
            Proc(p) => p.get(key.index()?).cloned(),
            Str(s) => s.get(key.index()?).map(|&b| Num(b.into())),
            _ => return Err("expected container".into()),
        };
        v.ok_or_else(|| "undefined key or invalid index".into())
    }
    fn length(&self, v: &Value) -> Result<usize> {
        Ok(match v {
            Str(s) => s.len(),
            Name(s) | Op(s) => s.len(),
            Array(i) => self.arrays[*i].len(),
            Proc(p) => p.len(),
            Dict(i) => self.dicts[*i].len(),
            _ => return Err("expected container".into()),
        })
    }

    pub fn objects(&mut self, name: &str) -> Result<()> {
        let val = match name {
            "true" | "false" => Bool(name == "true"),
            "null" => Null,
            "pop" => {
                self.pop()?;
                return Ok(());
            }
            "clear" => {
                self.stack.clear();
                return Ok(());
            }
            "count" => Num(self.stack.len() as f64),
            "dup" => self.stack.last().ok_or("stack underflow")?.clone(),
            "exch" => {
                let a = self.pop()?;
                let b = self.pop()?;
                self.stack.push(a);
                b
            }
            "index" => {
                let n = self.pop()?.index()?;
                self.stack.iter().rev().nth(n).ok_or("stack underflow")?.clone()
            }
            "roll" => {
                let rot = self.num()? as i64;
                let n = self.pop()?.index()?;
                self.tick(n)?;
                let start = self.stack.len().checked_sub(n).ok_or("stack underflow")?;
                if n > 0 {
                    self.stack[start..].rotate_right(rot.rem_euclid(n as i64) as usize);
                }
                return Ok(());
            }
            "copy" => {
                let dst = self.pop()?;
                if let Dict(id) = dst {
                    let src = self.pop()?.dict()?;
                    self.alloc(self.dicts[src].len() * 104)?;
                    let items = self.dicts[src].clone();
                    self.dicts[id].extend(items);
                    dst
                } else {
                    let n = dst.index()?;
                    self.tick(n)?;
                    let start =
                        self.stack.len().checked_sub(n).ok_or("stack underflow")?;
                    self.stack.extend_from_within(start..);
                    return Ok(());
                }
            }
            "[" | "<<" | "mark" => Mark,
            "cleartomark" => {
                let n = self.mark()?;
                self.stack.truncate(n);
                return Ok(());
            }
            "counttomark" => Num((self.stack.len() - self.mark()? - 1) as f64),
            "]" | ">>" => {
                let start = self.mark()?;
                let items = self.stack.split_off(start + 1);
                self.stack.pop();
                if name == "]" {
                    self.array(items)?
                } else {
                    let id = self.dict()?;
                    let mut items = items.into_iter();
                    while let Some(key) = items.next() {
                        self.define(
                            id,
                            key.name()?,
                            items.next().ok_or("missing value")?,
                        )?;
                    }
                    Dict(id)
                }
            }
            "array" => {
                let n = self.pop()?.index()?;
                // bound the allocation before materializing the null entries.
                if n > 65536 {
                    return Err("array limit".into());
                }
                self.array(vec![Null; n])?
            }
            "string" => {
                let n = self.pop()?.index()?;
                self.alloc(n + 24)?;
                Str(vec![0; n].into())
            }
            "aload" | "astore" => {
                let id = self.pop()?.array()?;
                let n = self.arrays[id].len();
                self.tick(n)?;
                if name == "astore" {
                    let start =
                        self.stack.len().checked_sub(n).ok_or("stack underflow")?;
                    self.arrays[id] = self.stack.split_off(start);
                } else {
                    self.stack.extend_from_slice(&self.arrays[id]);
                }
                Array(id)
            }
            "dict" => {
                self.pop()?.index()?;
                Dict(self.dict()?)
            }
            "begin" => {
                let id = self.pop()?.dict()?;
                // lookup scans the active dictionary stack on every instruction.
                if self.scopes.len() >= 64 {
                    return Err("dictionary stack limit".into());
                }
                self.scopes.push(id);
                return Ok(());
            }
            "end" => {
                // the bottom dictionary is the permanent user dictionary.
                if self.scopes.len() == 1 {
                    return Err("dictionary stack underflow".into());
                }
                self.scopes.pop();
                return Ok(());
            }
            "currentdict" => Dict(*self.scopes.last().unwrap()),
            "systemdict" | "userdict" => Dict(0),
            "def" | "store" => {
                let v = self.pop()?;
                let key = self.pop()?.name()?;
                let mut id = *self.scopes.last().unwrap();
                if name == "store" {
                    if let Some((index, _)) = self.lookup(&key) {
                        id = index
                    }
                }
                return self.define(id, key, v);
            }
            "where" | "load" => {
                let key = self.pop()?.name()?;
                let entry = self.lookup(&key);
                if name == "load" {
                    entry.map(|(_, v)| v).unwrap_or(Op(key))
                } else if let Some((id, _)) = entry {
                    self.stack.push(Dict(id));
                    Bool(true)
                } else {
                    Bool(false)
                }
            }
            "get" | "known" => {
                let k = self.pop()?;
                let v = self.pop()?;
                if name == "known" {
                    Bool(self.dicts[v.dict()?].contains_key(&k.name()?))
                } else {
                    self.get(v, k)?
                }
            }
            "put" => {
                let v = self.pop()?;
                let k = self.pop()?;
                match self.pop()? {
                    Dict(id) => self.define(id, k.name()?, v)?,
                    Array(id) => {
                        *self.arrays[id].get_mut(k.index()?).ok_or("invalid index")? = v
                    }
                    _ => return Err("expected array or dictionary".into()),
                }
                return Ok(());
            }
            "length" => {
                let v = self.pop()?;
                Num(self.length(&v)? as f64)
            }
            "type" => Name(
                match self.pop()? {
                    Str(_) => "stringtype",
                    Array(_) | Proc(_) => "arraytype",
                    Dict(_) => "dicttype",
                    Name(_) | Op(_) => "nametype",
                    Bool(_) => "booleantype",
                    Num(n) if n.fract() == 0. => "integertype",
                    Num(_) => "realtype",
                    File => "filetype",
                    Save(_) => "savetype",
                    Mark => "marktype",
                    Null => "nulltype",
                }
                .into(),
            ),
            "cvn" => Name(self.pop()?.name()?),
            "bind" | "readonly" | "executeonly" | "noaccess" => return Ok(()),
            _ => return self.draw(name),
        };
        self.stack.push(val);
        Ok(())
    }
}
