//! Shapes for a 3D editor. A shape is an export `shape : (f64, f64, f64) -> f64` that gives the distance from a point to
//! a surface. Here every number written in its source becomes an input, so that an editor can ask how the surface
//! depends on each number, and change one without compiling again.

use crate::ast::{Expr, ExprKind, Number, Program};
use crate::check::{Checked, TExpr, TKind};
use crate::diag::{Diag, Span};
use crate::ir::{self, Body, Const, E, Func};
use crate::types::Ty;
use crate::wasm::{ValTy, op};
use crate::{check, load_imports, opt, parser};
use std::fmt::Write;

/// A number in the source.
#[derive(Debug, Clone, PartialEq)]
pub struct Knob {
    /// Includes the minus sign, if there is one.
    pub span: Span,
    pub value: f64,
    /// The function it is in.
    pub function: String,
}

pub struct Shape {
    pub knobs: Vec<Knob>,
    /// `float shape(vec3 p)` in GLSL ES 3.0, with the knobs in `float knob[]`.
    pub glsl: String,
    funcs: Vec<Func>,
    main: usize,
}

pub fn compile(source: &str, files: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Shape, Vec<Diag>> {
    let program = parser::parse(source)?;
    let (modules, types, errors) = load_imports(&program, files);
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut checked = check::check(&program, &types)?;
    let place = program.equations.iter().find(|e| e.name == "shape").map(|e| e.span).unwrap_or_default();
    let fail = |message: String| vec![Diag::error(place, message)];
    let main = checked.fns.iter().position(|f| {
        let params: Vec<_> = f.ty.params.iter().flatten().flat_map(ir::flatten).collect();
        f.exported && f.name == "shape" && params == [ValTy::F64; 3] && f.ty.result == Ty::F64
    });
    let Some(main) = main else {
        return Err(vec![
            Diag::error(place, "a model needs the function `shape`")
                .help("add `export shape : (f64, f64, f64) -> f64`, the distance from a point to the surface"),
        ]);
    };
    let knobs = take_knobs(&program, &mut checked).ok_or_else(|| fail("can't find this file's numbers".into()))?;
    let own = checked.fns.len();
    let mut funcs = crate::lower(&checked, &modules, &types);
    funcs[..own].iter_mut().for_each(|f| add_params(f, knobs.len(), own));
    opt::optimise(&mut funcs);
    let mut glsl = Glsl { funcs: &funcs, out: String::new(), names: 0, stack: vec![] };
    let args = ["p.x", "p.y", "p.z"].map(String::from).into_iter();
    let args = args.chain((0..knobs.len()).map(|i| format!("knob[{i}]"))).collect();
    let result = glsl.call(main, args).map_err(fail)?;
    let glsl = format!("float shape(vec3 p) {{\n{}return {};\n}}\n", glsl.out, result[0]);
    Ok(Shape { knobs, glsl, funcs, main })
}

/// Marks a constant that stands for a knob: a NaN that no program can write.
const MARK: u64 = 0x7ff8_6b6e_0000_0000;

/// Replaces each `f64` literal by a mark. The checker keeps the order of literals but not their places, so the two
/// trees are read side by side. None if they don't match.
fn take_knobs(program: &Program, checked: &mut Checked) -> Option<Vec<Knob>> {
    let mut knobs = Vec::new();
    for f in &mut checked.fns {
        let mut written = Vec::new();
        for e in program.equations.iter().filter(|e| e.name == f.name) {
            e.guard.iter().chain([&e.body]).for_each(|e| literals(e, &mut written));
        }
        let mut written = written.into_iter();
        for case in &mut f.cases {
            for e in case.guard.iter_mut().chain([&mut case.body]) {
                mark(e, &mut written, &f.name, &mut knobs)?;
            }
        }
        if written.next().is_some() {
            return None;
        }
    }
    Some(knobs)
}

/// The numbers in an expression, with their places. A minus sign belongs to its number.
fn literals(e: &Expr, out: &mut Vec<(Number, Span)>) {
    match &e.kind {
        ExprKind::Number(n) => out.push((*n, e.span)),
        ExprKind::Negate(a) => {
            literals(a, out);
            if let (ExprKind::Number(_), Some(last)) = (&a.kind, out.last_mut()) {
                last.1 = e.span;
            }
        }
        ExprKind::Bool(_) | ExprKind::Name { .. } => {}
        ExprKind::Call { args, .. } | ExprKind::Tuple(args) => args.iter().for_each(|a| literals(a, out)),
        ExprKind::Not(a) => literals(a, out),
        ExprKind::Binary { left, right, .. } => {
            literals(left, out);
            literals(right, out);
        }
        ExprKind::If(a, b, c) => [a, b, c].into_iter().for_each(|e| literals(e, out)),
        ExprKind::Match(value, cases) => {
            literals(value, out);
            for c in cases {
                c.guard.iter().chain([&c.body]).for_each(|e| literals(e, out));
            }
        }
        ExprKind::Block(bindings, result) => {
            bindings.iter().for_each(|(_, v)| literals(v, out));
            literals(result, out);
        }
    }
}

fn mark(
    e: &mut TExpr,
    written: &mut dyn Iterator<Item = (Number, Span)>,
    function: &str,
    knobs: &mut Vec<Knob>,
) -> Option<()> {
    let negative = matches!(&e.kind, TKind::Negate(a) if matches!(a.kind, TKind::Number(_)));
    if let (true, TKind::Negate(a)) = (negative, &mut e.kind) {
        e.kind = std::mem::replace(&mut a.kind, TKind::Bool(false));
        let (kind, ty) = (e.kind.clone(), e.ty.clone());
        if ty != Ty::F64 {
            written.next()?;
            e.kind = TKind::Negate(Box::new(TExpr { kind, ty }));
            return Some(());
        }
    }
    match &mut e.kind {
        TKind::Number(n) => {
            let (same, span) = written.next()?;
            if same != *n {
                return None;
            }
            if e.ty == Ty::F64 {
                let value = match n {
                    Number::Int { value, .. } => *value as f64,
                    Number::Float(v) => *v,
                };
                *n = Number::Float(f64::from_bits(MARK | knobs.len() as u64));
                let value = if negative { -value } else { value };
                knobs.push(Knob { span, value, function: function.to_string() });
            }
        }
        TKind::Bool(_) | TKind::Local(_) => {}
        TKind::Call(_, args) | TKind::Builtin(_, args) | TKind::Tuple(args) => {
            for a in args {
                mark(a, written, function, knobs)?;
            }
        }
        TKind::Negate(a) | TKind::Not(a) => mark(a, written, function, knobs)?,
        TKind::Binary(_, a, b) => {
            mark(a, written, function, knobs)?;
            mark(b, written, function, knobs)?;
        }
        TKind::If(a, b, c) => {
            for e in [a, b, c] {
                mark(e, written, function, knobs)?;
            }
        }
        TKind::Match(values, cases) => {
            for v in values {
                mark(v, written, function, knobs)?;
            }
            for c in cases {
                for e in c.guard.iter_mut().chain([&mut c.body]) {
                    mark(e, written, function, knobs)?;
                }
            }
        }
        TKind::Block(bindings, result) => {
            for (_, v) in bindings {
                mark(v, written, function, knobs)?;
            }
            mark(result, written, function, knobs)?;
        }
    }
    Some(())
}

/// Gives a function every knob as an extra parameter, and passes them on to this file's other functions.
fn add_params(f: &mut Func, knobs: usize, own: usize) {
    let first = f.params;
    f.locals.splice(first..first, vec![ValTy::F64; knobs]);
    f.params += knobs;
    let Body::Ir(e) = &mut f.body else { return };
    fn walk(e: &mut E, first: usize, knobs: usize, own: usize) {
        e.children_mut().into_iter().for_each(|c| walk(c, first, knobs, own));
        match e {
            E::Local(l) if *l >= first => *l += knobs,
            E::Let(names, ..) => names.iter_mut().filter(|l| **l >= first).for_each(|l| *l += knobs),
            E::Call(f, args) if *f < own => args.extend((0..knobs).map(|k| E::Local(first + k))),
            E::Const(Const::F64(bits)) if *bits & !0xffff_ffff == MARK => {
                *e = E::Local(first + (*bits & 0xffff_ffff) as usize);
            }
            _ => {}
        }
    }
    walk(e, first, knobs, own);
}

/// Writes one GLSL function, with every call replaced by the callee's body.
struct Glsl<'a> {
    funcs: &'a [Func],
    out: String,
    names: usize,
    stack: Vec<usize>,
}

