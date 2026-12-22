//! Makes the program smaller and faster. Work without effects may be moved, merged or dropped without anyone noticing.
//! What calls the host or touches memory is `ordered`: it runs exactly as often, and in the same order, as it is written.

use crate::ir::{Body, Const, E, FnId, Func, Local, if_, let_, op1, op2, truth};
use crate::wasm::{Instr, mem, op};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};

/// Functions up to this size are copied into their callers.
const INLINE_SIZE: usize = 40;
/// The same for functions with effects, where a copy rarely lets anything be left out.
const INLINE_ORDERED: usize = 9;
/// Callers stop growing here.
const MAX_SIZE: usize = 4000;

pub fn calls(f: &Func) -> Vec<FnId> {
    let mut out = Vec::new();
    match &f.body {
        Body::Ir(e) => e.visit(&mut |e| {
            if let E::Call(f, _) | E::Slot(f) = e {
                out.push(*f);
            }
        }),
        Body::Host { .. } => {}
        Body::Raw(code) => out.extend(code.iter().filter_map(|i| match i {
            Instr::Call(f) | Instr::ReturnCall(f) => Some(*f),
            _ => None,
        })),
    }
    out
}

/// Groups functions that call each other, callees first. (Tarjan's algorithm, without recursion.)
pub fn groups(funcs: &[Func]) -> Vec<Vec<FnId>> {
    let edges: Vec<Vec<FnId>> = funcs.iter().map(calls).collect();
    let n = funcs.len();
    let (mut index, mut low, mut on) = (vec![usize::MAX; n], vec![0; n], vec![false; n]);
    let (mut stack, mut out, mut next) = (Vec::new(), Vec::new(), 0);
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut work = vec![(root, 0)];
        while let Some((v, i)) = work.pop() {
            if i == 0 {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
                on[v] = true;
            }
            if let Some(&w) = edges[v].get(i) {
                work.push((v, i + 1));
                if index[w] == usize::MAX {
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            if low[v] == index[v] {
                let mut group = Vec::new();
                loop {
                    let w = stack.pop().unwrap();
                    on[w] = false;
                    group.push(w);
                    if w == v {
                        break;
                    }
                }
                out.push(group);
            }
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[v]);
            }
        }
    }
    out
}

/// What the optimiser knows about every function.
pub struct Facts {
    pub results: Vec<Vec<crate::wasm::ValTy>>,
    /// Whether calling it has an effect.
    pub ordered: Vec<bool>,
}

impl Facts {
    pub fn new(funcs: &[Func]) -> Facts {
        let mut ordered: Vec<bool> = funcs
            .iter()
            .map(|f| match &f.body {
                Body::Host { pure, .. } => !pure,
                Body::Raw(_) => false,
                Body::Ir(e) => {
                    let mut uses = false;
                    e.visit(&mut |e| uses |= matches!(e, E::Mem(..)));
                    uses
                }
            })
            .collect();
        for group in groups(funcs) {
            let any = group.iter().any(|&f| ordered[f] || calls(&funcs[f]).iter().any(|c| ordered[*c]));
            group.iter().for_each(|&f| ordered[f] = any);
        }
        Facts { results: funcs.iter().map(|f| f.results.clone()).collect(), ordered }
    }

    pub fn ordered(&self, e: &E) -> bool {
        self.starts(e) || e.children().any(|c| self.ordered(c))
    }

    /// Whether this expression itself has an effect, apart from those inside it.
    fn starts(&self, e: &E) -> bool {
        match e {
            E::Mem(..) => true,
            E::Call(f, _) => self.ordered[*f],
            _ => false,
        }
    }

    /// Whether `l` is used before anything with an effect. None if this doesn't use it, and has no effect.
    fn reaches(&self, e: &E, l: Local) -> Option<bool> {
        match e {
            E::Local(x) => (*x == l).then_some(true),
            // Either side might not run.
            E::If(c, ..) => self.reaches(c, l).or(Some(false)),
            _ => {
                let inside = e.children().find_map(|c| self.reaches(c, l));
                inside.or(self.starts(e).then_some(false))
            }
        }
    }
}

