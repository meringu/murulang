//! A function as one flat list of operations, with every call copied in, loops and lists unrolled, and both sides
//! of an `if` worked out when the point decides which one counts. That form can be run on points, on whole regions and backwards, and written as GLSL.

use crate::ir::{Body, Const, E, Func};
use crate::lower::Lowered;
use crate::wasm::{Code, Instr, Module, ValTy, mem, op};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::rc::Rc;

/// Distances that come from outside the program, such as those to an imported mesh.
pub trait Outside {
    /// The distance from a point, and the direction in which it grows. It never grows faster than the point moves.
    fn distance(&self, index: usize, p: [f64; 3]) -> (f64, [f64; 3]);
}

/// For programs that import nothing from outside.
pub struct Nothing;

impl Outside for Nothing {
    fn distance(&self, _: usize, _: [f64; 3]) -> (f64, [f64; 3]) {
        (f64::INFINITY, [0.0; 3])
    }
}

type Reg = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Op {
    Input(u32),
    /// The bits of an `f64`.
    Real(u64),
    Int(i64),
    One(u16, Reg),
    Two(u16, Reg, Reg),
    /// A function of `std/math`; the second operand is only for `atan2`.
    Curve(Curve, Reg, Reg),
    /// The second if the first isn't 0, otherwise the third.
    Choose(Reg, Reg, Reg),
    Outside(u32, [Reg; 3]),
}

/// Functions that a graphics card has too. The library works them out in many small steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Curve {
    Sin,
    Cos,
    Atan,
    Atan2,
    Exp,
    Log,
}

/// Their names in `std/math`.
pub(crate) const CURVES: [(&str, Curve); 6] = [
    ("sin", Curve::Sin),
    ("cos", Curve::Cos),
    ("atan", Curve::Atan),
    ("atan2", Curve::Atan2),
    ("exp", Curve::Exp),
    ("log", Curve::Log),
];

impl Curve {
    fn at(self, x: f64, y: f64) -> f64 {
        match self {
            Curve::Sin => x.sin(),
            Curve::Cos => x.cos(),
            Curve::Atan => x.atan(),
            Curve::Atan2 => x.atan2(y),
            Curve::Exp => x.exp(),
            Curve::Log => x.ln(),
        }
    }

    /// How fast it changes with each operand.
    fn rates(self, x: f64, y: f64) -> (f64, f64) {
        match self {
            Curve::Sin => (x.cos(), 0.0),
            Curve::Cos => (-x.sin(), 0.0),
            Curve::Atan => (1.0 / (1.0 + x * x), 0.0),
            Curve::Atan2 => (y / (x * x + y * y), -x / (x * x + y * y)),
            Curve::Exp => (x.exp(), 0.0),
            Curve::Log => (1.0 / x, 0.0),
        }
    }

    fn range(self, a: Range, b: Range) -> Range {
        use std::f64::consts::{FRAC_PI_2, PI, TAU};
        // Room for the last digit, which doesn't always go up when the operand does
        let wider = |r: Range| Range::new(r.low - 1e-15 * r.low.abs(), r.high + 1e-15 * r.high.abs());
        match self {
            Curve::Cos => Curve::Sin.range(Range::new(a.low + FRAC_PI_2, a.high + FRAC_PI_2), b),
            Curve::Sin => {
                // Large angles lose the digits that tell where they are in a turn.
                if !(a.high - a.low < TAU && a.low.abs().max(a.high.abs()) < 1e6) {
                    return Range::new(-1.0, 1.0);
                }
                let passes = |top: f64| ((a.high - top) / TAU).floor() >= ((a.low - top) / TAU).ceil();
                let (x, y) = (a.low.sin(), a.high.sin());
                let low = if passes(-FRAC_PI_2) { -1.0 } else { x.min(y) - 1e-9 };
                let high = if passes(FRAC_PI_2) { 1.0 } else { x.max(y) + 1e-9 };
                Range::new(low.max(-1.0), high.min(1.0))
            }
            // Behind the origin the angle jumps from pi to -pi.
            Curve::Atan2 if b.low <= 0.0 && a.has(0.0) => Range::new(-PI, PI),
            Curve::Atan2 => {
                wider(Range::of(&[a.low.atan2(b.low), a.low.atan2(b.high), a.high.atan2(b.low), a.high.atan2(b.high)]))
            }
            Curve::Log if a.low <= 0.0 => Range::ANY,
            _ => wider(Range::of(&[self.at(a.low, 0.0), self.at(a.high, 0.0)])),
        }
    }