impl Glsl<'_> {
    fn call(&mut self, id: usize, args: Vec<String>) -> Result<Vec<String>, String> {
        let f = &self.funcs[id];
        if self.stack.contains(&id) {
            return Err(format!("a model can't use recursion yet, and `{}` does", f.name));
        }
        let Body::Ir(e) = &f.body else {
            return Err(format!("a model can't use `{}` yet, because it has a loop", f.name));
        };
        let mut locals = args;
        locals.resize(f.locals.len(), String::new());
        self.stack.push(id);
        let out = self.expr(e, f, &mut locals);
        self.stack.pop();
        out
    }

    fn fresh(&mut self) -> String {
        self.names += 1;
        format!("t{}", self.names)
    }

    fn one(&mut self, e: &E, f: &Func, locals: &mut Vec<String>) -> Result<String, String> {
        Ok(self.expr(e, f, locals)?.remove(0))
    }

    /// Writes what the expression needs, and returns a name or constant for each result.
    fn expr(&mut self, e: &E, f: &Func, locals: &mut Vec<String>) -> Result<Vec<String>, String> {
        Ok(vec![match e {
            E::Const(Const::I32(n)) => format!("({n})"),
            E::Const(Const::I64(n)) => match i32::try_from(*n) {
                Ok(n) => format!("({n})"),
                Err(_) => return Err("a model can't use whole numbers this large yet".into()),
            },
            E::Const(Const::F32(b)) => float(f32::from_bits(*b) as f64)?,
            E::Const(Const::F64(b)) => float(f64::from_bits(*b))?,
            E::Local(l) => locals[*l].clone(),
            E::Op1(o, a) => {
                let a = self.one(a, f, locals)?;
                self.op(*o, &a, "")?
            }
            E::Op2(o, a, b) => {
                let a = self.one(a, f, locals)?;
                let b = self.one(b, f, locals)?;
                self.op(*o, &a, &b)?
            }
            E::Let(names, value, body) => {
                let value = self.expr(value, f, locals)?;
                names.iter().zip(value).for_each(|(l, v)| locals[*l] = v);
                return self.expr(body, f, locals);
            }
            E::Multi(items) => {
                let mut out = Vec::new();
                for i in items {
                    out.extend(self.expr(i, f, locals)?);
                }
                return Ok(out);
            }
            E::Call(id, args) => {
                let mut values = Vec::new();
                for a in args {
                    values.extend(self.expr(a, f, locals)?);
                }
                return self.call(*id, values);
            }
            E::If(c, a, b) => {
                let c = self.one(c, f, locals)?;
                let results: Vec<_> = self.funcs.iter().map(|f| f.results.clone()).collect();
                let mut names = Vec::new();
                for ty in e.types(&f.locals, &results) {
                    let name = self.fresh();
                    writeln!(self.out, "{} {name};", glsl_type(ty)).unwrap();
                    names.push(name);
                }
                for (start, branch) in [(format!("if ({c} != 0) {{"), a), ("} else {".into(), b)] {
                    writeln!(self.out, "{start}").unwrap();
                    let values = self.expr(branch, f, locals)?;
                    names.iter().zip(values).for_each(|(n, v)| writeln!(self.out, "{n} = {v};").unwrap());
                }
                self.out.push_str("}\n");
                return Ok(names);
            }
        }])
    }

    fn op(&mut self, code: u16, a: &str, b: &str) -> Result<String, String> {
        let info = op::info(code);
        let (_, name) = info.name.split_once('.').unwrap();
        let float = matches!(info.operand, ValTy::F32 | ValTy::F64);
        let text = match name {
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
            "shl" => format!("{a} << {b}"),
            "shr_s" => format!("{a} >> {b}"),
            "neg" => format!("-{a}"),
            "nearest" => format!("roundEven({a})"),
            "abs" | "ceil" | "floor" | "trunc" | "sqrt" if float => format!("{name}({a})"),
            "min" | "max" if float => format!("{name}({a}, {b})"),
            "copysign" => format!("({b} < 0.0 ? -abs({a}) : abs({a}))"),
            "wrap_i64" | "extend_i32_s" | "demote_f64" | "promote_f32" => return Ok(a.to_string()),
            n if n.starts_with("convert_i") => format!("float({a})"),
            n if n.starts_with("trunc_sat_f") => format!("int({a})"),
            _ => return Err(format!("a model can't use `{}` yet", info.name)),
        };
        let out = self.fresh();
        writeln!(self.out, "{} {out} = {text};", glsl_type(info.result)).unwrap();
        Ok(out)
    }
}

