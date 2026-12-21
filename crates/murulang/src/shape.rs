//! Shapes for a 3D editor. A shape is an export `shape : (f64, f64, f64) -> f64` that gives the distance from a point to
//! a surface. Here every number written in its source becomes an input, so that an editor can ask how the surface
//! depends on each number, and change one without compiling again.

use crate::ast::{Expr, ExprKind, Number, Pattern, PatternKind, Program};
use crate::check::{Checked, TExpr, TKind};
use crate::diag::{Diag, Span};
use crate::ir::{self, Body, Const, E, Func};
use crate::tape::{Outside, Tape};
use crate::types::Ty;
use crate::wasm::ValTy;
use crate::{check, load_imports, opt, parser, std_modules};
use std::collections::HashMap;

/// A number in the source.
#[derive(Debug, Clone, PartialEq)]
pub struct Knob {
    /// Includes the minus sign, if there is one.
    pub span: Span,
    pub value: f64,
    /// The function it is in.
    pub function: String,
    /// What it is called: the parameter it is passed for, or the name it is given.
    pub label: String,
}

/// Where an editor can add to the shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Ending {
    /// The expression that `shape` gives.
    pub span: Span,
    /// It needs brackets before anything can follow it.
    pub brackets: bool,
    /// How that expression writes the point.
    pub point: String,
    /// What this file calls the library `solid`, if it imports it.
    pub solid: Option<String>,
}

pub struct Shape {
    pub knobs: Vec<Knob>,
    /// None if `shape` has several equations.
    pub ending: Option<Ending>,
    /// The inputs are x, y, z and then the knobs.
    pub tape: Tape,
}

/// Finds what a model imports. The libraries that come with Murulang are found without it.
pub trait Files {
    fn module(&self, file: &str) -> Option<Vec<u8>>;
    /// The program that the module is made from, for the names of its parameters.
    fn source(&self, file: &str) -> Option<String>;
}

pub fn compile(source: &str, files: &dyn Files) -> Result<Shape, Vec<Diag>> {
    let program = parser::parse(source)?;
    let (modules, types, errors) = load_imports(&program, &|f| files.module(f));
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
    let labels = Labels::new(&program, files).all();
    let knobs =
        take_knobs(&program, &mut checked, &labels).ok_or_else(|| fail("can't find this file's numbers".into()))?;
    let own = checked.fns.len();
    let mut funcs = crate::lower(&checked, &modules, &types);
    funcs[..own].iter_mut().for_each(|f| add_params(f, knobs.len(), own));
    opt::optimise(&mut funcs);
    let tape = Tape::new(&funcs, main).and_then(|t| t.check().map(|()| t)).map_err(fail)?;
    Ok(Shape { knobs, ending: ending(&program), tape })
}

fn ending(program: &Program) -> Option<Ending> {
    let mut all = program.equations.iter().filter(|e| e.name == "shape");
    let (Some(f), None) = (all.next(), all.next()) else { return None };
    if f.guard.is_some() {
        return None;
    }
    let name = |p: &Pattern| if let PatternKind::Name(n) = &p.kind { Some(n.clone()) } else { None };
    let params: Vec<String> = match f.params.as_deref()? {
        [Pattern { kind: PatternKind::Tuple(parts), .. }] => parts.iter().map(name).collect::<Option<_>>()?,
        parts => parts.iter().map(name).collect::<Option<_>>()?,
    };
    let mut point = match &params[..] {
        [p] => p.clone(),
        parts => format!("({})", parts.join(", ")),
    };
    let mut last = &f.body;
    if let ExprKind::Block(bindings, end) = &f.body.kind {
        last = end;
        for (p, v) in bindings {
            if let (Some(n), ExprKind::Tuple(parts)) = (name(p), &v.kind) {
                let same =
                    |(e, p): (&Expr, &String)| matches!(&e.kind, ExprKind::Name { module: None, name } if name == p);
                if parts.len() == params.len() && parts.iter().zip(&params).all(same) {
                    point = n;
                }
            }
        }
    }
    let solid = program.imports.iter().find(|i| i.file == "solid.wasm").map(|i| i.name.clone());
    let brackets = matches!(last.kind, ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..));
    Some(Ending { span: last.span, brackets, point, solid })
}

/// Names for the numbers in a program.
struct Labels<'a> {
    program: &'a Program,
    imports: HashMap<&'a str, Program>,
    found: HashMap<usize, String>,
}

