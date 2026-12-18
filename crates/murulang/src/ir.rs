//! The optimiser's view of a program: pure expressions over plain WebAssembly values. Tuples are gone; an expression
//! may have several results instead.

use crate::ast::Number;
use crate::check::{FnRef, LocalId, TCase, TExpr, TFn, TKind, TPat};
use crate::types::Ty;
use crate::wasm::{Instr, ValTy, op};
use std::collections::HashMap;

pub type FnId = usize;
pub type Local = usize;

/// Floats are kept as bits, so that expressions can be compared and hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Const {
    I32(i32),
    I64(i64),
    F32(u32),
    F64(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum E {
    Const(Const),
    Local(Local),
    /// A WebAssembly instruction with one operand.
    Op1(u16, Box<E>),
    Op2(u16, Box<E>, Box<E>),
    /// The condition is always 0 or 1.
    If(Box<E>, Box<E>, Box<E>),
    /// Names every result of the first expression within the second.
    Let(Vec<Local>, Box<E>, Box<E>),
    Call(FnId, Vec<E>),
    /// All the results of each, in order.
    Multi(Vec<E>),
}

#[derive(Debug, Clone)]
pub enum Body {
    Ir(E),
    /// Linked in from another module, as it was. Calls use this program's function ids.
    Raw(Vec<Instr>),
}

#[derive(Debug, Clone)]
pub struct Func {
    pub name: String,
    pub params: usize,
    /// The types of all locals; the first ones are the parameters.
    pub locals: Vec<ValTy>,
    pub results: Vec<ValTy>,
    pub body: Body,
    pub export: Option<String>,
}

impl Func {
    pub fn local(&mut self, ty: ValTy) -> Local {
        self.locals.push(ty);
        self.locals.len() - 1
    }
}

pub fn zero(ty: ValTy) -> E {
    E::Const(match ty {
        ValTy::I32 => Const::I32(0),
        ValTy::I64 => Const::I64(0),
        ValTy::F32 => Const::F32(0),
        ValTy::F64 => Const::F64(0),
    })
}

pub fn truth(b: bool) -> E {
    E::Const(Const::I32(b as i32))
}

pub fn op1(op: u16, a: E) -> E {
    E::Op1(op, Box::new(a))
}

pub fn op2(op: u16, a: E, b: E) -> E {
    E::Op2(op, Box::new(a), Box::new(b))
}

pub fn if_(c: E, a: E, b: E) -> E {
    E::If(Box::new(c), Box::new(a), Box::new(b))
}

pub fn let_(locals: Vec<Local>, value: E, body: E) -> E {
    E::Let(locals, Box::new(value), Box::new(body))
}

impl E {
    pub fn children(&self) -> Vec<&E> {
        match self {
            E::Const(_) | E::Local(_) => vec![],
            E::Op1(_, a) => vec![a],
            E::Op2(_, a, b) | E::Let(_, a, b) => vec![a, b],
            E::If(a, b, c) => vec![a, b, c],
            E::Call(_, v) | E::Multi(v) => v.iter().collect(),
        }
    }

    pub fn children_mut(&mut self) -> Vec<&mut E> {
        match self {
            E::Const(_) | E::Local(_) => vec![],
            E::Op1(_, a) => vec![a],
            E::Op2(_, a, b) | E::Let(_, a, b) => vec![a, b],
            E::If(a, b, c) => vec![a, b, c],
            E::Call(_, v) | E::Multi(v) => v.iter_mut().collect(),
        }
    }

    pub fn size(&self) -> usize {
        1 + self.children().into_iter().map(E::size).sum::<usize>()
    }

    pub fn visit(&self, f: &mut dyn FnMut(&E)) {
        f(self);
        self.children().into_iter().for_each(|c| c.visit(f));
    }

    /// The types of the results. `results` gives those of each function.
    pub fn types(&self, locals: &[ValTy], results: &[Vec<ValTy>]) -> Vec<ValTy> {
        match self {
            E::Const(Const::I32(_)) => vec![ValTy::I32],
            E::Const(Const::I64(_)) => vec![ValTy::I64],
            E::Const(Const::F32(_)) => vec![ValTy::F32],
            E::Const(Const::F64(_)) => vec![ValTy::F64],
            E::Local(l) => vec![locals[*l]],
            E::Op1(o, _) | E::Op2(o, ..) => vec![op::info(*o).result],
            E::If(_, a, _) | E::Let(_, _, a) => a.types(locals, results),
            E::Call(f, _) => results[*f].clone(),
            E::Multi(v) => v.iter().flat_map(|e| e.types(locals, results)).collect(),
        }
    }
}

/// A type as the WebAssembly values that carry it.
pub fn flatten(ty: &Ty) -> Vec<ValTy> {
    match ty {
        Ty::I32 | Ty::Bool => vec![ValTy::I32],
        Ty::I64 => vec![ValTy::I64],
        Ty::F32 => vec![ValTy::F32],
        Ty::F64 => vec![ValTy::F64],
        Ty::Tuple(parts) => parts.iter().flat_map(flatten).collect(),
        Ty::Var(_) => unreachable!("types are known by now"),
    }
}

fn val(ty: &Ty) -> ValTy {
    flatten(ty)[0]
}

pub fn lower(f: &TFn, imports: &HashMap<FnRef, FnId>) -> Func {
    let param_tys = f.ty.params.clone().unwrap_or_default();
    let locals: Vec<ValTy> = param_tys.iter().flat_map(flatten).collect();
    let mut func = Func {
        name: f.name.clone(),
        params: locals.len(),
        locals,
        results: flatten(&f.ty.result),
        body: Body::Ir(truth(false)),
        export: f.exported.then(|| f.name.clone()),
    };
    let mut next = 0;
    let values: Vec<(Vec<Local>, Ty)> = param_tys
        .iter()
        .map(|t| {
            let n = flatten(t).len();
            next += n;
            ((next - n..next).collect(), t.clone())
        })
        .collect();
    let mut l = Lower { func: &mut func, imports, names: HashMap::new() };
    let body = l.cases(&values, &f.cases);
    func.body = Body::Ir(body);
    func
}

struct Lower<'a> {
    func: &'a mut Func,
    imports: &'a HashMap<FnRef, FnId>,
    /// Where each source-level name lives.
    names: HashMap<LocalId, Vec<Local>>,
}