fn glsl_type(ty: ValTy) -> &'static str {
    if matches!(ty, ValTy::F32 | ValTy::F64) { "float" } else { "int" }
}

fn float(v: f64) -> Result<String, String> {
    if (v as f32).is_finite() { Ok(format!("({v:e})")) } else { Err("a model can't use infinity".into()) }
}

/// A number and how fast it changes with each input. No rates means it is constant.
#[derive(Debug, Clone)]
struct Dual {
    v: f64,
    d: Vec<f64>,
}

impl Dual {
    fn constant(v: f64) -> Self {
        Dual { v, d: vec![] }
    }

    /// The result `v` of a function whose rate of change here is `rate`.
    fn chain(&self, v: f64, rate: f64) -> Self {
        // The rate is infinite at the root of 0. Any finite answer is as good there.
        let rate = if rate.is_finite() { rate } else { 0.0 };
        Dual { v, d: self.d.iter().map(|d| d * rate).collect() }
    }

    fn chain2(&self, other: &Dual, v: f64, a: f64, b: f64) -> Self {
        let (x, y) = (self.chain(v, a), other.chain(v, b));
        let (mut long, short) = if x.d.len() >= y.d.len() { (x, y) } else { (y, x) };
        long.d.iter_mut().zip(short.d).for_each(|(l, s)| *l += s);
        long
    }
}