pub fn optimise(funcs: &mut [Func]) {
    let order = groups(funcs);
    let mut sites = vec![0; funcs.len()];
    for f in funcs.iter() {
        calls(f).into_iter().for_each(|c| sites[c] += 1);
    }
    let mut inline = vec![false; funcs.len()];
    let facts = Facts::new(funcs);
    for group in order {
        let recursive = group.len() > 1 || calls(&funcs[group[0]]).contains(&group[0]);
        for &id in &group {
            let Body::Ir(body) = &mut funcs[id].body else { continue };
            let mut e = std::mem::replace(body, truth(false));
            let mut locals = std::mem::take(&mut funcs[id].locals);
            e = settle(e, &locals, &facts);
            let mut budget = MAX_SIZE.saturating_sub(e.size());
            let before = budget;
            expand(&mut e, funcs, &inline, &mut locals, &mut budget);
            if budget != before {
                e = settle(e, &locals, &facts);
            }
            if e.size() <= MAX_SIZE {
                let before = locals.len();
                share(&mut e, &mut locals, &facts);
                if locals.len() != before {
                    e = settle(e, &locals, &facts);
                }
            }
            let limit = if facts.ordered[id] { INLINE_ORDERED } else { INLINE_SIZE };
            let small = e.size() <= limit || (sites[id] == 1 && funcs[id].export.is_none());
            inline[id] = !recursive && small;
            funcs[id].locals = locals;
            funcs[id].body = Body::Ir(e);
        }
    }
}

type Types = [crate::wasm::ValTy];

/// Simplifies until nothing changes.
fn settle(mut e: E, locals: &Types, facts: &Facts) -> E {
    let mut before = fingerprint(&e);
    for _ in 0..8 {
        e = simplify(e, locals, facts);
        let after = fingerprint(&e);
        if after == before {
            break;
        }
        before = after;
    }
    e
}

/// A number that changes when the expression does, but for one chance in 2^64. Then it is only simplified less.
fn fingerprint(e: &E) -> u64 {
    let mut mix = Mix(0);
    e.hash(&mut mix);
    mix.finish()
}

#[derive(Default)]
struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64(*b as u64));
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        let mixed = (self.0.rotate_left(5) ^ n).wrapping_add(1).wrapping_mul(0x517c_c1b7_2722_0a95);
        self.0 = mixed ^ mixed >> 32;
    }
}

fn expand(e: &mut E, funcs: &[Func], inline: &[bool], locals: &mut Vec<crate::wasm::ValTy>, budget: &mut usize) {
    for c in e.children_mut() {
        expand(c, funcs, inline, locals, budget);
    }
    let E::Call(f, args) = e else { return };
    let callee = &funcs[*f];
    let Body::Ir(body) = &callee.body else { return };
    let size = body.size();
    if !inline[*f] || size > *budget {
        return;
    }
    *budget -= size;
    let base = locals.len();
    locals.extend(&callee.locals);
    let mut body = body.clone();
    rename(&mut body, base);
    let params: Vec<Local> = (base..base + callee.params).collect();
    let args = std::mem::take(args);
    *e = if params.is_empty() { body } else { let_(params, E::Multi(args), body) };
}

fn rename(e: &mut E, base: usize) {
    match e {
        E::Local(l) => *l += base,
        E::Let(ls, ..) => ls.iter_mut().for_each(|l| *l += base),
        _ => {}
    }
    e.children_mut().for_each(|c| rename(c, base));
}

/// How often a local is used: 0, 1, or 2 for more than that.
fn uses(e: &E, l: Local) -> usize {
    let mut n = 0;
    count_uses(e, l, &mut n);
    n
}