impl<'a> Labels<'a> {
    fn new(program: &'a Program, files: &dyn Files) -> Self {
        let read = |file: &str| {
            let source = files.source(file).or_else(|| std_modules::source(file).map(String::from))?;
            parser::parse(&source).ok()
        };
        let imports = program.imports.iter().filter_map(|i| Some((i.name.as_str(), read(&i.file)?))).collect();
        Labels { program, imports, found: HashMap::new() }
    }

    /// The label of each number, by where it starts.
    fn all(mut self) -> HashMap<usize, String> {
        for e in &self.program.equations {
            let name = if e.params.is_none() { &e.name } else { "" };
            e.guard.iter().chain([&e.body]).for_each(|b| self.name(b, name));
        }
        self.found
    }

    fn matched(&mut self, e: &Expr, p: &Pattern, otherwise: &str) {
        match (&e.kind, &p.kind) {
            (ExprKind::Tuple(items), PatternKind::Tuple(parts)) if items.len() == parts.len() => {
                items.iter().zip(parts).for_each(|(e, p)| self.matched(e, p, otherwise));
            }
            (_, PatternKind::Name(n)) => self.name(e, n),
            _ => self.name(e, otherwise),
        }
    }

    fn name(&mut self, e: &Expr, label: &str) {
        match &e.kind {
            ExprKind::Number(_) => {
                self.found.insert(e.span.start, label.replace('_', " "));
            }
            ExprKind::Bool(_) | ExprKind::Name { .. } => {}
            ExprKind::Call { module, name, args, .. } => {
                let program = match module {
                    Some(m) => self.imports.get(m.as_str()),
                    None => Some(self.program),
                };
                let equation = program.and_then(|p| p.equations.iter().find(|q| q.name == *name));
                let params = equation.and_then(|q| q.params.clone()).unwrap_or_default();
                for (i, a) in args.iter().enumerate() {
                    match params.get(i) {
                        Some(p) => self.matched(a, p, label),
                        None => self.name(a, label),
                    }
                }
            }
            ExprKind::Negate(a) | ExprKind::Not(a) => self.name(a, label),
            ExprKind::Binary { left, right, .. } => [left, right].into_iter().for_each(|e| self.name(e, label)),
            ExprKind::If(a, b, c) => [a, b, c].into_iter().for_each(|e| self.name(e, label)),
            ExprKind::Tuple(items) => items.iter().for_each(|e| self.name(e, label)),
            ExprKind::Match(value, cases) => {
                self.name(value, label);
                for c in cases {
                    c.guard.iter().chain([&c.body]).for_each(|e| self.name(e, label));
                }
            }
            ExprKind::Block(bindings, end) => {
                bindings.iter().for_each(|(p, v)| self.matched(v, p, label));
                self.name(end, label);
            }
        }
    }
}

/// Marks a constant that stands for a knob: a NaN that no program can write.
const MARK: u64 = 0x7ff8_6b6e_0000_0000;

/// Replaces each `f64` literal by a mark. The checker keeps the order of literals but not their places, so the two
/// trees are read side by side. None if they don't match.
fn take_knobs(program: &Program, checked: &mut Checked, labels: &HashMap<usize, String>) -> Option<Vec<Knob>> {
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
    for k in &mut knobs {
        // A label belongs to the digits, and the span may start at a minus sign.
        let place = (k.span.start..k.span.end).find(|i| labels.contains_key(i));
        k.label = place.map(|i| labels[&i].clone()).unwrap_or_default();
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
                knobs.push(Knob { span, value, function: function.to_string(), label: String::new() });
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

impl Shape {
    fn inputs(p: [f64; 3], knobs: &[f64]) -> Vec<f64> {
        p.iter().chain(knobs).copied().collect()
    }

    /// The distance from a point to the surface.
    pub fn distance(&self, p: [f64; 3], knobs: &[f64], outside: &dyn Outside) -> f64 {
        self.tape.value(&Self::inputs(p, knobs), outside)
    }

    /// The distance, and how fast it changes with x, y, z and each knob.
    pub fn slopes(&self, p: [f64; 3], knobs: &[f64], outside: &dyn Outside) -> (f64, Vec<f64>) {
        self.tape.slopes(&Self::inputs(p, knobs), outside)
    }
}