    fn glsl(self, a: &str, b: &str) -> String {
        match self {
            Curve::Sin => format!("sin({a})"),
            Curve::Cos => format!("cos({a})"),
            Curve::Atan => format!("atan({a})"),
            // GLSL leaves the angle of (0, 0) open.
            Curve::Atan2 => format!("{a} == 0.0 && {b} == 0.0 ? 0.0 : atan({a}, {b})"),
            Curve::Exp => format!("exp({a})"),
            Curve::Log => format!("log({a})"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tape {
    ops: Vec<Op>,
    inputs: usize,
}

const TOO_LARGE: usize = 60_000;
/// Marks the module that stands for something outside. No loop in a Murulang module looks like this.
const OUTSIDE: i64 = 0x6d75_7275_0000_0000;

/// A module with `shape : ((f64, f64, f64)) -> f64`, which a tape recognises as `Outside` number `index`.
pub fn outside_module(index: u32) -> Vec<u8> {
    let code = Code {
        name: "shape".into(),
        params: vec![ValTy::F64; 3],
        results: vec![ValTy::F64],
        locals: vec![],
        body: vec![
            Instr::Loop(vec![ValTy::F64]),
            Instr::Const(Const::I64(OUTSIDE | index as i64)),
            Instr::Drop,
            Instr::Const(Const::F64(0)),
            Instr::End,
        ],
        export: Some("shape".into()),
    };
    let interface = "shape : ((f64, f64, f64)) -> f64\n".into();
    Module { imports: vec![], funcs: vec![code], memory: None, table: vec![], interface }.encode()
}

/// Marks a constant that stands for an input: a NaN that no program can write.
pub(crate) const MARK: u64 = 0x7ff8_6b6e_0000_0000;

/// Calls inside calls, and calls in all, before a model counts as one that never ends.
const MAX_DEPTH: usize = 150;
const MAX_CALLS: usize = 100_000;

/// Runs a program while compiling, as far as it doesn't depend on the inputs. What does depend on them becomes
/// operations. So loops end and lists have a length before the tape exists.
struct Build<'a> {
    funcs: &'a [Func],
    ops: Vec<Op>,
    seen: HashMap<Op, Reg>,
    memory: Memory,
    depth: usize,
    calls: usize,
}

/// What each address holds, with the instruction that loads it. The rest is 0.
#[derive(Clone)]
struct Memory {
    cells: Rc<BTreeMap<i64, (u16, Reg)>>,
    /// The program's constants, by address. Lists of numbers are among them.
    bytes: Rc<BTreeMap<i64, u8>>,
    /// Where unused memory starts.
    top: i64,
}

enum Flow {
    Done(Vec<Reg>),
    /// The function calls itself as the last thing it does.
    Again(Vec<Reg>),
}

impl Build<'_> {
    fn push(&mut self, op: Op) -> Result<Reg, String> {
        if let Some(r) = self.seen.get(&op) {
            return Ok(*r);
        }
        if self.ops.len() == TOO_LARGE {
            return Err("this model is too large".into());
        }
        self.ops.push(op);
        self.seen.insert(op, self.ops.len() as Reg - 1);
        Ok(self.ops.len() as Reg - 1)
    }

    fn known(&self, r: Reg) -> Option<Op> {
        Some(self.ops[r as usize]).filter(|o| matches!(o, Op::Int(_) | Op::Real(_)))
    }

    fn whole(&self, r: Reg) -> Result<i64, String> {
        match self.ops[r as usize] {
            Op::Int(n) => Ok(n),
            _ => {
                Err("a model can't have a list whose length depends on the point or on a number that can be pulled"
                    .into())
            }
        }
    }

    /// An operation, or its result if that is known already.
    fn work(&mut self, code: u16, a: Reg, b: Option<Reg>) -> Result<Reg, String> {
        let known = self.known(a).zip(b.map_or(Some(Op::Int(0)), |b| self.known(b)));
        if let Some(done) = known.and_then(|(x, y)| fold(code, x, y)) {
            return self.push(done);
        }
        self.push(match b {
            Some(b) => Op::Two(code, a, b),
            None => Op::One(code, a),
        })
    }

    fn call(&mut self, id: usize, args: Vec<Reg>) -> Result<Vec<Reg>, String> {
        let f = &self.funcs[id];
        self.calls += 1;
        if self.depth == MAX_DEPTH || self.calls > MAX_CALLS {
            return Err(format!(
                "`{}` calls itself too often. In a model, what ends the repeating has to be a whole number, such as an \
                 `i32` that counts down",
                f.name
            ));
        }
        let e = match &f.body {
            Body::Ir(e) => e,
            Body::Raw(code) => {
                let mark = code.iter().find_map(|i| match i {
                    Instr::Const(Const::I64(n)) if n & !0xffff_ffff == OUTSIDE => Some(*n as u32),
                    _ => None,
                });
                let index = mark
                    .ok_or_else(|| format!("a model can't use `{}`, because it comes from a `.wasm` file", f.name))?;
                return Ok(vec![self.push(Op::Outside(index, [args[0], args[1], args[2]]))?]);
            }
            Body::Host { .. } => return Err(format!("a model can't use `{}`", f.name)),
        };
        // Nothing is ever freed or changed in place here, so nobody has to count who holds a block.
        match f.name.as_str() {
            "dup!" | "release!" | "free!" => return Ok(vec![]),
            "fits!" => return Ok(vec![self.push(Op::Int(0))?]),
            name => {
                if let Some((_, curve)) = CURVES.iter().find(|c| name.strip_suffix('!') == Some(c.0)) {
                    let (a, b) = (args[0], args.get(1).copied().unwrap_or(args[0]));
                    return Ok(vec![match (self.known(a), self.known(b)) {
                        (Some(Op::Real(x)), Some(Op::Real(y))) => {
                            self.push(Op::Real(curve.at(f64::from_bits(x), f64::from_bits(y)).to_bits()))?
                        }
                        _ => self.push(Op::Curve(*curve, a, b))?,
                    }]);
                }
            }
        }
        self.depth += 1;
        let mut locals = args;
        let out = loop {
            locals.resize(f.locals.len(), 0);
            match self.last(e, &mut locals, id)? {
                Flow::Done(out) => break out,
                Flow::Again(args) => locals = args,
            }
            self.calls += 1;
            if self.calls > MAX_CALLS {
                return Err(format!("`{}` never stops", f.name));
            }
        };
        self.depth -= 1;
        Ok(out)
    }

    /// An expression whose value is the result of function `id`.
    fn last(&mut self, e: &E, locals: &mut Vec<Reg>, id: usize) -> Result<Flow, String> {
        match e {
            E::Let(names, value, body) => {
                self.bind(names, value, locals)?;
                self.last(body, locals, id)
            }
            E::If(c, a, b) => {
                let test = self.one(c, locals)?;
                match self.known(test) {
                    Some(Op::Int(0)) => self.last(b, locals, id),
                    Some(_) => self.last(a, locals, id),
                    None => Ok(Flow::Done(self.both(test, a, b, locals)?)),
                }
            }
            E::Call(to, args) if *to == id => Ok(Flow::Again(self.many(args, locals)?)),
            e => Ok(Flow::Done(self.expr(e, locals)?)),
        }
    }

    fn bind(&mut self, names: &[usize], value: &E, locals: &mut Vec<Reg>) -> Result<(), String> {
        let value = self.expr(value, locals)?;
        names.iter().zip(value).for_each(|(l, v)| locals[*l] = v);
        Ok(())
    }

    /// Works out both sides of an `if` whose condition isn't known.
    fn both(&mut self, c: Reg, a: &E, b: &E, locals: &mut Vec<Reg>) -> Result<Vec<Reg>, String> {
        let before = self.memory.clone();
        let a = self.expr(a, locals)?;
        let after = std::mem::replace(&mut self.memory, before);
        let b = self.expr(b, locals)?;
        self.memory.top = self.memory.top.max(after.top);
        if !Rc::ptr_eq(&after.cells, &self.memory.cells) {
            for (at, (ty, x)) in after.cells.iter() {
                let new = match self.memory.cells.get(at) {
                    Some((other, y)) if other == ty && x != y => self.push(Op::Choose(c, *x, *y))?,
                    Some(_) => continue,
                    None => *x,
                };
                Rc::make_mut(&mut self.memory.cells).insert(*at, (*ty, new));
            }
        }
        a.into_iter().zip(b).map(|(a, b)| if a == b { Ok(a) } else { self.push(Op::Choose(c, a, b)) }).collect()
    }

    fn one(&mut self, e: &E, locals: &mut Vec<Reg>) -> Result<Reg, String> {
        Ok(self.expr(e, locals)?[0])
    }

    fn many(&mut self, items: &[E], locals: &mut Vec<Reg>) -> Result<Vec<Reg>, String> {
        let mut out = Vec::new();
        for i in items {
            out.extend(self.expr(i, locals)?);
        }
        Ok(out)
    }

    fn expr(&mut self, e: &E, locals: &mut Vec<Reg>) -> Result<Vec<Reg>, String> {
        let op = match e {
            E::Const(Const::I32(n)) => Op::Int(*n as i64),
            E::Const(Const::I64(n)) => Op::Int(*n),
            E::Const(Const::F32(b)) => Op::Real((f32::from_bits(*b) as f64).to_bits()),
            E::Const(Const::F64(b)) if b & !0xffff_ffff == MARK => Op::Input(*b as u32),
            E::Const(Const::F64(b)) => Op::Real(*b),
            E::Local(l) => return Ok(vec![locals[*l]]),
            E::Op1(o, a) => {
                let a = self.one(a, locals)?;
                return Ok(vec![self.work(*o, a, None)?]);
            }
            E::Op2(o, a, b) => {
                let a = self.one(a, locals)?;
                let b = self.one(b, locals)?;
                return Ok(vec![self.work(*o, a, Some(b))?]);
            }
            E::Let(names, value, body) => {
                self.bind(names, value, locals)?;
                return self.expr(body, locals);
            }
            E::Multi(items) => return self.many(items, locals),
            E::Call(id, args) => {
                let args = self.many(args, locals)?;
                return self.call(*id, args);
            }
            E::If(c, a, b) => {
                let c = self.one(c, locals)?;
                return match self.known(c) {
                    Some(Op::Int(0)) => self.expr(b, locals),
                    Some(_) => self.expr(a, locals),
                    None => self.both(c, a, b, locals),
                };
            }
            E::Mem(code, offset, args) => {
                let args = self.many(args, locals)?;
                return self.remember(*code, *offset, &args);
            }
            E::Slot(_) => return Err("a model can't pass functions to the page".into()),
        };
        Ok(vec![self.push(op)?])
    }

    fn remember(&mut self, code: u16, offset: u32, args: &[Reg]) -> Result<Vec<Reg>, String> {
        let at = |b: &Self| Ok::<i64, String>(b.whole(args[0])? + offset as i64);
        match code {
            mem::GLOBAL_GET => Ok(vec![self.push(Op::Int(self.memory.top))?]),
            mem::GLOBAL_SET => {
                self.memory.top = self.whole(args[0])?;
                Ok(vec![])
            }
            // Always enough
            mem::SIZE => Ok(vec![self.push(Op::Int(0xffff))?]),
            mem::COPY => {
                let (to, from, n) = (self.whole(args[0])?, self.whole(args[1])?, self.whole(args[2])?);
                let moved: Vec<_> = self.memory.cells.range(from..from + n).map(|(k, v)| (k - from + to, *v)).collect();
                let bytes: Vec<_> = self.memory.bytes.range(from..from + n).map(|(k, v)| (k - from + to, *v)).collect();
                if !moved.is_empty() {
                    Rc::make_mut(&mut self.memory.cells).extend(moved);
                }
                if !bytes.is_empty() {
                    Rc::make_mut(&mut self.memory.bytes).extend(bytes);
                }
                Ok(vec![])
            }
            mem::UNREACHABLE => Err("this model stops with an error, such as reading past the end of a list".into()),
            mem::STORE_BYTE => Err("a model can't use text".into()),
            _ if mem::result(code).is_some() => {
                let at = at(self)?;
                match self.memory.cells.get(&at) {
                    Some((ty, r)) if *ty == code => Ok(vec![*r]),
                    Some(_) => Err("a model can't use text".into()),
                    None => {
                        let mut bits = 0;
                        for (i, b) in self.memory.bytes.range(at..at + width(code)) {
                            bits |= (*b as u64) << (8 * (i - at));
                        }
                        Ok(vec![self.push(match mem::result(code) {
                            Some(ValTy::F64) if bits & !0xffff_ffff == MARK => Op::Input(bits as u32),
                            Some(ValTy::F64) => Op::Real(bits),
                            Some(ValTy::F32) => Op::Real((f32::from_bits(bits as u32) as f64).to_bits()),
                            Some(ValTy::I32) => Op::Int(bits as i32 as i64),
                            _ => Op::Int(bits as i64),
                        })?])
                    }
                }
            }
            _ if args.len() == 2 => {
                let at = at(self)?;
                Rc::make_mut(&mut self.memory.cells).insert(at, (code - 14, args[1]));
                Ok(vec![])
            }
            _ => Err("a model can't use this much memory".into()),
        }
    }
}

/// How many bytes an instruction loads.
fn width(code: u16) -> i64 {
    match (code, mem::result(code)) {
        (mem::LOAD_BYTE, _) => 1,
        (_, Some(ValTy::F64 | ValTy::I64)) => 8,
        _ => 4,
    }
}

/// The result of an operation on numbers that are known. None if it has to wait, or can't be kept exactly.
fn fold(code: u16, x: Op, y: Op) -> Option<Op> {
    let info = op::info(code);
    let result = if let (Op::Int(x), Op::Int(y)) = (x, y) {
        let small = info.operand == ValTy::I32;
        let (bits, sx, sy) = if small { (32, x as i32 as i64, y as i32 as i64) } else { (64, x, y) };
        let unsigned = |v: i64| if small { v as u32 as u64 } else { v as u64 };
        let (ux, uy) = (unsigned(x), unsigned(y));
        let by = (y & (bits - 1)) as u32;

        match info.name.split_once('.').unwrap().1 {
            "eqz" => (sx == 0) as i64,
            "eq" => (sx == sy) as i64,
            "ne" => (sx != sy) as i64,
            "lt_s" => (sx < sy) as i64,
            "lt_u" => (ux < uy) as i64,
            "gt_s" => (sx > sy) as i64,
            "gt_u" => (ux > uy) as i64,
            "le_s" => (sx <= sy) as i64,
            "le_u" => (ux <= uy) as i64,
            "ge_s" => (sx >= sy) as i64,
            "ge_u" => (ux >= uy) as i64,
            "clz" => ux.leading_zeros() as i64 - (64 - bits),
            "ctz" => (ux.trailing_zeros() as i64).min(bits),
            "popcnt" => ux.count_ones() as i64,
            "add" => sx.wrapping_add(sy),
            "sub" => sx.wrapping_sub(sy),
            "mul" => sx.wrapping_mul(sy),
            "div_s" => sx.checked_div(sy)?,
            "rem_s" => sx.checked_rem(sy)?,
            "div_u" => ux.checked_div(uy)? as i64,
            "rem_u" => ux.checked_rem(uy)? as i64,
            "and" => sx & sy,
            "or" => sx | sy,
            "xor" => sx ^ sy,
            "shl" => sx.wrapping_shl(by),
            "shr_s" => sx.wrapping_shr(by),
            "shr_u" => (ux >> by) as i64,
            "wrap_i64" | "extend_i32_s" => x,
            "extend_i32_u" => ux as i64,
            "convert_i32_s" | "convert_i64_s" => return Some(Op::Real((x as f64).to_bits())),
            _ => return None,
        }
    } else {
        if whole(code) || info.name.contains("reinterpret") {
            return None;
        }
        let bits = |v: Op| match v {
            Op::Real(b) => f64::from_bits(b),
            Op::Int(n) => n as f64,
            _ => f64::NAN,
        };
        let v = apply(code, bits(x), bits(y));
        if is_float(info.result) {
            return Some(Op::Real(v.to_bits()));
        }
        v as i64
    };
    Some(Op::Int(if info.result == ValTy::I32 { result as i32 as i64 } else { result }))
}

fn each_input(op: &mut Op, mut f: impl FnMut(&mut Reg)) {
    match op {
        Op::Input(_) | Op::Real(_) | Op::Int(_) => {}
        Op::One(_, a) => f(a),
        Op::Two(_, a, b) | Op::Curve(_, a, b) => [a, b].into_iter().for_each(f),
        Op::Choose(a, b, c) => [a, b, c].into_iter().for_each(f),
        Op::Outside(_, p) => p.iter_mut().for_each(f),
    }
}

/// A range of values. Everything a register can be in a region is in its range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub low: f64,
    pub high: f64,
}

impl Range {
    pub fn new(low: f64, high: f64) -> Self {
        // Not a number means that anything is possible.
        if low <= high { Range { low, high } } else { Range::ANY }
    }
    const ANY: Range = Range { low: f64::NEG_INFINITY, high: f64::INFINITY };