fn count_uses(e: &E, l: Local, n: &mut usize) {
    match e {
        E::Local(x) => *n += usize::from(*x == l),
        _ => {
            for c in e.children() {
                count_uses(c, l, n);
                if *n > 1 {
                    return;
                }
            }
        }
    }
}

fn replace(e: &mut E, l: Local, with: &E) {
    if *e == E::Local(l) {
        *e = with.clone();
        return;
    }
    e.children_mut().for_each(|c| replace(c, l, with));
}

/// Whether the value is known to be 0 or 1.
pub fn is_bool(e: &E) -> bool {
    match e {
        E::Const(Const::I32(v)) => *v == 0 || *v == 1,
        E::Op1(o, _) | E::Op2(o, ..) => op::is_test(*o),
        E::If(_, a, b) => is_bool(a) && is_bool(b),
        E::Let(_, _, b) => is_bool(b),
        _ => false,
    }
}

fn simplify(mut e: E, locals: &Types, facts: &Facts) -> E {
    for c in e.children_mut() {
        let child = std::mem::replace(c, E::Multi(vec![]));
        *c = simplify(child, locals, facts);
    }
    match e {
        E::Op1(o, a) => simplify_op1(o, *a),
        // Everything times 0 is 0, but the other side may still have to run.
        E::Op2(o @ (0x6c | 0x71 | 0x7e | 0x83), a, b)
            if int(&b) == Some(0) && facts.ordered(&a) || int(&a) == Some(0) && facts.ordered(&b) =>
        {
            op2(o, *a, *b)
        }
        E::Op2(o, a, b) => simplify_op2(o, *a, *b),
        E::If(c, a, b) if a == b && facts.ordered(&c) => E::If(c, a, b),
        E::If(c, a, b) => simplify_if(*c, *a, *b),
        E::Let(ls, v, b) => simplify_let(ls, *v, *b, locals, facts),
        E::Call(f, args) => E::Call(f, flatten(args)),
        E::Mem(o, offset, mut args) => {
            args = flatten(args);
            // Constant distances from an address fit in the instruction.
            if mem::has_offset(o)
                && let E::Op2(0x6a, base, n) = &args[0]
                && let Some(n @ 0..0x10000) = int(n)
            {
                return E::Mem(o, offset + n as u32, [vec![(**base).clone()], args[1..].to_vec()].concat());
            }
            E::Mem(o, offset, args)
        }
        E::Multi(items) => {
            let mut items = flatten(items);
            if items.len() == 1 { items.remove(0) } else { E::Multi(items) }
        }
        e => e,
    }
}

fn flatten(items: Vec<E>) -> Vec<E> {
    if !items.iter().any(|e| matches!(e, E::Multi(_))) {
        return items;
    }
    items
        .into_iter()
        .flat_map(|e| match e {
            E::Multi(inner) => inner,
            e => vec![e],
        })
        .collect()
}

fn simplify_let(mut ls: Vec<Local>, v: E, mut b: E, locals: &Types, facts: &Facts) -> E {
    match v {
        E::Let(inner, iv, ib) => {
            let body = simplify_let(ls, *ib, b, locals, facts);
            return simplify_let(inner, *iv, body, locals, facts);
        }
        // Name each part on its own.
        E::Multi(items) => {
            for item in items.into_iter().rev() {
                let n = item.types(locals, &facts.results).len();
                let own = ls.split_off(ls.len() - n);
                b = simplify_let(own, item, b, locals, facts);
            }
            return b;
        }
        _ => {}
    }
    if facts.ordered(&v) {
        if let [l] = ls[..]
            && uses(&b, l) == 1
            && facts.reaches(&b, l) == Some(true)
        {
            replace(&mut b, l, &v);
            return b;
        }
        let same = |items: &[E]| items.len() == ls.len() && items.iter().zip(&ls).all(|(i, l)| *i == E::Local(*l));
        return match &b {
            E::Multi(items) if same(items) => v,
            _ => let_(ls, v, b),
        };
    }
    if let [l] = ls[..] {
        let n = uses(&b, l);
        if n == 0 {
            return b;
        }
        // Moving the only use next to the work is free, and skips it if that branch isn't taken.
        if n == 1 || matches!(v, E::Const(_) | E::Local(_)) {
            replace(&mut b, l, &v);
            return b;
        }
    } else if ls.iter().all(|l| uses(&b, *l) == 0) {
        return b;
    } else if matches!(&b, E::Multi(items) if items.iter().eq(ls.iter().map(|l| E::Local(*l)).collect::<Vec<_>>().iter()))
    {
        return v;
    }
    let_(ls, v, b)
}