#[derive(Debug, Clone)]
enum Value {
    Int(i64),
    Real(Dual),
}

impl Value {
    fn int(&self) -> i64 {
        if let Value::Int(n) = self { *n } else { unreachable!("checked types") }
    }
    fn real(&self) -> &Dual {
        if let Value::Real(d) = self { d } else { unreachable!("checked types") }
    }
}

impl Shape {
    /// The distance from a point to the surface.
    pub fn distance(&self, p: [f64; 3], knobs: &[f64]) -> f64 {
        let args = p.iter().chain(knobs).map(|v| Value::Real(Dual::constant(*v))).collect();
        self.run(self.main, args)[0].real().v
    }

    /// The distance, and how fast it changes with x, y, z and each knob.
    pub fn slopes(&self, p: [f64; 3], knobs: &[f64]) -> (f64, Vec<f64>) {
        let n = 3 + knobs.len();
        let input = |(i, v): (usize, &f64)| {
            let mut d = vec![0.0; n];
            d[i] = 1.0;
            Value::Real(Dual { v: *v, d })
        };
        let args = p.iter().chain(knobs).enumerate().map(input).collect();
        let mut out = self.run(self.main, args)[0].real().clone();
        out.d.resize(n, 0.0);
        (out.v, out.d)
    }

    fn run(&self, id: usize, args: Vec<Value>) -> Vec<Value> {
        let f = &self.funcs[id];
        let Body::Ir(e) = &f.body else { unreachable!("`compile` refuses loops") };
        let mut locals = args;
        locals.resize(f.locals.len(), Value::Int(0));
        let mut out = Vec::new();
        self.eval(e, &mut locals, &mut out);
        out
    }

