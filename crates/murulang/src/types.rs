//! Types, and the unification that infers them.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    I32,
    I64,
    F32,
    F64,
    Bool,
    Tuple(Vec<Ty>),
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
            _ => return None,
        })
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
            Ty::Tuple(parts) => write!(f, "({})", list(parts)),
            Ty::Var(_) => f.write_str("_"),
        }
    }
}

fn list(tys: &[Ty]) -> String {
    tys.iter().map(Ty::to_string).collect::<Vec<_>>().join(", ")
}

/// The type of a function. `params` is None for a constant.
#[derive(Debug, Clone, PartialEq)]
pub struct FnTy {
    pub params: Option<Vec<Ty>>,
    pub result: Ty,
}

impl fmt::Display for FnTy {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.params {
            None => {}
            Some(p) if p.len() == 1 && !matches!(p[0], Ty::Tuple(_)) => write!(f, "{} -> ", p[0])?,
            Some(p) => write!(f, "({}) -> ", list(p))?,
        }
        write!(f, "{}", self.result)
    }
}

/// What is known about a type that isn't known exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Any,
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
            Kind::Scalar => "a number or bool",
            Kind::Number => "a number",
            Kind::Whole => "a whole number (i32 or i64)",
            Kind::Float => "a floating-point number (f32 or f64)",
        }
    }

    fn rank(self) -> u8 {
        match self {
            Kind::Any => 0,
            Kind::Scalar => 1,
            Kind::Number => 2,
            Kind::Whole | Kind::Float => 3,
        }
    }

    fn join(self, other: Kind) -> Option<Kind> {
        let (low, high) = if self.rank() <= other.rank() { (self, other) } else { (other, self) };
        (low == high || low.rank() < high.rank()).then_some(high)
    }

    fn admits(self, ty: &Ty) -> bool {
        match self {
            Kind::Any => true,
            Kind::Scalar => !matches!(ty, Ty::Tuple(_)),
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
    fn shallow(&self, ty: &Ty) -> Ty {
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
        match self.shallow(ty) {
            Ty::Tuple(parts) => Ty::Tuple(parts.iter().map(|p| self.resolve(p)).collect()),
            t => t,
        }
    }

    /// Like `resolve`, with numbers nothing decided falling back to `i32` or `f64`. None if a part is unknown.
    pub fn finish(&self, ty: &Ty) -> Option<Ty> {
        Some(match self.shallow(ty) {
            Ty::Tuple(parts) => Ty::Tuple(parts.iter().map(|p| self.finish(p)).collect::<Option<_>>()?),
            Ty::Var(v) => match self.vars[v] {
                Var::Free(Kind::Number | Kind::Whole | Kind::Scalar) => Ty::I32,
                Var::Free(Kind::Float) => Ty::F64,
                _ => return None,
            },
            t => t,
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
            Ty::Tuple(parts) => parts.iter().any(|p| self.contains(p, var)),
            _ => false,
        }
    }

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
            (x, y) => x == y,
        }
    }
}