fn simplify_if(c: E, a: E, b: E) -> E {
    match c {
        E::Const(Const::I32(v)) => return if v != 0 { a } else { b },
        E::Op1(op::I32_EQZ, c) => return simplify_if(if is_bool(&c) { *c } else { op2(0x47, *c, zero32()) }, b, a),
        _ => {}
    }
    if a == b {
        return a;
    }
    if a == truth(true) && b == truth(false) && is_bool(&c) {
        return c;
    }
    if a == truth(false) && b == truth(true) {
        return op1(op::I32_EQZ, c);
    }
    if_(c, a, b)
}

fn zero32() -> E {
    E::Const(Const::I32(0))
}

fn simplify_op1(o: u16, a: E) -> E {
    if let E::Const(c) = a
        && let Some(v) = eval1(o, c)
    {
        return E::Const(v);
    }
    if o == op::I32_EQZ {
        match a {
            E::Op1(op::I32_EQZ, inner) if is_bool(&inner) => return *inner,
            E::Op2(test, x, y) if opposite(test).is_some() => return E::Op2(opposite(test).unwrap(), x, y),
            a => return op1(o, a),
        }
    }
    op1(o, a)
}

/// The test that is true exactly when this one is false. Ordering floats has none, because of NaN.
fn opposite(test: u16) -> Option<u16> {
    Some(match test {
        0x46 | 0x51 | 0x5b | 0x61 => test + 1,
        0x47 | 0x52 | 0x5c | 0x62 => test - 1,
        // lt_s lt_u gt_s gt_u le_s le_u ge_s ge_u
        0x48 | 0x49 | 0x53 | 0x54 => test + 6,
        0x4a | 0x4b | 0x55 | 0x56 => test + 2,
        0x4c | 0x4d | 0x57 | 0x58 => test - 2,
        0x4e | 0x4f | 0x59 | 0x5a => test - 6,
        _ => return None,
    })
}

fn int(e: &E) -> Option<i64> {
    match e {
        E::Const(Const::I32(v)) => Some(*v as i64),
        E::Const(Const::I64(v)) => Some(*v),
        _ => None,
    }
}

fn float(e: &E) -> Option<f64> {
    match e {
        E::Const(Const::F32(v)) => Some(f32::from_bits(*v) as f64),
        E::Const(Const::F64(v)) => Some(f64::from_bits(*v)),
        _ => None,
    }
}

