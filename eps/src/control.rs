//! numeric operators and procedure execution.
use super::{
    machine::{number, Value, Vm},
    Result,
};
use Value::*;

impl Vm<'_> {
    pub fn op(&mut self, op: &str) -> Result<()> {
        let v = match op {
            "exec" => {
                let body = self.pop()?;
                return self.execute(body);
            }
            "if" | "ifelse" => {
                let alt = if op == "ifelse" { Some(self.pop()?) } else { None };
                let body = self.pop()?;
                if self.pop()?.boolean()? {
                    self.execute(body)?
                } else if let Some(alt) = alt {
                    self.execute(alt)?
                }
                return Ok(());
            }
            "repeat" => {
                let body = self.pop()?;
                let n = self.pop()?.index()?;
                for _ in 0..n {
                    self.execute(body.clone())?;
                }
                return Ok(());
            }
            "for" => {
                let body = self.pop()?;
                let [mut i, step, last] = self.nums()?;
                // reject zero increments before entering a non-progressing loop.
                if step == 0. {
                    return Err("zero increment".into());
                }
                while if step > 0. { i <= last } else { i >= last } {
                    self.stack.push(Num(i));
                    self.execute(body.clone())?;
                    i += step;
                }
                return Ok(());
            }
            "forall" => {
                let body = self.pop()?;
                let src = self.pop()?;
                if let Dict(id) = src {
                    self.alloc(self.dicts[id].len() * 104)?;
                    for (k, v) in self.dicts[id].clone() {
                        self.stack.extend([Name(k), v]);
                        self.execute(body.clone())?;
                    }
                } else {
                    let n = match &src {
                        Str(v) => v.len(),
                        Array(id) => self.arrays[*id].len(),
                        Proc(v) => v.len(),
                        _ => return Err("expected container".into()),
                    };
                    for i in 0..n {
                        let v = self.get(src.clone(), Num(i as f64))?;
                        self.stack.push(v);
                        self.execute(body.clone())?;
                    }
                }
                return Ok(());
            }
            "add" | "sub" | "mul" | "div" | "idiv" | "mod" | "atan" | "exp" | "min"
            | "max" => {
                let [x, y] = self.nums()?;
                number(match op {
                    "add" => x + y,
                    "sub" => x - y,
                    "mul" => x * y,
                    "div" => x / y,
                    "idiv" => (x / y).trunc(),
                    "mod" => x % y,
                    "atan" => x.atan2(y).to_degrees().rem_euclid(360.),
                    "min" => x.min(y),
                    "max" => x.max(y),
                    _ => x.powf(y),
                })?
            }
            "abs" | "sqrt" | "neg" | "ln" | "log" | "round" | "floor" | "ceiling"
            | "cvi" | "cvr" | "truncate" | "sin" | "cos" => {
                let n = self.num()?;
                number(match op {
                    "abs" => n.abs(),
                    "sqrt" => n.sqrt(),
                    "neg" => -n,
                    "ln" => n.ln(),
                    "log" => n.log10(),
                    "round" => (n + 0.5).floor(),
                    "floor" => n.floor(),
                    "ceiling" => n.ceil(),
                    "sin" => n.to_radians().sin(),
                    "cos" => n.to_radians().cos(),
                    "cvr" => n,
                    _ => n.trunc(),
                })?
            }
            "lt" | "le" | "gt" | "ge" => {
                let [x, y] = self.nums()?;
                Bool(match op {
                    "lt" => x < y,
                    "le" => x <= y,
                    "gt" => x > y,
                    _ => x >= y,
                })
            }
            "eq" | "ne" => {
                let b = self.pop()?;
                let a = self.pop()?;
                let same = match (a, b) {
                    (Num(a), Num(b)) => a == b,
                    (Bool(a), Bool(b)) => a == b,
                    (Dict(a), Dict(b)) | (Array(a), Array(b)) => a == b,
                    (Name(a), Name(b)) | (Op(a), Op(b)) => a == b,
                    (Str(a), Str(b)) => {
                        self.tick(a.len() / 32)?;
                        a == b
                    }
                    (Null, Null) | (Mark, Mark) => true,
                    _ => false,
                };
                Bool(same == (op == "eq"))
            }
            "and" | "or" | "xor" => {
                let b = self.pop()?;
                let a = self.pop()?;
                match (a, b) {
                    (Bool(x), Bool(y)) => Bool(match op {
                        "and" => x && y,
                        "or" => x || y,
                        _ => x ^ y,
                    }),
                    (Num(x), Num(y)) => {
                        let (x, y) = (x as i32, y as i32);
                        Num(match op {
                            "and" => x & y,
                            "or" => x | y,
                            _ => x ^ y,
                        } as f64)
                    }
                    _ => return Err("expected booleans or integers".into()),
                }
            }
            "not" => match self.pop()? {
                Bool(b) => Bool(!b),
                Num(n) => Num((!(n as i32)) as f64),
                _ => return Err("expected boolean or integer".into()),
            },
            _ => return self.objects(op),
        };
        self.stack.push(v);
        Ok(())
    }
}