    fn at(v: f64) -> Self {
        Range::new(v, v)
    }
    fn of(corners: &[f64]) -> Self {
        if corners.iter().any(|c| c.is_nan()) {
            return Range::ANY;
        }
        Range::new(
            corners.iter().copied().fold(f64::INFINITY, f64::min),
            corners.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )
    }
    fn single(self) -> bool {
        self.low == self.high
    }
    fn has(self, v: f64) -> bool {
        self.low <= v && v <= self.high
    }
    fn hull(self, o: Range) -> Range {
        Range { low: self.low.min(o.low), high: self.high.max(o.high) }
    }
}

/// How many points `distances` does at once.
pub const LANES: usize = 32;

/// Room for the workings, to use again.
#[derive(Default)]
pub struct Scratch {
    lanes: Vec<[f64; LANES]>,
}

impl Tape {
    /// The function `id`, which takes a point and has one real result. The rest of the `inputs` are marked constants.
    pub(crate) fn new(program: &Lowered, id: usize, inputs: usize) -> Result<Tape, String> {
        let funcs = &program.funcs[..];
        let start = program.data_start as i64;
        let bytes = Rc::new(program.data.iter().enumerate().map(|(i, b)| (start + i as i64, *b)).collect());
        let top = (start + program.data.len() as i64 + 15) & !15;
        let memory = Memory { cells: Rc::default(), bytes, top };
        let mut b = Build { funcs, ops: vec![], seen: HashMap::new(), memory, depth: 0, calls: 0 };
        for i in 0..inputs {
            b.push(Op::Input(i as u32))?;
        }
        let out = b.call(id, vec![0, 1, 2])?[0];
        let mut ops = b.ops;
        ops.truncate(out as usize + 1);
        if (out as usize) < inputs {
            // The result is an input. An operation of its own keeps "the last one is the result" true.
            ops = (0..inputs as u32).map(Op::Input).collect();
            ops.push(Op::Two(op::sub(ValTy::F64), out, inputs as Reg + 1));
            let at = ops.len() - 1;
            ops.insert(at, Op::Real(0));
            if let Some(Op::Two(_, _, z)) = ops.last_mut() {
                *z = at as Reg;
            }
        }
        Ok(Tape { ops, inputs }.without_unused())
    }