fn simplify_op2(o: u16, a: E, b: E) -> E {
    if let (E::Const(x), E::Const(y)) = (&a, &b)
        && let Some(v) = eval2(o, *x, *y)
    {
        return E::Const(v);
    }
    let (a, b) = if op::commutes(o) && matches!(a, E::Const(_)) { (b, a) } else { (a, b) };
    let wide = matches!(b, E::Const(Const::I64(_)));
    let constant = |v: i64| E::Const(if wide { Const::I64(v) } else { Const::I32(v as i32) });
    if let Some(n) = int(&b) {
        match (o, n) {
            // + - << >> >>> | ^ with 0
            (0x6a | 0x6b | 0x72..=0x76 | 0x7c | 0x7d | 0x84..=0x88, 0) => return a,
            (0x6c | 0x6d | 0x7e | 0x7f, 1) => return a,
            (0x6c | 0x71 | 0x7e | 0x83, 0) => return b,
            (0x71 | 0x83, -1) => return a,
            (0x46, 0) => return simplify_op1(op::I32_EQZ, a),
            (0x51, 0) => return simplify_op1(op::I64_EQZ, a),
            (0x47, 0) if is_bool(&a) => return a,
            _ => {}
        }
        // (x + 1) + 2, and the same with minus.
        let (add, sub) = if wide { (0x7c, 0x7d) } else { (0x6a, 0x6b) };
        if (o == add || o == sub)
            && let E::Op2(inner, x, y) = &a
            && let (Some(m), true) = (int(y), *inner == add || *inner == sub)
        {
            let signed = |o: u16, v: i64| if o == add { v } else { v.wrapping_neg() };
            let mut total = signed(*inner, m).wrapping_add(signed(o, n));
            if !wide {
                total = total as i32 as i64;
            }
            let x = (**x).clone();
            return match total {
                0 => x,
                t if t < 0 && t != i64::MIN && (wide || t != i32::MIN as i64) => op2(sub, x, constant(-t)),
                t => op2(add, x, constant(t)),
            };
        }
    }
    if let Some(v) = float(&b) {
        match o {
            0x94 | 0xa2 | 0x95 | 0xa3 if v == 1.0 => return a,
            0x93 | 0xa1 if v == 0.0 && v.is_sign_positive() => return a,
            // Dividing by a power of two is exactly multiplying by its inverse, which is faster.
            0x95 | 0xa3 => {
                let inverse = 1.0 / v;
                let exact = v.is_normal() && inverse.is_normal() && v.to_bits() << 12 == 0;
                if exact && o == 0xa3 {
                    return op2(0xa2, a, E::Const(Const::F64(inverse.to_bits())));
                }
                if exact && (inverse as f32).is_normal() {
                    return op2(0x94, a, E::Const(Const::F32((inverse as f32).to_bits())));
                }
            }
            _ => {}
        }
    }
    op2(o, a, b)
}

fn eval1(o: u16, a: Const) -> Option<Const> {
    let f = |v: f64| (!v.is_nan()).then_some(Const::F64(v.to_bits()));
    let g = |v: f32| (!v.is_nan()).then_some(Const::F32(v.to_bits()));
    match a {
        Const::I32(v) => Some(match o {
            0x45 => Const::I32((v == 0) as i32),
            0x67 => Const::I32(v.leading_zeros() as i32),
            0x68 => Const::I32(v.trailing_zeros() as i32),
            0x69 => Const::I32(v.count_ones() as i32),
            0xac => Const::I64(v as i64),
            0xb2 => Const::F32((v as f32).to_bits()),
            0xb7 => Const::F64((v as f64).to_bits()),
            _ => return None,
        }),
        Const::I64(v) => Some(match o {
            0x50 => Const::I32((v == 0) as i32),
            0x79 => Const::I64(v.leading_zeros() as i64),
            0x7a => Const::I64(v.trailing_zeros() as i64),
            0x7b => Const::I64(v.count_ones() as i64),
            0xa7 => Const::I32(v as i32),
            0xb4 => Const::F32((v as f32).to_bits()),
            0xb9 => Const::F64((v as f64).to_bits()),
            0xbf => Const::F64(v as u64),
            _ => return None,
        }),
        Const::F32(v) => {
            let v = f32::from_bits(v);
            match o {
                0x8b => g(v.abs()),
                0x8c => g(-v),
                0x8d => g(v.ceil()),
                0x8e => g(v.floor()),
                0x8f => g(v.trunc()),
                0x90 => g(v.round_ties_even()),
                0x91 => g(v.sqrt()),
                0xbb => f(v as f64),
                0xfc00 => Some(Const::I32(v as i32)),
                0xfc04 => Some(Const::I64(v as i64)),
                _ => None,
            }
        }
        Const::F64(bits) => {
            let v = f64::from_bits(bits);
            match o {
                0x99 => f(v.abs()),
                0x9a => f(-v),
                0x9b => f(v.ceil()),
                0x9c => f(v.floor()),
                0x9d => f(v.trunc()),
                0x9e => f(v.round_ties_even()),
                0x9f => f(v.sqrt()),
                0xb6 => g(v as f32),
                0xbd => Some(Const::I64(bits as i64)),
                0xfc02 => Some(Const::I32(v as i32)),
                0xfc06 => Some(Const::I64(v as i64)),
                _ => None,
            }
        }
    }
}