impl Lower<'_> {
    fn cases(&mut self, values: &[(Vec<Local>, Ty)], cases: &[TCase]) -> E {
        let mut arms = Vec::new();
        for (n, case) in cases.iter().enumerate() {
            let mut test = truth(true);
            for (p, (locals, ty)) in case.patterns.iter().zip(values) {
                let t = self.pattern(p, locals, ty);
                test = and(test, t);
            }
            // Every value reaches some case, so whatever reaches the last one matches it.
            if n + 1 == cases.len() {
                test = truth(true);
            }
            if let Some(g) = &case.guard {
                let g = self.expr(g);
                test = and(test, g);
            }
            arms.push((test, self.expr(&case.body)));
        }
        let (_, mut out) = arms.pop().unwrap();
        while let Some((test, body)) = arms.pop() {
            out = if_(test, body, out);
        }
        out
    }

    /// Gives the pattern's names their places, and returns the test for whether it matches.
    fn pattern(&mut self, p: &TPat, locals: &[Local], ty: &Ty) -> E {
        match p {
            TPat::Any => truth(true),
            TPat::Bind(id) => {
                self.names.insert(*id, locals.to_vec());
                truth(true)
            }
            TPat::Number(n, _) => op2(op::eq(val(ty)), E::Local(locals[0]), number(*n, val(ty))),
            TPat::Bool(true) => E::Local(locals[0]),
            TPat::Bool(false) => op1(op::I32_EQZ, E::Local(locals[0])),
            TPat::Tuple(parts) => {
                let Ty::Tuple(tys) = ty else { unreachable!() };
                let (mut at, mut test) = (0, truth(true));
                for (p, t) in parts.iter().zip(tys) {
                    let n = flatten(t).len();
                    let part = self.pattern(p, &locals[at..at + n], t);
                    test = and(test, part);
                    at += n;
                }
                test
            }
            TPat::Or(options) => options.iter().fold(truth(false), |test, o| {
                let t = self.pattern(o, locals, ty);
                if test == truth(false) { t } else { if_(test, truth(true), t) }
            }),
        }
    }

    /// Puts a value in new locals, so that it can be used more than once.
    fn name(&mut self, value: &TExpr, body: impl FnOnce(&mut Self, &[Local]) -> E) -> E {
        let e = self.expr(value);
        let locals: Vec<Local> = flatten(&value.ty).into_iter().map(|t| self.func.local(t)).collect();
        let body = body(self, &locals);
        let_(locals, e, body)
    }

    fn expr(&mut self, e: &TExpr) -> E {
        match &e.kind {
            TKind::Number(n) => number(*n, val(&e.ty)),
            TKind::Bool(b) => truth(*b),
            TKind::Local(id) => {
                let mut parts: Vec<E> = self.names[id].iter().map(|l| E::Local(*l)).collect();
                if parts.len() == 1 { parts.remove(0) } else { E::Multi(parts) }
            }
            TKind::Call(f, args) => {
                let id = match f {
                    FnRef::Own(i) => *i,
                    import => self.imports[import],
                };
                E::Call(id, args.iter().map(|a| self.expr(a)).collect())
            }
            TKind::Builtin(name, args) => self.builtin(name, args, &e.ty),
            TKind::Negate(a) => {
                let ty = val(&a.ty);
                let a = self.expr(a);
                match ty {
                    ValTy::F32 => op1(op::F32_NEG, a),
                    ValTy::F64 => op1(op::F64_NEG, a),
                    _ => op2(op::sub(ty), zero(ty), a),
                }
            }
            TKind::Not(a) => op1(op::I32_EQZ, self.expr(a)),
            TKind::Binary(o, a, b) => {
                let ty = val(&a.ty);
                match *o {
                    "and" => if_(self.expr(a), self.expr(b), truth(false)),
                    "or" => if_(self.expr(a), truth(true), self.expr(b)),
                    // WebAssembly has no remainder for floats.
                    "%" if matches!(ty, ValTy::F32 | ValTy::F64) => self.name(a, |l, x| {
                        let x = E::Local(x[0]);
                        l.name(b, |_, y| {
                            let y = E::Local(y[0]);
                            let whole = op1(op::trunc(ty), op2(op::div(ty), x.clone(), y.clone()));
                            op2(op::sub(ty), x, op2(op::mul(ty), whole, y))
                        })
                    }),
                    _ => op2(op::binary(o, ty), self.expr(a), self.expr(b)),
                }
            }
            TKind::If(c, a, b) => if_(self.expr(c), self.expr(a), self.expr(b)),
            TKind::Match(values, cases) => {
                let value = &values[0];
                self.name(value, |l, locals| l.cases(&[(locals.to_vec(), value.ty.clone())], cases))
            }
            TKind::Block(bindings, result) => {
                let mut out = Vec::new();
                for (p, v) in bindings {
                    let value = self.expr(v);
                    let locals: Vec<Local> = flatten(&v.ty).into_iter().map(|t| self.func.local(t)).collect();
                    self.pattern(p, &locals, &v.ty);
                    out.push((locals, value));
                }
                let result = self.expr(result);
                out.into_iter().rev().fold(result, |body, (locals, value)| let_(locals, value, body))
            }
            TKind::Tuple(items) => E::Multi(items.iter().map(|i| self.expr(i)).collect()),
        }
    }

    fn builtin(&mut self, name: &str, args: &[TExpr], result: &Ty) -> E {
        let ty = val(&args[0].ty);
        let float = matches!(ty, ValTy::F32 | ValTy::F64);
        match name {
            "i32" | "i64" | "f32" | "f64" => {
                let a = self.expr(&args[0]);
                match op::convert(ty, val(result)) {
                    Some(o) => op1(o, a),
                    None => a,
                }
            }
            "abs" if !float => self.name(&args[0], |_, x| {
                let x = E::Local(x[0]);
                let negative = op2(op::binary("<", ty), x.clone(), zero(ty));
                if_(negative, op2(op::sub(ty), zero(ty), x.clone()), x)
            }),
            "min" | "max" if !float => self.name(&args[0], |l, x| {
                let x = E::Local(x[0]);
                l.name(&args[1], |_, y| {
                    let y = E::Local(y[0]);
                    let first = op2(op::binary(if name == "min" { "<" } else { ">" }, ty), x.clone(), y.clone());
                    if_(first, x, y)
                })
            }),
            _ => {
                let o = op::builtin(name, ty);
                let a = self.expr(&args[0]);
                match args.get(1) {
                    Some(b) => op2(o, a, self.expr(b)),
                    None => op1(o, a),
                }
            }
        }
    }
}

fn and(a: E, b: E) -> E {
    match (a, b) {
        (E::Const(Const::I32(1)), b) => b,
        (a, E::Const(Const::I32(1))) => a,
        (a, b) => if_(a, b, truth(false)),
    }
}

fn number(n: Number, ty: ValTy) -> E {
    E::Const(match (n, ty) {
        (Number::Int { value, .. }, ValTy::I32) => Const::I32(value as i32),
        (Number::Int { value, .. }, ValTy::I64) => Const::I64(value as i64),
        (Number::Int { value, .. }, ValTy::F32) => Const::F32((value as f32).to_bits()),
        (Number::Int { value, .. }, ValTy::F64) => Const::F64((value as f64).to_bits()),
        (Number::Float(v), ValTy::F32) => Const::F32((v as f32).to_bits()),
        (Number::Float(v), _) => Const::F64(v.to_bits()),
    })
}
