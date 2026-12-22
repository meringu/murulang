//! Shapes for a 3D editor. A shape is an export `shape : (f64, f64, f64) -> f64` that gives the distance from a point to
//! a surface. Here every number written in its source becomes an input, so that an editor can ask how the surface
//! depends on each number, and change one without compiling again.

use crate::ast::{Expr, ExprKind, Number, Pattern, PatternKind, Program};
use crate::check::{self, Source, TCase, TExpr, TKind};
use crate::diag::{Diag, Span};
use crate::load::{Files, Loader};
use crate::tape::{CURVES, MARK, Outside, Tape};
use crate::types::Ty;
use crate::wasm::ValTy;
use crate::{lower, parser};
use std::collections::HashMap;
use std::rc::Rc;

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
}

pub struct Shape {
    pub knobs: Vec<Knob>,
    /// None if `shape` has several equations.
    pub ending: Option<Ending>,
    /// The files it imports, with the names it gives them.
    pub imports: Vec<(String, String)>,
    /// The inputs are x, y, z and then the knobs.
    pub tape: Tape,
}

/// `files` finds the other files, as it does for `murulang::compile`. A mesh is a module from `tape::outside_module`.
pub fn compile(source: &str, files: Files) -> Result<Shape, Vec<Diag>> {
    let program = parser::parse(source)?;
    let mut loader = Loader::new(files);
    let (imports, errors) = loader.imports(&program, "");
    if !errors.is_empty() {
        return Err(errors);
    }
    let labels = Labels::new(&program, &loader.sources).all();
    let math = loader.done.get("std/math").copied();
    let mut world = loader.world;
    let (root, _) = check::check(&program, "", &mut world, &imports, false).0?;
    let place = program.equations.iter().find(|e| e.name == "shape").map(|e| e.span).unwrap_or_default();
    let main = world.fns.iter_mut().filter(|f| f.module == root).find(|f| {
        let params: Vec<_> = f.ty.params.iter().flatten().flat_map(lower::flatten).collect();
        f.exported && f.name == "shape" && params == [ValTy::F64; 3] && f.ty.result == Ty::F64
    });
    if main.is_none() {
        return Err(vec![
            Diag::error(place, "a model needs the function `shape`")
                .help("add `export shape : (f64, f64, f64) -> f64`, the distance from a point to the surface"),
        ]);
    }
    // The tape does these in one step. A program can't write a name with a `!`, so its own `sin` is still its own.
    for f in world.fns.iter_mut().filter(|f| Some(f.module) == math && CURVES.iter().any(|c| c.0 == f.name)) {
        f.name.push('!');
    }
    let mut taker = Taker { knobs: vec![], labels };
    for f in world.fns.iter_mut().filter(|f| f.module == root) {
        if let Source::Cases(cases) = &mut f.source {
            cases.iter_mut().for_each(|c| taker.case(c, &f.name));
        }
    }
    let knobs = taker.knobs;
    let lowered = lower::lower(&world, root).map_err(|e| vec![e])?;
    let main = lowered.funcs.iter().position(|f| f.export.as_deref() == Some("shape")).expect("it is exported");
    let tape = Tape::new(&lowered, main, 3 + knobs.len()).and_then(|t| t.check().map(|()| t));
    let tape = tape.map_err(|message| vec![Diag::error(place, message)])?;
    let imports = program.imports.iter().map(|i| (i.file.clone(), i.name.clone())).collect();
    Ok(Shape { knobs, ending: ending(&program), imports, tape })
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
            if let (Some(n), ExprKind::Tuple(parts)) = (p.as_ref().and_then(name), &v.kind) {
                let same =
                    |(e, p): (&Expr, &String)| matches!(&e.kind, ExprKind::Name { module: None, name } if name == p);
                if parts.len() == params.len() && parts.iter().zip(&params).all(same) {
                    point = n;
                }
            }
        }
    }
    let brackets = matches!(last.kind, ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..));
    Some(Ending { span: last.span, brackets, point })
}

/// Names for the numbers in a program.
struct Labels<'a> {
    program: &'a Program,
    imports: HashMap<&'a str, Program>,
    found: HashMap<usize, String>,
}

impl<'a> Labels<'a> {
    fn new(program: &'a Program, sources: &HashMap<String, String>) -> Self {
        let read = |file: &str| parser::parse(sources.get(file)?).ok();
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
            ExprKind::Bool(_) | ExprKind::Text(_) | ExprKind::Name { .. } => {}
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
            ExprKind::Tuple(items) | ExprKind::List(items) | ExprKind::Case { args: items, .. } => {
                items.iter().for_each(|e| self.name(e, label));
            }
            ExprKind::Record { fields, base, .. } => {
                fields.iter().for_each(|(name, _, e)| self.name(e, name));
                base.iter().for_each(|e| self.name(e, label));
            }
            ExprKind::Field(a, ..) => self.name(a, label),
            ExprKind::Index(a, b) => [a, b].into_iter().for_each(|e| self.name(e, label)),
            ExprKind::Lambda(_, body) => self.name(body, label),
            ExprKind::Match(value, cases) => {
                self.name(value, label);
                for c in cases {
                    c.guard.iter().chain([&c.body]).for_each(|e| self.name(e, label));
                }
            }
            ExprKind::Block(bindings, end) => {
                for (p, v) in bindings {
                    match p {
                        Some(p) => self.matched(v, p, label),
                        None => self.name(v, label),
                    }
                }
                self.name(end, label);
            }
        }
    }
}

/// Replaces each `f64` literal by a mark, and collects them as knobs.
struct Taker {
    knobs: Vec<Knob>,
    labels: HashMap<usize, String>,
}

impl Taker {
    fn case(&mut self, c: &mut TCase, function: &str) {
        c.guard.iter_mut().chain([&mut c.body]).for_each(|e| self.expr(e, function));
    }

    fn expr(&mut self, e: &mut TExpr, function: &str) {
        // A minus sign belongs to its number.
        if let TKind::Negate(a) = &e.kind
            && let (TKind::Number(n), Ty::F64) = (&a.kind, &a.ty)
        {
            e.kind = self.knob(*n, -1.0, a.span.start, e.span, function);
            return;
        }
        match &mut e.kind {
            TKind::Number(n) if e.ty == Ty::F64 => {
                e.kind = self.knob(*n, 1.0, e.span.start, e.span, function);
                return;
            }
            TKind::Match(_, cases) => cases.iter_mut().for_each(|c| self.case(c, function)),
            TKind::Lambda(l) => self.case(&mut Rc::make_mut(l).case, function),
            _ => {}
        }
        e.each_child(&mut |child| self.expr(child, function));
    }

    fn knob(&mut self, n: Number, sign: f64, digits: usize, span: Span, function: &str) -> TKind {
        let value = sign
            * match n {
                Number::Int { value, .. } => value as f64,
                Number::Float(v) => v,
            };
        let place = self.knobs.iter().position(|k| k.span == span).unwrap_or_else(|| {
            let label = self.labels.get(&digits).cloned().unwrap_or_default();
            self.knobs.push(Knob { span, value, function: function.to_string(), label });
            self.knobs.len() - 1
        });
        TKind::Number(Number::Float(f64::from_bits(MARK | (3 + place as u64))))
    }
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