macro_rules! eval_int {
    ($o:expr, $a:expr, $b:expr, $wrap:path, $unsigned:ty, $tests:expr, $ops:expr) => {{
        let (a, b) = ($a, $b);
        let (ua, ub) = (a as $unsigned, b as $unsigned);
        let test = |t: bool| Some(Const::I32(t as i32));
        if ($tests..$tests + 10).contains(&$o) {
            return match $o - $tests {
                0 => test(a == b),
                1 => test(a != b),
                2 => test(a < b),
                3 => test(ua < ub),
                4 => test(a > b),
                5 => test(ua > ub),
                6 => test(a <= b),
                7 => test(ua <= ub),
                8 => test(a >= b),
                _ => test(ua >= ub),
            };
        }
        $wrap(match $o.checked_sub($ops)? {
            0 => a.wrapping_add(b),
            1 => a.wrapping_sub(b),
            2 => a.wrapping_mul(b),
            3 => a.checked_div(b)?,
            5 if b == -1 => 0,
            5 => a.checked_rem(b)?,
            7 => a & b,
            8 => a | b,
            9 => a ^ b,
            10 => a.wrapping_shl(b as u32),
            11 => a.wrapping_shr(b as u32),
            12 => ua.wrapping_shr(b as u32) as _,
            13 => a.rotate_left(b as u32 % <$unsigned>::BITS),
            14 => a.rotate_right(b as u32 % <$unsigned>::BITS),
            _ => return None,
        })
    }};
}

macro_rules! eval_float {
    ($o:expr, $a:expr, $b:expr, $wrap:path, $tests:expr, $ops:expr) => {{
        let (a, b) = ($a, $b);
        let test = |t: bool| Some(Const::I32(t as i32));
        if ($tests..$tests + 6).contains(&$o) {
            return match $o - $tests {
                0 => test(a == b),
                1 => test(a != b),
                2 => test(a < b),
                3 => test(a > b),
                4 => test(a <= b),
                _ => test(a >= b),
            };
        }
        let v = match $o.checked_sub($ops)? {
            0 => a + b,
            1 => a - b,
            2 => a * b,
            3 => a / b,
            // The sign of zero differs between languages, so equal values are left alone.
            4 if a != b && !a.is_nan() && !b.is_nan() => a.min(b),
            5 if a != b && !a.is_nan() && !b.is_nan() => a.max(b),
            6 if !b.is_nan() => a.copysign(b),
            _ => return None,
        };
        if v.is_nan() {
            return None;
        }
        $wrap(v.to_bits())
    }};
}

fn eval2(o: u16, a: Const, b: Const) -> Option<Const> {
    Some(match (a, b) {
        (Const::I32(a), Const::I32(b)) => eval_int!(o, a, b, Const::I32, u32, 0x46, 0x6a),
        (Const::I64(a), Const::I64(b)) => eval_int!(o, a, b, Const::I64, u64, 0x51, 0x7c),
        (Const::F32(a), Const::F32(b)) => {
            eval_float!(o, f32::from_bits(a), f32::from_bits(b), Const::F32, 0x5b, 0x92)
        }
        (Const::F64(a), Const::F64(b)) => {
            eval_float!(o, f64::from_bits(a), f64::from_bits(b), Const::F64, 0x61, 0xa0)
        }
        _ => return None,
    })
}