    /// Drops operations that the result doesn't need.
    fn without_unused(mut self) -> Tape {
        let mut used = vec![false; self.ops.len()];
        *used.last_mut().unwrap() = true;
        for i in (0..self.ops.len()).rev() {
            if used[i] {
                each_input(&mut self.ops[i], |r| used[*r as usize] = true);
            }
        }
        let mut place = vec![0; self.ops.len()];
        let mut out = Vec::new();
        for (i, op) in self.ops.iter().enumerate() {
            if used[i] {
                let mut op = *op;
                each_input(&mut op, |r| *r = place[*r as usize]);
                place[i] = out.len() as Reg;
                out.push(op);
            }
        }
        Tape { ops: out, inputs: self.inputs }
    }

    pub fn len(&self) -> usize {
        self.ops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// The numbers of the outside distances it uses.
    pub fn outsides(&self) -> Vec<u32> {
        let mut found: Vec<u32> =
            self.ops.iter().filter_map(|o| if let Op::Outside(i, _) = o { Some(*i) } else { None }).collect();
        found.sort();
        found.dedup();
        found
    }

    fn run(&self, inputs: &[f64], outside: &dyn Outside) -> Vec<f64> {
        let mut v: Vec<f64> = Vec::with_capacity(self.ops.len());
        for op in &self.ops {
            let x = match *op {
                Op::Input(i) => inputs[i as usize],
                Op::Real(b) => f64::from_bits(b),
                Op::Int(n) => n as f64,
                Op::One(o, a) => apply(o, v[a as usize], 0.0),
                Op::Two(o, a, b) => apply(o, v[a as usize], v[b as usize]),
                Op::Curve(c, a, b) => c.at(v[a as usize], v[b as usize]),
                Op::Choose(c, a, b) => v[if v[c as usize] != 0.0 { a } else { b } as usize],
                Op::Outside(i, p) => outside.distance(i as usize, p.map(|r| v[r as usize])).0,
            };
            v.push(x);
        }
        v
    }

    pub fn value(&self, inputs: &[f64], outside: &dyn Outside) -> f64 {
        *self.run(inputs, outside).last().unwrap()
    }

    /// The value, and how fast it changes with each input. Works backwards from the result, so it costs little more than
    /// the value however many inputs there are.
    pub fn slopes(&self, inputs: &[f64], outside: &dyn Outside) -> (f64, Vec<f64>) {
        let v = self.run(inputs, outside);
        let mut rate = vec![0.0; v.len()];
        let mut out = vec![0.0; self.inputs];
        *rate.last_mut().unwrap() = 1.0;
        for (i, op) in self.ops.iter().enumerate().rev() {
            let r = rate[i];
            if r == 0.0 {
                continue;
            }
            // The rate is infinite at the root of 0. Any finite answer is as good there.
            let mut add = |to: Reg, by: f64| {
                if by.is_finite() {
                    rate[to as usize] += r * by;
                }
            };
            match *op {
                Op::Input(n) => out[n as usize] += r,
                Op::Real(_) | Op::Int(_) => {}
                Op::One(o, a) => add(a, rates(o, v[a as usize], 0.0).0),
                Op::Two(o, a, b) => {
                    let (x, y) = rates(o, v[a as usize], v[b as usize]);
                    add(a, x);
                    add(b, y);
                }
                Op::Curve(c, a, b) => {
                    let (x, y) = c.rates(v[a as usize], v[b as usize]);
                    add(a, x);
                    add(b, y);
                }
                Op::Choose(c, a, b) => add(if v[c as usize] != 0.0 { a } else { b }, 1.0),
                Op::Outside(n, p) => {
                    let (_, d) = outside.distance(n as usize, p.map(|r| v[r as usize]));
                    p.iter().zip(d).for_each(|(p, d)| add(*p, d));
                }
            }
        }
        (*v.last().unwrap(), out)
    }

    /// The distances from up to `LANES` points, with the same knobs.
    pub fn distances(
        &self,
        points: &[[f64; 3]],
        knobs: &[f64],
        outside: &dyn Outside,
        scratch: &mut Scratch,
    ) -> [f64; LANES] {
        assert!(points.len() <= LANES);
        let v = &mut scratch.lanes;
        v.resize(v.len().max(self.ops.len()), [0.0; LANES]);
        for (i, op) in self.ops.iter().enumerate() {
            let (done, rest) = v.split_at_mut(i);
            let to = &mut rest[0];
            match *op {
                Op::Input(n @ 0..3) => points.iter().zip(to).for_each(|(p, t)| *t = p[n as usize]),
                Op::Input(n) => *to = [knobs[n as usize - 3]; LANES],
                Op::Real(b) => *to = [f64::from_bits(b); LANES],
                Op::Int(n) => *to = [n as f64; LANES],
                Op::One(o, a) => lanes1(o, &done[a as usize], to),
                Op::Two(o, a, b) => lanes2(o, &done[a as usize], &done[b as usize], to),
                Op::Curve(c, a, b) => zip(&done[a as usize], &done[b as usize], to, |x, y| c.at(x, y)),
                Op::Choose(c, a, b) => {
                    let (c, a, b) = (&done[c as usize], &done[a as usize], &done[b as usize]);
                    (0..LANES).for_each(|i| to[i] = if c[i] != 0.0 { a[i] } else { b[i] });
                }
                Op::Outside(n, p) => (0..points.len())
                    .for_each(|i| to[i] = outside.distance(n as usize, p.map(|r| done[r as usize][i])).0),
            }
        }
        v[self.ops.len() - 1]
    }

    /// Every value the function can have in a region is in the range, up to rounding. The tape does the same as this one within that
    /// region, without the work that can't matter there.
    pub fn region(&self, inputs: &[Range], outside: &dyn Outside) -> (Range, Tape) {
        let mut v: Vec<Range> = Vec::with_capacity(self.ops.len());
        // An operation that always gives the same as an earlier one is replaced by it.
        let mut same: Vec<Reg> = Vec::with_capacity(self.ops.len());
        let mut simpler = false;
        for (i, op) in self.ops.iter().enumerate() {
            let get = |r: Reg| v[r as usize];
            let mut alias = i as Reg;
            let range = match *op {
                Op::Input(n) => inputs[n as usize],
                Op::Real(b) => Range::at(f64::from_bits(b)),
                Op::Int(n) => Range::at(n as f64),
                Op::One(o, a) => range1(o, get(a)),
                Op::Curve(c, a, b) => c.range(get(a), get(b)),
                Op::Two(o, a, b) => {
                    let (x, y) = (get(a), get(b));
                    match op::info(o).name {
                        "f64.min" | "f32.min" if x.high < y.low => alias = a,
                        "f64.min" | "f32.min" if y.high < x.low => alias = b,
                        "f64.max" | "f32.max" if x.low > y.high => alias = a,
                        "f64.max" | "f32.max" if y.low > x.high => alias = b,
                        _ => {}
                    }
                    // A square is never negative, which its two factors don't know on their own.
                    if a == b && o == F64_MUL {
                        square(x)
                    } else if let (F64_SUB, Some(r)) = (o, self.remainder(&v, a, b)) {
                        let plain = range2(o, x, y);
                        Range::new(plain.low.max(r.low), plain.high.min(r.high))
                    } else {
                        range2(o, x, y)
                    }
                }
                Op::Choose(c, a, b) => {
                    let test = get(c);
                    if !test.has(0.0) {
                        alias = a;
                        get(a)
                    } else if test.single() {
                        alias = b;
                        get(b)
                    } else {
                        get(a).hull(get(b))
                    }
                }
                Op::Outside(n, p) => {
                    let p = p.map(get);
                    let middle = p.map(|r| (r.low + r.high) / 2.0);
                    let reach = p.iter().map(|r| ((r.high - r.low) / 2.0).powi(2)).sum::<f64>().sqrt();
                    if reach.is_finite() {
                        let d = outside.distance(n as usize, middle).0;
                        Range::new(d - reach, d + reach)
                    } else {
                        Range::ANY
                    }
                }
            };
            v.push(range);
            simpler |= alias != i as Reg;
            same.push(if alias == i as Reg { alias } else { same[alias as usize] });
        }
        let range = *v.last().unwrap();
        if !simpler {
            return (range, self.clone());
        }
        let mut ops = self.ops.clone();
        ops.iter_mut().for_each(|op| each_input(op, |r| *r = same[*r as usize]));
        ops.truncate(*same.last().unwrap() as usize + 1);
        (range, Tape { ops, inputs: self.inputs }.without_unused())
    }

    /// The range of `x - round(x / d) * d`, which is at most half of d however large x is. Sine and cosine start with
    /// this, and so do shapes that repeat.
    fn remainder(&self, v: &[Range], x: Reg, taken: Reg) -> Option<Range> {
        let Op::Two(F64_MUL, a, b) = self.ops[taken as usize] else { return None };
        for (turns, by) in [(a, b), (b, a)] {
            let Op::One(F64_NEAREST, q) = self.ops[turns as usize] else { continue };
            let Op::Two(F64_DIV, over, d) = self.ops[q as usize] else { continue };
            let (d, by, turns) = (v[d as usize], v[by as usize], v[turns as usize]);
            if over == x && d.single() && by.single() && (d.low - by.low).abs() < 1e-6 * d.low.abs() {
                let slip = (d.low - by.low).abs() * turns.low.abs().max(turns.high.abs());
                let most = d.low.abs() / 2.0 * (1.0 + 1e-12) + slip;
                return Some(Range::new(-most, most));
            }
        }
        None
    }

    /// `float shape(vec3 p)` in GLSL ES 3.0. Inputs after the first three are in `float knob[]`, and outside distances
    /// come from `float outside(int index, vec3 p)`.
    pub fn glsl(&self) -> Result<String, String> {
        let mut out = String::from("float shape(vec3 p) {\n");
        let mut names: Vec<String> = Vec::new();
        let mut real: Vec<bool> = Vec::new();
        for (i, op) in self.ops.iter().enumerate() {
            let get = |r: Reg| names[r as usize].as_str();
            let (is_real, text, plain) = match *op {
                Op::Input(n @ 0..3) => (true, format!("p.{}", ["x", "y", "z"][n as usize]), true),
                Op::Input(n) => (true, format!("knob[{}]", n - 3), true),
                Op::Real(b) => {
                    let v = f64::from_bits(b);
                    if !(v as f32).is_finite() {
                        return Err("a model can't use infinity".into());
                    }
                    (true, format!("({v:e})"), true)
                }
                Op::Int(n) => {
                    let n = i32::try_from(n).map_err(|_| "a model can't use whole numbers this large yet")?;
                    (false, if n == i32::MIN { "(-2147483647 - 1)".into() } else { format!("({n})") }, true)
                }
                Op::One(o, a) => (is_float(op::info(o).result), glsl_op(o, get(a), "")?, false),
                Op::Two(o, a, b) => (is_float(op::info(o).result), glsl_op(o, get(a), get(b))?, false),
                Op::Curve(c, a, b) => (true, c.glsl(get(a), get(b)), false),
                Op::Choose(c, a, b) => (real[a as usize], format!("{} != 0 ? {} : {}", get(c), get(a), get(b)), false),
                Op::Outside(n, [x, y, z]) => {
                    (true, format!("outside({n}, vec3({}, {}, {}))", get(x), get(y), get(z)), false)
                }
            };
            real.push(is_real);
            names.push(if plain {
                text
            } else {
                writeln!(out, "{} v{i} = {text};", if is_real { "float" } else { "int" }).unwrap();
                format!("v{i}")
            });
        }
        writeln!(out, "return {};\n}}", names.last().unwrap()).unwrap();
        Ok(out)
    }

    /// Finds the operations that only GLSL refuses, so that a model fails when it is compiled.
    pub(crate) fn check(&self) -> Result<(), String> {
        for op in &self.ops {
            if let Op::One(o, _) | Op::Two(o, ..) = op {
                glsl_op(*o, "", "")?;
            }
        }
        Ok(())
    }
}

fn is_float(ty: ValTy) -> bool {
    matches!(ty, ValTy::F32 | ValTy::F64)
}

fn glsl_op(code: u16, a: &str, b: &str) -> Result<String, String> {
    let info = op::info(code);
    let (_, name) = info.name.split_once('.').unwrap();
    let float = is_float(info.operand);
    Ok(match name {
        "eqz" => format!("int({a} == 0)"),
        "eq" => format!("int({a} == {b})"),
        "ne" => format!("int({a} != {b})"),
        "lt" | "lt_s" => format!("int({a} < {b})"),
        "gt" | "gt_s" => format!("int({a} > {b})"),
        "le" | "le_s" => format!("int({a} <= {b})"),
        "ge" | "ge_s" => format!("int({a} >= {b})"),
        "add" => format!("{a} + {b}"),
        "sub" => format!("{a} - {b}"),
        "mul" => format!("{a} * {b}"),
        "div" | "div_s" => format!("{a} / {b}"),
        "rem_s" => format!("{a} % {b}"),
        "and" => format!("{a} & {b}"),
        "or" => format!("{a} | {b}"),
        "xor" => format!("{a} ^ {b}"),
        "neg" => format!("-{a}"),
        "nearest" => format!("roundEven({a})"),
        "abs" | "ceil" | "floor" | "trunc" | "sqrt" if float => format!("{name}({a})"),
        "min" | "max" if float => format!("{name}({a}, {b})"),
        "copysign" => format!("{b} < 0.0 ? -abs({a}) : abs({a})"),
        "wrap_i64" | "extend_i32_s" | "demote_f64" | "promote_f32" => a.to_string(),
        n if n.starts_with("convert_i") => format!("float({a})"),
        n if n.starts_with("trunc_sat_f") => format!("int({a})"),
        _ => return Err(format!("a model can't use `{}` yet", info.name)),
    })
}

/// One operation. Whole numbers are kept as `f64`, which is exact for all that `check` lets through.
fn apply(code: u16, x: f64, y: f64) -> f64 {
    match code {
        F64_ADD => x + y,
        F64_SUB => x - y,
        F64_MUL => x * y,
        F64_DIV => x / y,
        F64_MIN => x.min(y),
        F64_MAX => x.max(y),
        _ => action(code)(x, y),
    }
}

fn action(code: u16) -> fn(f64, f64) -> f64 {
    let small = op::info(code).result == ValTy::I32;
    macro_rules! wrapping {
        ($f:ident) => {
            if small { |x, y| (x as i64).$f(y as i64) as i32 as f64 } else { |x, y| (x as i64).$f(y as i64) as f64 }
        };
    }
    match op::info(code).name.split_once('.').unwrap().1 {
        "eqz" => |x, _| (x == 0.0) as i32 as f64,
        "eq" => |x, y| (x == y) as i32 as f64,
        "ne" => |x, y| (x != y) as i32 as f64,
        "lt" | "lt_s" => |x, y| (x < y) as i32 as f64,
        "gt" | "gt_s" => |x, y| (x > y) as i32 as f64,
        "le" | "le_s" => |x, y| (x <= y) as i32 as f64,
        "ge" | "ge_s" => |x, y| (x >= y) as i32 as f64,
        "add" if whole(code) => wrapping!(wrapping_add),
        "sub" if whole(code) => wrapping!(wrapping_sub),
        "mul" if whole(code) => wrapping!(wrapping_mul),
        "div_s" => |x, y| (x as i64).checked_div(y as i64).unwrap_or(0) as f64,
        "rem_s" => |x, y| (x as i64).checked_rem(y as i64).unwrap_or(0) as f64,
        "and" => |x, y| (x as i64 & y as i64) as f64,
        "or" => |x, y| (x as i64 | y as i64) as f64,
        "xor" => |x, y| (x as i64 ^ y as i64) as f64,
        "add" => |x, y| x + y,
        "sub" => |x, y| x - y,
        "mul" => |x, y| x * y,
        "div" => |x, y| x / y,
        "min" => f64::min,
        "max" => f64::max,
        "sqrt" => |x, _| x.sqrt(),
        "neg" => |x, _| -x,
        "abs" => |x, _| x.abs(),
        "copysign" => f64::copysign,
        "floor" => |x, _| x.floor(),
        "ceil" => |x, _| x.ceil(),
        "trunc" => |x, _| x.trunc(),
        "nearest" => |x, _| x.round_ties_even(),
        "wrap_i64" => |x, _| x as i64 as i32 as f64,
        n if n.starts_with("trunc_sat_f") && small => |x, _| x as i32 as f64,
        n if n.starts_with("trunc_sat_f") => |x, _| x as i64 as f64,
        _ => |x, _| x,
    }
}

fn whole(code: u16) -> bool {
    !is_float(op::info(code).operand)
}

const F64_ADD: u16 = 0xa0;
const F64_SUB: u16 = 0xa1;
const F64_MUL: u16 = 0xa2;
const F64_DIV: u16 = 0xa3;
const F64_MIN: u16 = 0xa4;
const F64_MAX: u16 = 0xa5;
const F64_ABS: u16 = 0x99;
const F64_NEG: u16 = 0x9a;
const F64_SQRT: u16 = 0x9f;
const F64_NEAREST: u16 = 0x9e;

fn lanes1(code: u16, a: &[f64; LANES], to: &mut [f64; LANES]) {
    let mut each = |f: fn(f64) -> f64| to.iter_mut().zip(a).for_each(|(t, a)| *t = f(*a));
    match code {
        F64_ABS => each(f64::abs),
        F64_NEG => each(|x| -x),
        F64_SQRT => each(f64::sqrt),
        _ => {
            let f = action(code);
            to.iter_mut().zip(a).for_each(|(t, a)| *t = f(*a, 0.0));
        }
    }
}

#[inline(always)]
fn zip(a: &[f64; LANES], b: &[f64; LANES], to: &mut [f64; LANES], f: impl Fn(f64, f64) -> f64) {
    for i in 0..LANES {
        to[i] = f(a[i], b[i]);
    }
}

fn lanes2(code: u16, a: &[f64; LANES], b: &[f64; LANES], to: &mut [f64; LANES]) {
    match code {
        F64_ADD => zip(a, b, to, |x, y| x + y),
        F64_SUB => zip(a, b, to, |x, y| x - y),
        F64_MUL => zip(a, b, to, |x, y| x * y),
        F64_DIV => zip(a, b, to, |x, y| x / y),
        F64_MIN => zip(a, b, to, f64::min),
        F64_MAX => zip(a, b, to, f64::max),
        _ => zip(a, b, to, action(code)),
    }
}

/// How fast an operation's result changes with each operand.
fn rates(code: u16, x: f64, y: f64) -> (f64, f64) {
    if whole(code) {
        return (0.0, 0.0);
    }
    match op::info(code).name.split_once('.').unwrap().1 {
        "add" => (1.0, 1.0),
        "sub" => (1.0, -1.0),
        "mul" => (y, x),
        "div" => (1.0 / y, -x / (y * y)),
        "min" => {
            if x <= y {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            }
        }
        "max" => {
            if x >= y {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            }
        }
        "sqrt" => (0.5 / x.sqrt(), 0.0),
        "neg" => (-1.0, 0.0),
        "abs" => (if x < 0.0 { -1.0 } else { 1.0 }, 0.0),
        "copysign" => (if (x < 0.0) == (y < 0.0) { 1.0 } else { -1.0 }, 0.0),
        "demote_f64" | "promote_f32" => (1.0, 0.0),
        _ => (0.0, 0.0),
    }
}

fn range1(code: u16, a: Range) -> Range {
    let (x, y) = (apply(code, a.low, 0.0), apply(code, a.high, 0.0));
    match op::info(code).name.split_once('.').unwrap().1 {
        "eqz" => test(a, Range::at(0.0), "eq"),
        "neg" => Range::new(y, x),
        "abs" if a.has(0.0) => Range::new(0.0, x.max(y)),
        "sqrt" => Range::new(a.low.max(0.0).sqrt(), y),
        // Conversions to a smaller type can wrap around.
        "wrap_i64" if x != a.low || y != a.high => Range::ANY,
        // The rest never go down as the operand goes up, apart from `abs` on one side of 0.
        _ => Range::of(&[x, y]),
    }
}

fn square(a: Range) -> Range {
    let (x, y) = (a.low * a.low, a.high * a.high);
    Range::new(if a.has(0.0) { 0.0 } else { x.min(y) }, x.max(y))
}

/// 1 when it is always true, 0 when it never is.
fn test(a: Range, b: Range, name: &str) -> Range {
    let (always, never) = match name {
        "eq" => (a.single() && b.single() && a.low == b.low, a.high < b.low || b.high < a.low),
        "ne" => (a.high < b.low || b.high < a.low, a.single() && b.single() && a.low == b.low),
        "lt" | "lt_s" => (a.high < b.low, a.low >= b.high),
        "gt" | "gt_s" => (a.low > b.high, a.high <= b.low),
        "le" | "le_s" => (a.high <= b.low, a.low > b.high),
        _ => (a.low >= b.high, a.high < b.low),
    };
    Range { low: always as i32 as f64, high: !never as i32 as f64 }
}

fn range2(code: u16, a: Range, b: Range) -> Range {
    let name = op::info(code).name.split_once('.').unwrap().1;
    if op::is_test(code) {
        return test(a, b, name);
    }
    if a.single() && b.single() {
        return Range::at(apply(code, a.low, b.low));
    }
    // Whole numbers here are small counters; a range that could wrap around isn't worth following.
    let safe = |r: Range| {
        if whole(code) && (r.low < -1e9 || r.high > 1e9) { Range::ANY } else { r }
    };
    let corners = || {
        Range::of(&[
            apply(code, a.low, b.low),
            apply(code, a.low, b.high),
            apply(code, a.high, b.low),
            apply(code, a.high, b.high),
        ])
    };
    match name {
        "add" => safe(Range::new(a.low + b.low, a.high + b.high)),
        "sub" => safe(Range::new(a.low - b.high, a.high - b.low)),
        "min" => Range::new(a.low.min(b.low), a.high.min(b.high)),
        "max" => Range::new(a.low.max(b.low), a.high.max(b.high)),
        "mul" => safe(corners()),
        "div" if !b.has(0.0) => corners(),
        "copysign" => {
            let size = range1(F64_ABS, a);
            if b.low > 0.0 {
                size
            } else if b.high < 0.0 {
                Range::new(-size.high, -size.low)
            } else {
                Range::new(-size.high, size.high)
            }
        }
        // Mostly tests, which are 0 or 1.
        "and" if a.low >= 0.0 && b.low >= 0.0 => {
            let both = a.low == 1.0 && b.low == 1.0 && a.single() && b.single();
            Range::new(both as i32 as f64, a.high.min(b.high))
        }
        "and" if b.low >= 0.0 => Range::new(0.0, b.high),
        "or" if a.low >= 0.0 && b.low >= 0.0 && a.high <= 1.0 && b.high <= 1.0 => {
            Range::new(a.low.max(b.low), a.high.max(b.high))
        }
        _ => Range::ANY,
    }
}
