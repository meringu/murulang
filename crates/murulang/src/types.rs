//! Types, and the unification that infers them.

use std::fmt;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    I32,
    I64,
    F32,
    F64,
    Bool,
    Bytes,
    /// Without parts, this is `()`, the type of nothing.
    Tuple(Vec<Ty>),
    List(Box<Ty>),
    /// A type with cases: its place in the list of them, its name, and its arguments.
    Data(usize, Rc<str>, Vec<Ty>),
    Fn(Box<FnTy>),
    /// A type that the caller of a function chooses.
    Param(u8),
    /// Not known yet; an index into `Solver::vars`.
    Var(usize),
}

impl Ty {
    pub fn from_name(name: &str) -> Option<Ty> {
        Some(match name {
            "i32" => Ty::I32,
            "i64" => Ty::I64,
            "f32" => Ty::F32,
            "f64" => Ty::F64,
            "bool" => Ty::Bool,
            "bytes" => Ty::Bytes,
            _ => return None,
        })
    }

    pub fn unit() -> Ty {
        Ty::Tuple(vec![])
    }

    /// The types this one is made of.
    pub fn parts(&self) -> Vec<&Ty> {
        match self {
            Ty::Tuple(parts) | Ty::Data(_, _, parts) => parts.iter().collect(),
            Ty::List(t) => vec![t],
            Ty::Fn(f) => f.params.iter().flatten().chain([&f.result]).collect(),
            _ => vec![],
        }
    }

    /// The same type with each part replaced.
    pub fn map(&self, f: &mut dyn FnMut(&Ty) -> Ty) -> Ty {
        match self {
            Ty::Tuple(parts) => Ty::Tuple(parts.iter().map(f).collect()),
            Ty::Data(id, name, args) => Ty::Data(*id, name.clone(), args.iter().map(f).collect()),
            Ty::List(t) => Ty::List(Box::new(f(t))),
            Ty::Fn(t) => Ty::Fn(Box::new(t.map(f))),
            t => t.clone(),
        }
    }

    pub fn any(&self, test: &dyn Fn(&Ty) -> bool) -> bool {
        test(self) || self.parts().into_iter().any(|p| p.any(test))
    }

    /// Replaces type parameters by the types chosen for them.
    pub fn with(&self, names: &[u8], types: &[Ty]) -> Ty {
        match self {
            Ty::Param(p) => names.iter().position(|n| n == p).map_or(self.clone(), |i| types[i].clone()),
            t if names.is_empty() => t.clone(),
            t => t.map(&mut |p| p.with(names, types)),
        }
    }

    /// The type parameters in it, in order.
    pub fn params(&self, out: &mut Vec<u8>) {
        if let Ty::Param(p) = self
            && !out.contains(p)
        {
            out.push(*p);
        }
        self.parts().into_iter().for_each(|p| p.params(out));
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Ty::I32 => f.write_str("i32"),
            Ty::I64 => f.write_str("i64"),
            Ty::F32 => f.write_str("f32"),
            Ty::F64 => f.write_str("f64"),
            Ty::Bool => f.write_str("bool"),
            Ty::Bytes => f.write_str("bytes"),
            Ty::Tuple(parts) => write!(f, "({})", list(parts)),
            Ty::List(t) => write!(f, "[{t}]"),
            Ty::Data(_, name, args) if args.is_empty() => f.write_str(name),
            Ty::Data(_, name, args) => write!(f, "{name}({})", list(args)),
            Ty::Fn(t) if t.effect => f.write_str(&t.to_string().replacen(" -> ", " ->! ", 1)),
            Ty::Fn(t) => write!(f, "{t}"),
            Ty::Param(p) => write!(f, "{}", *p as char),
            Ty::Var(_) => f.write_str("_"),
        }
    }
}

fn list(tys: &[Ty]) -> String {
    tys.iter().map(Ty::to_string).collect::<Vec<_>>().join(", ")
}

/// The type of a function. `params` is None for a constant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FnTy {
    pub params: Option<Vec<Ty>>,
    pub result: Ty,
    /// Calling it does something, besides giving a result.
    pub effect: bool,
}

impl FnTy {
    pub fn map(&self, f: &mut dyn FnMut(&Ty) -> Ty) -> FnTy {
        let params = self.params.as_ref().map(|p| p.iter().map(&mut *f).collect());
        FnTy { params, result: f(&self.result), effect: self.effect }
    }

    /// The type parameters in it, in order.
    pub fn generics(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.params.iter().flatten().chain([&self.result]).for_each(|t| t.params(&mut out));
        out
    }
}

/// A type with cases.
#[derive(Debug, Clone)]
pub struct Data {
    pub name: Rc<str>,
    pub params: Vec<u8>,
    pub cases: Vec<(String, Vec<Ty>)>,
    /// The names of the only case's fields, if they have any.
    pub names: Vec<String>,
    /// Whether a value can hold another of the same type directly. Those live in memory.
    pub recursive: bool,
}

impl fmt::Display for FnTy {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.params {
            None => {}
            Some(p) if p.len() == 1 && !matches!(&p[0], Ty::Tuple(t) if !t.is_empty()) => {
                if matches!(p[0], Ty::Fn(_)) {
                    write!(f, "({}) -> ", p[0])?
                } else {
                    write!(f, "{} -> ", p[0])?
                }
            }
            Some(p) => write!(f, "({}) -> ", list(p))?,
        }
        write!(f, "{}", self.result)
    }
}