/// Computes repeated work once: if an expression certainly runs and also occurs elsewhere, it gets a name.
fn share(e: &mut E, locals: &mut Vec<crate::wasm::ValTy>, facts: &Facts) {
    loop {
        let mut bound = Vec::new();
        e.visit(&mut |x| {
            if let E::Let(ls, ..) = x {
                bound.extend(ls.iter().copied());
            }
        });
        bound.sort_unstable();
        let mut found = Found::default();
        count(e, true, &bound, facts, &mut found);
        let best = found
            .into_values()
            .filter(|(_, n, certain)| *n > 1 && *certain)
            .map(|(e, ..)| e)
            // Ties are broken by the expression itself, so that the output doesn't depend on hashing.
            .max_by(|a, b| a.size().cmp(&b.size()).then_with(|| format!("{a:?}").cmp(&format!("{b:?}"))))
            .cloned();
        let Some(best) = best else { break };
        let l = locals.len();
        locals.push(best.types(locals, &facts.results)[0]);
        replace_all(e, &best, l);
        *e = let_(vec![l], best, std::mem::replace(e, truth(false)));
    }
    share_inner(e, locals, facts);
}

fn share_inner(e: &mut E, locals: &mut Vec<crate::wasm::ValTy>, facts: &Facts) {
    match e {
        E::If(c, a, b) => {
            share_inner(c, locals, facts);
            share(a, locals, facts);
            share(b, locals, facts);
        }
        E::Let(_, v, b) => {
            share_inner(v, locals, facts);
            share(b, locals, facts);
        }
        _ => e.children_mut().for_each(|c| share_inner(c, locals, facts)),
    }
}

/// Expressions by their fingerprints, with how often they occur, and whether one of these is certain to run.
type Found<'a> = HashMap<u64, (&'a E, usize, bool), BuildHasherDefault<Mix>>;

/// Counts each expression that is worth naming. Returns whether `e` has to stay where it is, because it has an effect
/// or uses a local that is bound inside the root, and otherwise its fingerprint.
fn count<'a>(e: &'a E, certain: bool, bound: &[Local], facts: &Facts, found: &mut Found<'a>) -> Option<u64> {
    let mut mix = Mix(0);
    match e {
        E::Local(l) if bound.binary_search(l).is_ok() => return None,
        E::Local(_) | E::Const(_) | E::Slot(_) => return Some(fingerprint(e)),
        E::Let(_, v, b) => {
            count(v, certain, bound, facts, found);
            count(b, certain, bound, facts, found);
            return None;
        }
        E::Op1(o, _) | E::Op2(o, ..) => mix.write_u64(*o as u64),
        E::Call(f, _) => mix.write_u64(1 << 20 | (*f as u64) << 32),
        E::If(..) => mix.write_u64(2 << 20),
        _ => mix.write_u64(3 << 20),
    }
    let mut free = !facts.starts(e);
    for (i, c) in e.children().enumerate() {
        // The branches of an `if` might not run.
        let certain = certain && (i == 0 || !matches!(e, E::If(..)));
        match count(c, certain, bound, facts, found) {
            Some(n) => mix.write_u64(n),
            None => free = false,
        }
    }
    if !free {
        return None;
    }
    let single = match e {
        E::Op1(_, a) => a.children().next().is_some(),
        E::Op2(..) => true,
        _ => false,
    };
    if single {
        let entry = found.entry(mix.0).or_insert((e, 0, false));
        // Another expression could have the same fingerprint.
        if entry.1 == 0 || entry.0 == e {
            entry.1 += 1;
            entry.2 |= certain;
        }
    }
    Some(mix.0)
}

fn replace_all(e: &mut E, what: &E, l: Local) {
    if e == what {
        *e = E::Local(l);
        return;
    }
    e.children_mut().for_each(|c| replace_all(c, what, l));
}
