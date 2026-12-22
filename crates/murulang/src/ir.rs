//! The optimiser's view of a program: expressions over plain WebAssembly values. Tuples are gone; an expression may
//! have several results instead.

use crate::wasm::{Instr, ValTy, mem, op};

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
    /// An instruction that uses memory, with its offset.
    Mem(u16, u32, Vec<E>),
    /// A function's place in the table that the host calls functions from.
    Slot(FnId),
}

#[derive(Debug, Clone)]
pub enum Body {
    Ir(E),
    /// Linked in from another module, as it was. Calls use this program's function ids.
    Raw(Vec<Instr>),
    /// Provided by the host.
    Host {
        module: String,
        field: String,
        pure: bool,
    },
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

    pub fn new_locals(&mut self, tys: &[ValTy]) -> Vec<Local> {
        tys.iter().map(|t| self.local(*t)).collect()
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

/// Runs each of `first`, which have no results, and then `last`.
pub fn seq(first: Vec<E>, last: E) -> E {
    first.into_iter().rev().fold(last, |rest, e| let_(vec![], e, rest))
}

pub fn i32_(v: i32) -> E {
    E::Const(Const::I32(v))
}

pub fn add(a: E, n: i32) -> E {
    if n == 0 { a } else { op2(0x6a, a, i32_(n)) }
}

pub fn locals(ls: &[Local]) -> Vec<E> {
    ls.iter().map(|l| E::Local(*l)).collect()
}

/// One expression with all the results.
pub fn multi(mut parts: Vec<E>) -> E {
    if parts.len() == 1 { parts.remove(0) } else { E::Multi(parts) }
}

impl E {
    // The optimiser calls these for every part of a program many times, so they don't make lists.
    pub fn children(&self) -> impl Iterator<Item = &E> {
        let (few, many): ([Option<&E>; 3], &[E]) = match self {
            E::Const(_) | E::Local(_) | E::Slot(_) => ([None; 3], &[]),
            E::Op1(_, a) => ([Some(a), None, None], &[]),
            E::Op2(_, a, b) | E::Let(_, a, b) => ([Some(a), Some(b), None], &[]),
            E::If(a, b, c) => ([Some(a), Some(b), Some(c)], &[]),
            E::Call(_, v) | E::Multi(v) | E::Mem(_, _, v) => ([None; 3], v),
        };
        few.into_iter().flatten().chain(many)
    }

    pub fn children_mut(&mut self) -> impl Iterator<Item = &mut E> {
        let (few, many): ([Option<&mut E>; 3], &mut [E]) = match self {
            E::Const(_) | E::Local(_) | E::Slot(_) => ([None, None, None], &mut []),
            E::Op1(_, a) => ([Some(a), None, None], &mut []),
            E::Op2(_, a, b) | E::Let(_, a, b) => ([Some(a), Some(b), None], &mut []),
            E::If(a, b, c) => ([Some(a), Some(b), Some(c)], &mut []),
            E::Call(_, v) | E::Multi(v) | E::Mem(_, _, v) => ([None, None, None], v),
        };
        few.into_iter().flatten().chain(many)
    }

    pub fn size(&self) -> usize {
        1 + self.children().map(E::size).sum::<usize>()
    }

    pub fn visit(&self, f: &mut dyn FnMut(&E)) {
        f(self);
        self.children().for_each(|c| c.visit(f));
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
            E::Mem(o, ..) => mem::result(*o).into_iter().collect(),
            E::Slot(_) => vec![ValTy::I32],
            E::Multi(v) => v.iter().flat_map(|e| e.types(locals, results)).collect(),
        }
    }
}