/// What is known about a type that isn't known exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Any,
    /// `bytes` or a list.
    Sequence,
    /// A number or a bool.
    Scalar,
    Number,
    Whole,
    Float,
}

impl Kind {
    pub fn describe(self) -> &'static str {
        match self {
            Kind::Any => "a value",
            Kind::Sequence => "`bytes` or a list",
            Kind::Scalar => "a number or bool",
            Kind::Number => "a number",
            Kind::Whole => "a whole number (i32 or i64)",
            Kind::Float => "a floating-point number (f32 or f64)",
        }
    }

    fn join(self, other: Kind) -> Option<Kind> {
        let includes = |a: Kind, b: Kind| {
            a == b
                || a == Kind::Any
                || (a == Kind::Scalar && matches!(b, Kind::Number | Kind::Whole | Kind::Float))
                || (a == Kind::Number && matches!(b, Kind::Whole | Kind::Float))
        };
        if includes(self, other) { Some(other) } else { includes(other, self).then_some(self) }
    }

    fn admits(self, ty: &Ty) -> bool {
        match self {
            Kind::Any => true,
            Kind::Sequence => matches!(ty, Ty::Bytes | Ty::List(_)),
            Kind::Scalar => matches!(ty, Ty::I32 | Ty::I64 | Ty::F32 | Ty::F64 | Ty::Bool),
            Kind::Number => matches!(ty, Ty::I32 | Ty::I64 | Ty::F32 | Ty::F64),
            Kind::Whole => matches!(ty, Ty::I32 | Ty::I64),
            Kind::Float => matches!(ty, Ty::F32 | Ty::F64),
        }
    }
}

enum Var {
    Free(Kind),
    Is(Ty),
}

#[derive(Default)]
pub struct Solver {
    vars: Vec<Var>,
}

impl Solver {
    pub fn fresh(&mut self, kind: Kind) -> Ty {
        self.vars.push(Var::Free(kind));
        Ty::Var(self.vars.len() - 1)
    }

    /// Follows solved variables at the top level only.
    pub fn shallow(&self, ty: &Ty) -> Ty {
        let mut ty = ty.clone();
        while let Ty::Var(v) = ty {
            match &self.vars[v] {
                Var::Is(t) => ty = t.clone(),
                Var::Free(_) => break,
            }
        }
        ty
    }

    /// Replaces every solved variable.
    pub fn resolve(&self, ty: &Ty) -> Ty {
        self.shallow(ty).map(&mut |p| self.resolve(p))
    }

    /// Like `resolve`, with numbers nothing decided falling back to `i32` or `f64`. None if a part is unknown.
    pub fn finish(&self, ty: &Ty) -> Option<Ty> {
        Some(match self.shallow(ty) {
            Ty::Var(v) => match self.vars[v] {
                Var::Free(Kind::Number | Kind::Whole | Kind::Scalar) => Ty::I32,
                Var::Free(Kind::Float) => Ty::F64,
                _ => return None,
            },
            t => {
                let mut known = true;
                let t = t.map(&mut |p| {
                    self.finish(p).unwrap_or_else(|| {
                        known = false;
                        Ty::I32
                    })
                });
                return known.then_some(t);
            }
        })
    }

    pub fn describe(&self, ty: &Ty) -> String {
        match self.resolve(ty) {
            Ty::Var(v) => match self.vars[v] {
                Var::Free(k) => k.describe().into(),
                _ => unreachable!(),
            },
            t => format!("`{t}`"),
        }
    }

    fn contains(&self, ty: &Ty, var: usize) -> bool {
        match self.shallow(ty) {
            Ty::Var(v) => v == var,
            t => t.parts().into_iter().any(|p| self.contains(p, var)),
        }
    }

    /// Makes the two the same; `a` is the one that is wanted.
    pub fn unify(&mut self, a: &Ty, b: &Ty) -> bool {
        match (self.shallow(a), self.shallow(b)) {
            (Ty::Var(v), Ty::Var(w)) if v == w => true,
            (Ty::Var(v), Ty::Var(w)) => {
                let (Var::Free(j), Var::Free(k)) = (&self.vars[v], &self.vars[w]) else { unreachable!() };
                let Some(kind) = j.join(*k) else { return false };
                self.vars[v] = Var::Is(Ty::Var(w));
                self.vars[w] = Var::Free(kind);
                true
            }
            (Ty::Var(v), t) | (t, Ty::Var(v)) => {
                let Var::Free(kind) = self.vars[v] else { unreachable!() };
                if !kind.admits(&t) || self.contains(&t, v) {
                    return false;
                }
                self.vars[v] = Var::Is(t);
                true
            }
            (Ty::Tuple(p), Ty::Tuple(q)) => p.len() == q.len() && p.iter().zip(&q).all(|(x, y)| self.unify(x, y)),
            (Ty::List(p), Ty::List(q)) => self.unify(&p, &q),
            (Ty::Data(i, _, p), Ty::Data(j, _, q)) => i == j && p.iter().zip(&q).all(|(x, y)| self.unify(x, y)),
            // A function that does nothing else fits where one that may is wanted, but not the other way around.
            (Ty::Fn(p), Ty::Fn(q)) => {
                let (a, b) = (p.params.unwrap_or_default(), q.params.unwrap_or_default());
                (p.effect || !q.effect)
                    && a.len() == b.len()
                    && a.iter().zip(&b).all(|(x, y)| self.unify(x, y))
                    && self.unify(&p.result, &q.result)
            }
            (x, y) => x == y,
        }
    }
}