    fn eval(&self, e: &E, locals: &mut Vec<Value>, out: &mut Vec<Value>) {
        let one = |e: &E, locals: &mut Vec<Value>| {
            let mut v = Vec::with_capacity(1);
            self.eval(e, locals, &mut v);
            v.remove(0)
        };
        match e {
            E::Const(c) => out.push(match c {
                Const::I32(n) => Value::Int(*n as i64),
                Const::I64(n) => Value::Int(*n),
                Const::F32(b) => Value::Real(Dual::constant(f32::from_bits(*b) as f64)),
                Const::F64(b) => Value::Real(Dual::constant(f64::from_bits(*b))),
            }),
            E::Local(l) => out.push(locals[*l].clone()),
            E::Op1(o, a) => {
                let a = one(a, locals);
                out.push(apply(*o, &a, &a));
            }
            E::Op2(o, a, b) => {
                let a = one(a, locals);
                let b = one(b, locals);
                out.push(apply(*o, &a, &b));
            }
            E::If(c, a, b) => {
                let c = one(c, locals).int() != 0;
                self.eval(if c { a } else { b }, locals, out);
            }
            E::Let(names, value, body) => {
                let mut values = Vec::with_capacity(names.len());
                self.eval(value, locals, &mut values);
                names.iter().zip(values).for_each(|(l, v)| locals[*l] = v);
                self.eval(body, locals, out);
            }
            E::Call(id, args) => {
                let mut values = Vec::with_capacity(args.len());
                args.iter().for_each(|a| self.eval(a, locals, &mut values));
                out.extend(self.run(*id, values));
            }
            E::Multi(items) => items.iter().for_each(|i| self.eval(i, locals, out)),
        }
    }
}

/// One instruction. `compile` has already refused those that aren't here.
fn apply(code: u16, a: &Value, b: &Value) -> Value {
    let info = op::info(code);
    let (_, name) = info.name.split_once('.').unwrap();
    if matches!(info.operand, ValTy::I32 | ValTy::I64) {
        let (x, y) = (a.int(), b.int());
        let small = info.operand == ValTy::I32;
        let shift = (y & if small { 31 } else { 63 }) as u32;
        let n = match name {
            "eqz" => (x == 0) as i64,
            "eq" => (x == y) as i64,
            "ne" => (x != y) as i64,
            "lt_s" => (x < y) as i64,
            "gt_s" => (x > y) as i64,
            "le_s" => (x <= y) as i64,
            "ge_s" => (x >= y) as i64,
            "add" => x.wrapping_add(y),
            "sub" => x.wrapping_sub(y),
            "mul" => x.wrapping_mul(y),
            "div_s" => x.checked_div(y).unwrap_or(0),
            "rem_s" => x.checked_rem(y).unwrap_or(0),
            "and" => x & y,
            "or" => x | y,
            "xor" => x ^ y,
            "shl" => x << shift,
            "shr_s" => x >> shift,
            "wrap_i64" => return Value::Int(x as i32 as i64),
            "extend_i32_s" => x,
            _ => return Value::Real(Dual::constant(x as f64)),
        };
        return Value::Int(if small { n as i32 as i64 } else { n });
    }
    let (p, q) = (a.real(), b.real());
    let (x, y) = (p.v, q.v);
    let first = |yes: bool| Value::Real(if yes { p.clone() } else { q.clone() });
    Value::Real(match name {
        "eq" => return Value::Int((x == y) as i64),
        "ne" => return Value::Int((x != y) as i64),
        "lt" => return Value::Int((x < y) as i64),
        "gt" => return Value::Int((x > y) as i64),
        "le" => return Value::Int((x <= y) as i64),
        "ge" => return Value::Int((x >= y) as i64),
        "min" => return first(x <= y),
        "max" => return first(x >= y),
        "add" => p.chain2(q, x + y, 1.0, 1.0),
        "sub" => p.chain2(q, x - y, 1.0, -1.0),
        "mul" => p.chain2(q, x * y, y, x),
        "div" => p.chain2(q, x / y, 1.0 / y, -x / (y * y)),
        "sqrt" => p.chain(x.sqrt(), 0.5 / x.sqrt()),
        "neg" => p.chain(-x, -1.0),
        "abs" => p.chain(x.abs(), if x < 0.0 { -1.0 } else { 1.0 }),
        "copysign" => p.chain(x.copysign(y), if (x < 0.0) == (y < 0.0) { 1.0 } else { -1.0 }),
        "floor" => Dual::constant(x.floor()),
        "ceil" => Dual::constant(x.ceil()),
        "trunc" => Dual::constant(x.trunc()),
        "nearest" => Dual::constant(x.round_ties_even()),
        "demote_f64" | "promote_f32" => p.clone(),
        _ => return Value::Int(if info.result == ValTy::I32 { x as i32 as i64 } else { x as i64 }),
    })
}
