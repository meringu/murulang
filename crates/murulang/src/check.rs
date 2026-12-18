//! Names, types and missing cases. Turns the syntax tree into a typed one.

use crate::ast::*;
use crate::cases;
use crate::diag::{Diag, Span};
use crate::types::{FnTy, Kind, Solver, Ty};
use std::collections::{HashMap, HashSet};

type Res<T> = Result<T, Diag>;

pub type LocalId = usize;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FnRef {
    Own(usize),
    /// Module index and export name.
    Import(usize, String),
}

#[derive(Debug, Clone)]
pub struct TExpr {
    pub kind: TKind,
    pub ty: Ty,
}

#[derive(Debug, Clone)]
pub enum TKind {
    Number(Number),
    Bool(bool),
    Local(LocalId),
    Call(FnRef, Vec<TExpr>),
    Builtin(&'static str, Vec<TExpr>),
    Negate(Box<TExpr>),
    Not(Box<TExpr>),
    Binary(&'static str, Box<TExpr>, Box<TExpr>),
    If(Box<TExpr>, Box<TExpr>, Box<TExpr>),
    Match(Vec<TExpr>, Vec<TCase>),
    Block(Vec<(TPat, TExpr)>, Box<TExpr>),
    Tuple(Vec<TExpr>),
}

#[derive(Debug, Clone)]
pub struct TCase {
    pub patterns: Vec<TPat>,
    pub guard: Option<TExpr>,
    pub body: TExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TPat {
    Any,
    Bind(LocalId),
    Number(Number, Ty),
    Bool(bool),
    Tuple(Vec<TPat>),
    Or(Vec<TPat>),
}

pub struct TFn {
    pub name: String,
    pub ty: FnTy,
    pub exported: bool,
    /// The parameters are the matched values: `Local(0)`, `Local(1)`, ...
    pub cases: Vec<TCase>,
}

pub struct ModuleTypes {
    pub name: String,
    pub exports: HashMap<String, FnTy>,
}

pub struct Checked {
    pub fns: Vec<TFn>,
    pub warnings: Vec<Diag>,
}

/// A function's equations, gathered.
struct Group<'a> {
    name: &'a str,
    equations: Vec<&'a Equation>,
}

#[derive(Default)]
struct Scope {
    names: Vec<(String, LocalId, Ty, Span)>,
}

/// One place where a name is written, for editors.
#[derive(Debug, Clone)]
pub struct Name {
    pub span: Span,
    pub name: String,
    pub ty: FnTy,
    pub of: Origin,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    /// Where the local name got its value.
    Local(Span),
    /// The first place that mentions the function: its signature or its first equation.
    Function(Span),
    /// The module's name in this file.
    Module(String),
    Builtin,
}

struct Checker<'a> {
    solver: Solver,
    aliases: HashMap<String, Ty>,
    fns: Vec<FnTy>,
    by_name: HashMap<&'a str, usize>,
    modules: &'a [ModuleTypes],
    next_local: LocalId,
    used: HashSet<LocalId>,
    /// Bindings to warn about if nothing uses them.
    bindings: Vec<(LocalId, String, Span)>,
    literals: Vec<(Number, Ty, Span)>,
    calls: HashSet<usize>,
    /// Where each function starts.
    starts: Vec<Span>,
    facts: Vec<Name>,
}

const CONVERSIONS: &[&str] = &["i32", "i64", "f32", "f64"];

/// Built-in functions: name, number of arguments, what they work on.
pub const BUILTINS: &[(&str, usize, Kind)] = &[
    ("i32", 1, Kind::Scalar),
    ("i64", 1, Kind::Scalar),
    ("f32", 1, Kind::Scalar),
    ("f64", 1, Kind::Scalar),
    ("abs", 1, Kind::Number),
    ("min", 2, Kind::Number),
    ("max", 2, Kind::Number),
    ("sqrt", 1, Kind::Float),
    ("floor", 1, Kind::Float),
    ("ceil", 1, Kind::Float),
    ("trunc", 1, Kind::Float),
    ("round", 1, Kind::Float),
    ("copysign", 2, Kind::Float),
    ("popcount", 1, Kind::Whole),
    ("leading_zeros", 1, Kind::Whole),
    ("trailing_zeros", 1, Kind::Whole),
    ("rotate_left", 2, Kind::Whole),
    ("rotate_right", 2, Kind::Whole),
    ("to_bits", 1, Kind::Float),
    ("from_bits", 1, Kind::Whole),
];

pub fn check(program: &Program, modules: &[ModuleTypes]) -> Result<Checked, Vec<Diag>> {
    check_with_names(program, modules).0
}

/// Also reports what each name in the program means, as far as that is known.
pub fn check_with_names(program: &Program, modules: &[ModuleTypes]) -> (Result<Checked, Vec<Diag>>, Vec<Name>) {
    let mut c = Checker {
        solver: Solver::default(),
        aliases: HashMap::new(),
        fns: Vec::new(),
        by_name: HashMap::new(),
        modules,
        next_local: 0,
        used: HashSet::new(),
        bindings: Vec::new(),
        literals: Vec::new(),
        calls: HashSet::new(),
        starts: Vec::new(),
        facts: Vec::new(),
    };
    let result = check_program(program, &mut c);
    let mut names = std::mem::take(&mut c.facts);
    for n in &mut names {
        let show = |t: &Ty| c.solver.finish(t).unwrap_or_else(|| c.solver.resolve(t));
        n.ty = FnTy { params: n.ty.params.as_ref().map(|p| p.iter().map(show).collect()), result: show(&n.ty.result) };
    }
    names.sort_by_key(|n| n.span.start);
    (result, names)
}

fn check_program<'a>(program: &'a Program, c: &mut Checker<'a>) -> Result<Checked, Vec<Diag>> {
    let mut errors = Vec::new();

    // Aliases may use the ones above them.
    for t in &program.types {
        if Ty::from_name(&t.name).is_some() || c.aliases.contains_key(&t.name) {
            errors.push(Diag::error(t.span, format!("the type `{}` already exists", t.name)));
            continue;
        }
        match c.type_expr(&t.ty) {
            Ok(ty) => {
                c.aliases.insert(t.name.clone(), ty);
            }
            Err(d) => errors.push(d),
        }
    }

    let mut groups: Vec<Group> = Vec::new();
    for e in &program.equations {
        let last = groups.len().wrapping_sub(1);
        if let Some(&i) = c.by_name.get(e.name.as_str()) {
            let first = groups[i].equations[0];
            if i != last {
                errors.push(
                    Diag::error(e.span, format!("`{}` is already defined above", e.name))
                        .help("write all the equations of a function together"),
                );
            } else if first.params.as_ref().map(Vec::len) != e.params.as_ref().map(Vec::len) {
                errors.push(Diag::error(e.span, format!("every equation of `{}` needs the same parameters", e.name)));
            } else {
                groups[i].equations.push(e);
            }
            continue;
        }
        if e.name == "_" {
            errors.push(Diag::error(e.span, "`_` can't be the name of a function"));
            continue;
        }
        c.by_name.insert(&e.name, groups.len());
        groups.push(Group { name: &e.name, equations: vec![e] });
    }

    let mut sigs: HashMap<&str, &SigDecl> = HashMap::new();
    for s in &program.sigs {
        if sigs.insert(&s.name, s).is_some() {
            errors.push(Diag::error(s.span, format!("`{}` already has a type", s.name)));
        }
        if !c.by_name.contains_key(s.name.as_str()) {
            errors.push(Diag::error(s.span, format!("`{}` has a type, but no equations", s.name)));
        }
    }

    for g in &groups {
        let first = g.equations[0];
        let mut ty = FnTy {
            params: first.params.as_ref().map(|p| p.iter().map(|_| c.solver.fresh(Kind::Any)).collect()),
            result: c.solver.fresh(Kind::Any),
        };
        if let Some(s) = sigs.get(g.name) {
            match c.signature(&s.sig) {
                Ok(sig) if sig.params.as_ref().map(Vec::len) == ty.params.as_ref().map(Vec::len) => ty = sig,
                Ok(sig) => {
                    let count = |t: &FnTy| match t.params.as_ref().map_or(0, Vec::len) {
                        0 => "no arguments".to_string(),
                        1 => "1 argument".to_string(),
                        n => format!("{n} arguments"),
                    };
                    let d = Diag::error(
                        s.span,
                        format!("this type has {}, but the equations have {}", count(&sig), count(&ty)),
                    );
                    let pair = matches!(&sig.params, Some(p) if p.len() > 1) && count(&ty) == "1 argument";
                    errors.push(if pair {
                        d.help("for one argument that is a tuple, write `((a, b)) -> c`")
                    } else {
                        d
                    });
                }
                Err(d) => errors.push(d),
            }
        }
        let sig = sigs.get(g.name).map(|s| s.span);
        let start = sig.filter(|s| s.start < first.span.start).unwrap_or(first.span);
        for span in g.equations.iter().map(|e| e.span).chain(sig) {
            c.facts.push(Name { span, name: g.name.to_string(), ty: ty.clone(), of: Origin::Function(start) });
        }
        c.starts.push(start);
        c.fns.push(ty);
    }
    if let Some(&i) = c.by_name.get("main") {
        let e = groups[i].equations[0];
        if e.params.is_some() {
            errors.push(
                Diag::error(e.span, "`main` doesn't take arguments")
                    .help("use another name, with `export`, for a function that takes arguments"),
            );
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let mut fns = Vec::new();
    let mut uses: Vec<HashSet<usize>> = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        let mut cases = Vec::new();
        c.calls.clear();
        // Locals are numbered per function; the parameters come first.
        for e in &g.equations {
            match c.equation(i, e) {
                Ok(case) => cases.push(case),
                Err(d) => errors.push(d),
            }
        }
        uses.push(std::mem::take(&mut c.calls));
        let exported = g.name == "main" || sigs.get(g.name).is_some_and(|s| s.exported);
        fns.push(TFn { name: g.name.to_string(), ty: c.fns[i].clone(), exported, cases });
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // Everything is inferred now, or never will be.
    for (f, g) in fns.iter_mut().zip(&groups) {
        let unknown = |what: String| {
            Diag::error(g.equations[0].span, what).help(format!("add a line with its type, such as `{} : ...`", g.name))
        };
        if let Some(params) = &mut f.ty.params {
            for (n, p) in params.iter_mut().enumerate() {
                match c.solver.finish(p) {
                    Some(t) => *p = t,
                    None => {
                        errors.push(unknown(format!("can't work out the type of parameter {} of `{}`", n + 1, g.name)));
                    }
                }
            }
        }
        match c.solver.finish(&f.ty.result) {
            Some(t) => f.ty.result = t,
            None => errors.push(unknown(format!("can't work out what type `{}` returns", g.name))),
        }
    }
    for (number, ty, span) in &c.literals {
        if let Some(ty) = c.solver.finish(ty)
            && !fits(*number, &ty)
        {
            let d = Diag::error(*span, format!("this number doesn't fit in `{ty}`"));
            errors.push(if ty == Ty::I32 { d.help("`i64` holds larger numbers") } else { d });
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let mut warnings = Vec::new();
    for (f, g) in fns.iter_mut().zip(&groups) {
        let tys = f.ty.params.clone().unwrap_or_default();
        for case in &mut f.cases {
            c.finish_case(case);
        }
        let name = g.equations[0].span;
        let what = if tys.is_empty() { "equation" } else { "equations" };
        match_cases(&mut f.cases, &tys, name, &format!("{what} of `{}`", g.name), &mut errors, &mut warnings);
        for case in &mut f.cases {
            nested_cases(case, &mut errors, &mut warnings);
        }
    }
    if !fns.iter().any(|f| f.exported) && errors.is_empty() {
        let d = match groups.first() {
            Some(g) => Diag::error(g.equations[0].span, "nothing in this file is exported"),
            None => Diag::error(Span::default(), "this file has no functions"),
        };
        errors.push(d.help("define `main = ...`, or write `export` before a function's type"));
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    for (id, name, span) in &c.bindings {
        if !c.used.contains(id) && !name.starts_with('_') {
            warnings.push(Diag::warning(*span, format!("`{name}` is never used")));
        }
    }
    let mut live = vec![false; fns.len()];
    let mut queue: Vec<usize> = (0..fns.len()).filter(|&i| fns[i].exported).collect();
    while let Some(i) = queue.pop() {
        if !std::mem::replace(&mut live[i], true) {
            queue.extend(uses[i].iter().copied());
        }
    }
    for (i, g) in groups.iter().enumerate() {
        if !live[i] {
            let message = format!("`{}` is never used, so it is left out", g.name);
            warnings.push(Diag::warning(g.equations[0].span, message));
        }
    }
    warnings.sort_by_key(|d| d.span.start);
    Ok(Checked { fns, warnings })
}

fn fits(number: Number, ty: &Ty) -> bool {
    match (number, ty) {
        (Number::Int { value, bits }, Ty::I32) => {
            (i32::MIN as i128..=if bits { u32::MAX as i128 } else { i32::MAX as i128 }).contains(&value)
        }
        (Number::Int { value, bits }, Ty::I64) => {
            (i64::MIN as i128..=if bits { u64::MAX as i128 } else { i64::MAX as i128 }).contains(&value)
        }
        (Number::Float(v), Ty::F32) => (v as f32).is_finite(),
        (Number::Float(v), _) => v.is_finite(),
        _ => true,
    }
}

/// Reports missing cases, and drops the ones that can never be reached.
fn match_cases(
    cases: &mut Vec<TCase>,
    tys: &[Ty],
    span: Span,
    what: &str,
    errors: &mut Vec<Diag>,
    warnings: &mut Vec<Diag>,
) {
    let mut rows: Vec<Vec<TPat>> = Vec::new();
    cases.retain(|case| {
        let reachable = cases::missing(&rows, &case.patterns, tys).is_some();
        if !reachable {
            warnings.push(Diag::warning(case.span, "this case can never be reached, because the ones above cover it"));
        }
        if case.guard.is_none() {
            rows.push(case.patterns.clone());
        }
        reachable
    });
    if let Some(example) = cases::missing(&rows, &vec![TPat::Any; tys.len()], tys) {
        let message = if tys.is_empty() {
            format!("the {what} only has a value when its guard is true")
        } else {
            format!("the {what} don't cover every case: nothing matches `{}`", example.join(", "))
        };
        errors.push(Diag::error(span, message).help("end with a case that has no guard and uses names or `_`"));
    }
}

fn nested_cases(case: &mut TCase, errors: &mut Vec<Diag>, warnings: &mut Vec<Diag>) {
    if let Some(g) = &mut case.guard {
        walk_matches(g, errors, warnings);
    }
    walk_matches(&mut case.body, errors, warnings);
}

fn walk_matches(e: &mut TExpr, errors: &mut Vec<Diag>, warnings: &mut Vec<Diag>) {
    if let TKind::Match(values, cases) = &mut e.kind {
        let tys: Vec<Ty> = values.iter().map(|v| v.ty.clone()).collect();
        let span = cases[0].span;
        match_cases(cases, &tys, span, "cases of this `match`", errors, warnings);
        for case in cases {
            nested_cases(case, errors, warnings);
        }
    }
    e.each_child(&mut |child| walk_matches(child, errors, warnings));
}

impl TExpr {
    /// Visits direct children, except the insides of `match` cases.
    fn each_child(&mut self, f: &mut dyn FnMut(&mut TExpr)) {
        match &mut self.kind {
            TKind::Number(_) | TKind::Bool(_) | TKind::Local(_) => {}
            TKind::Call(_, args) | TKind::Builtin(_, args) | TKind::Tuple(args) | TKind::Match(args, _) => {
                args.iter_mut().for_each(f)
            }
            TKind::Negate(a) | TKind::Not(a) => f(a),
            TKind::Binary(_, a, b) => {
                f(a);
                f(b);
            }
            TKind::If(a, b, c) => {
                f(a);
                f(b);
                f(c);
            }
            TKind::Block(bindings, result) => {
                bindings.iter_mut().for_each(|(_, v)| f(v));
                f(result);
            }
        }
    }
}

impl Checker<'_> {
    fn type_expr(&self, t: &TypeExpr) -> Res<Ty> {
        match t {
            TypeExpr::Tuple(parts) if parts.len() == 1 => self.type_expr(&parts[0]),
            TypeExpr::Tuple(parts) => Ok(Ty::Tuple(parts.iter().map(|p| self.type_expr(p)).collect::<Res<_>>()?)),
            TypeExpr::Name(name, span) => {
                Ty::from_name(name).or_else(|| self.aliases.get(name).cloned()).ok_or_else(|| {
                    let d = Diag::error(*span, format!("there is no type called `{name}`"));
                    match name.as_str() {
                        "int" => d.help("whole numbers are `i32` or `i64`"),
                        "float" => d.help("floating-point numbers are `f32` or `f64`"),
                        _ => d,
                    }
                })
            }
        }
    }

    fn signature(&self, s: &Signature) -> Res<FnTy> {
        let params = match &s.params {
            Some(p) => Some(p.iter().map(|t| self.type_expr(t)).collect::<Res<_>>()?),
            None => None,
        };
        Ok(FnTy { params, result: self.type_expr(&s.result)? })
    }

    fn expect(&mut self, want: &Ty, got: &Ty, span: Span) -> Res<()> {
        let (w, g) = (self.solver.describe(want), self.solver.describe(got));
        if self.solver.unify(want, got) {
            return Ok(());
        }
        let d = Diag::error(span, format!("this should be {w}, but it is {g}"));
        let numeric = |t: &Ty| matches!(t, Ty::I32 | Ty::I64 | Ty::F32 | Ty::F64);
        let want = self.solver.resolve(want);
        Err(if numeric(&want) && numeric(&self.solver.resolve(got)) {
            d.help(format!("convert it with `{want}(...)`"))
        } else {
            d
        })
    }

    fn equation(&mut self, index: usize, e: &Equation) -> Res<TCase> {
        let ty = self.fns[index].clone();
        let mut scope = Scope::default();
        let mut patterns = Vec::new();
        for (p, t) in e.params.iter().flatten().zip(ty.params.iter().flatten()) {
            patterns.push(self.pattern(p, t, &mut scope, false)?);
        }
        let guard = match &e.guard {
            Some(g) => Some(self.expr_of(g, &Ty::Bool, &mut scope)?),
            None => None,
        };
        let body = self.expr_of(&e.body, &ty.result, &mut scope)?;
        Ok(TCase { patterns, guard, body, span: e.span })
    }

    /// `warn` asks for a warning if a name in the pattern is never used.
    fn pattern(&mut self, p: &Pattern, ty: &Ty, scope: &mut Scope, warn: bool) -> Res<TPat> {
        Ok(match &p.kind {
            PatternKind::Any => TPat::Any,
            PatternKind::Name(name) => {
                if scope.names.iter().any(|(n, ..)| n == name) {
                    return Err(Diag::error(p.span, format!("`{name}` already has a value here"))
                        .help("a name never changes its value; pick a new name"));
                }
                let id = self.next_local;
                self.next_local += 1;
                scope.names.push((name.clone(), id, ty.clone(), p.span));
                self.local_fact(name, ty, p.span, p.span);
                if warn {
                    self.bindings.push((id, name.clone(), p.span));
                }
                TPat::Bind(id)
            }
            PatternKind::Number(n) => {
                let t = self.number_type(*n);
                self.expect(ty, &t, p.span)?;
                self.literals.push((*n, ty.clone(), p.span));
                TPat::Number(*n, ty.clone())
            }
            PatternKind::Bool(b) => {
                self.expect(ty, &Ty::Bool, p.span)?;
                TPat::Bool(*b)
            }
            PatternKind::Tuple(parts) => {
                let tys: Vec<Ty> = parts.iter().map(|_| self.solver.fresh(Kind::Any)).collect();
                self.expect(ty, &Ty::Tuple(tys.clone()), p.span)?;
                let parts = parts.iter().zip(&tys);
                TPat::Tuple(parts.map(|(p, t)| self.pattern(p, t, scope, warn)).collect::<Res<_>>()?)
            }
            PatternKind::Or(options) => {
                let before = scope.names.len();
                let options = options.iter().map(|o| self.pattern(o, ty, scope, warn)).collect::<Res<_>>()?;
                if scope.names.len() != before {
                    return Err(Diag::error(p.span, "patterns joined with `|` can't name anything")
                        .help("write a separate case for each, or use `_`"));
                }
                TPat::Or(options)
            }
        })
    }

    fn local_fact(&mut self, name: &str, ty: &Ty, span: Span, start: Span) {
        let ty = FnTy { params: None, result: ty.clone() };
        self.facts.push(Name { span, name: name.to_string(), ty, of: Origin::Local(start) });
    }

    fn number_type(&mut self, n: Number) -> Ty {
        self.solver.fresh(match n {
            Number::Int { .. } => Kind::Number,
            Number::Float(_) => Kind::Float,
        })
    }

    fn expr_of(&mut self, e: &Expr, want: &Ty, scope: &mut Scope) -> Res<TExpr> {
        let t = self.expr(e, scope)?;
        // Point at the part that has the wrong type, not at the whole block around it.
        let mut at = e;
        while let ExprKind::Block(_, result) = &at.kind {
            at = result;
        }
        self.expect(want, &t.ty, at.span)?;
        Ok(t)
    }

    fn expr(&mut self, e: &Expr, scope: &mut Scope) -> Res<TExpr> {
        let (kind, ty) = match &e.kind {
            ExprKind::Number(n) => {
                let ty = self.number_type(*n);
                self.literals.push((*n, ty.clone(), e.span));
                (TKind::Number(*n), ty)
            }
            ExprKind::Bool(b) => (TKind::Bool(*b), Ty::Bool),
            ExprKind::Name { module: None, name } => match scope.names.iter().find(|(n, ..)| n == name) {
                Some((_, id, ty, start)) => {
                    let (id, ty, start) = (*id, ty.clone(), *start);
                    self.used.insert(id);
                    self.local_fact(name, &ty, e.span, start);
                    (TKind::Local(id), ty)
                }
                None => return self.call(None, name, e.span, None, e.span, scope),
            },
            ExprKind::Name { module, name } => return self.call(module.as_deref(), name, e.span, None, e.span, scope),
            ExprKind::Call { module, name, name_span, args } => {
                return self.call(module.as_deref(), name, *name_span, Some(args), e.span, scope);
            }
            ExprKind::Negate(a) => {
                let ty = self.solver.fresh(Kind::Number);
                let a = self.expr_of(a, &ty, scope)?;
                (TKind::Negate(Box::new(a)), ty)
            }
            ExprKind::Not(a) => {
                let a = self.expr_of(a, &Ty::Bool, scope)?;
                (TKind::Not(Box::new(a)), Ty::Bool)
            }
            ExprKind::Binary { op, op_span, left, right } => {
                let (operands, result) = match *op {
                    "and" | "or" => (Ty::Bool, Some(Ty::Bool)),
                    "==" | "!=" => (self.solver.fresh(Kind::Scalar), Some(Ty::Bool)),
                    "<" | "<=" | ">" | ">=" => (self.solver.fresh(Kind::Number), Some(Ty::Bool)),
                    "<<" | ">>" | ">>>" | "&" | "|" | "^" => (self.solver.fresh(Kind::Whole), None),
                    _ => (self.solver.fresh(Kind::Number), None),
                };
                let l = self.expr(left, scope)?;
                let r = self.expr(right, scope)?;
                let (lt, rt) = (self.solver.describe(&l.ty), self.solver.describe(&r.ty));
                let want = self.solver.describe(&operands);
                if !self.solver.unify(&operands, &l.ty) {
                    return Err(Diag::error(left.span, format!("`{op}` works on {want}, but this is {lt}")));
                }
                if !self.solver.unify(&operands, &r.ty) {
                    if want.starts_with('`') {
                        return Err(Diag::error(right.span, format!("`{op}` works on {want}, but this is {rt}")));
                    }
                    let d = Diag::error(*op_span, format!("the two sides of `{op}` differ: {lt} and {rt}"));
                    return Err(d.help("convert one side, for example with `f64(...)` or `i32(...)`"));
                }
                let ty = result.unwrap_or(operands);
                (TKind::Binary(op, Box::new(l), Box::new(r)), ty)
            }
            ExprKind::If(c, a, b) => {
                let c = self.expr_of(c, &Ty::Bool, scope)?;
                let a = self.expr(a, scope)?;
                let b = self.expr_of(b, &a.ty, scope)?;
                let ty = a.ty.clone();
                (TKind::If(Box::new(c), Box::new(a), Box::new(b)), ty)
            }
            ExprKind::Match(value, cases) => {
                let value = self.expr(value, scope)?;
                let result = self.solver.fresh(Kind::Any);
                let mut out = Vec::new();
                for case in cases {
                    let depth = scope.names.len();
                    let pattern = self.pattern(&case.pattern, &value.ty, scope, false)?;
                    let guard = match &case.guard {
                        Some(g) => Some(self.expr_of(g, &Ty::Bool, scope)?),
                        None => None,
                    };
                    let body = self.expr_of(&case.body, &result, scope)?;
                    scope.names.truncate(depth);
                    out.push(TCase { patterns: vec![pattern], guard, body, span: case.pattern.span });
                }
                (TKind::Match(vec![value], out), result)
            }
            ExprKind::Block(bindings, result) => {
                let depth = scope.names.len();
                let mut out = Vec::new();
                for (p, v) in bindings {
                    let value = self.expr(v, scope)?;
                    let pattern = self.pattern(p, &value.ty, scope, true)?;
                    if refutable(&pattern) {
                        return Err(Diag::error(p.span, "a binding has to match every value")
                            .help("use `match` to look for particular values"));
                    }
                    out.push((pattern, value));
                }
                let result = self.expr(result, scope)?;
                scope.names.truncate(depth);
                let ty = result.ty.clone();
                (TKind::Block(out, Box::new(result)), ty)
            }
            ExprKind::Tuple(items) => {
                let items = items.iter().map(|i| self.expr(i, scope)).collect::<Res<Vec<_>>>()?;
                let ty = Ty::Tuple(items.iter().map(|i| i.ty.clone()).collect());
                (TKind::Tuple(items), ty)
            }
        };
        Ok(TExpr { kind, ty })
    }

    /// `args` is None when the name is used without parentheses.
    fn call(
        &mut self,
        module: Option<&str>,
        name: &str,
        span: Span,
        args: Option<&[Expr]>,
        whole: Span,
        scope: &mut Scope,
    ) -> Res<TExpr> {
        let shown = module.map_or(name.to_string(), |m| format!("{m}.{name}"));
        let (target, ty) = match module {
            Some(m) => {
                let Some(i) = self.modules.iter().position(|x| x.name == m) else {
                    let d = Diag::error(span, format!("there is no module called `{m}` here"));
                    return Err(d.help(format!("add `import {m} from \"{m}.wasm\"` at the top")));
                };
                let Some(ty) = self.modules[i].exports.get(name) else {
                    let d = Diag::error(span, format!("the module `{m}` has no `{name}`"));
                    let near = closest(name, self.modules[i].exports.keys().map(String::as_str));
                    return Err(match near {
                        Some(n) => d.help(format!("did you mean `{m}.{n}`?")),
                        None => d,
                    });
                };
                (FnRef::Import(i, name.to_string()), ty.clone())
            }
            None => match self.by_name.get(name) {
                Some(&i) if scope.names.iter().all(|(n, ..)| n != name) || args.is_some() => {
                    self.calls.insert(i);
                    (FnRef::Own(i), self.fns[i].clone())
                }
                _ => {
                    if let Some(b) = BUILTINS.iter().find(|b| b.0 == name) {
                        return self.builtin(b, span, args, whole, scope);
                    }
                    if scope.names.iter().any(|(n, ..)| n == name) {
                        return Err(Diag::error(span, format!("`{name}` is a value, not a function")));
                    }
                    let d = Diag::error(span, format!("there is nothing called `{name}` here"));
                    if self.modules.iter().any(|m| m.name == name) {
                        return Err(d.help(format!("use one of the module's functions, as in `{name}.example(...)`")));
                    }
                    if let Some(m) = self.modules.iter().find(|m| m.exports.contains_key(name)) {
                        return Err(d.help(format!("did you mean `{}.{name}`?", m.name)));
                    }
                    let names = self.by_name.keys().copied().chain(scope.names.iter().map(|(n, ..)| n.as_str()));
                    let near = closest(name, names.chain(BUILTINS.iter().map(|b| b.0)));
                    return Err(match near {
                        Some(n) => d.help(format!("did you mean `{n}`?")),
                        None => d,
                    });
                }
            },
        };
        let of = match &target {
            FnRef::Own(i) => Origin::Function(self.starts[*i]),
            FnRef::Import(i, _) => Origin::Module(self.modules[*i].name.clone()),
        };
        self.facts.push(Name { span, name: name.to_string(), ty: ty.clone(), of });
        let params = match (&ty.params, args) {
            (None, None) => &vec![],
            (None, Some(_)) => {
                return Err(Diag::error(whole, format!("`{shown}` is a constant"))
                    .help(format!("use it without parentheses: `{shown}`")));
            }
            (Some(p), None) => {
                return Err(Diag::error(span, format!("`{shown}` is a function, and needs its arguments"))
                    .help(format!("it takes {}", count(p.len()))));
            }
            (Some(p), Some(_)) => p,
        };
        let args = self.args(&shown, params, args.unwrap_or(&[]), whole, scope)?;
        Ok(TExpr { kind: TKind::Call(target, args), ty: ty.result })
    }

    fn args(&mut self, name: &str, params: &[Ty], args: &[Expr], span: Span, scope: &mut Scope) -> Res<Vec<TExpr>> {
        if params.len() != args.len() {
            return Err(Diag::error(
                span,
                format!("`{name}` takes {}, but this call has {}", count(params.len()), args.len()),
            ));
        }
        args.iter().zip(params).map(|(a, p)| self.expr_of(a, p, scope)).collect()
    }

    fn builtin(
        &mut self,
        b: &(&'static str, usize, Kind),
        span: Span,
        args: Option<&[Expr]>,
        whole: Span,
        scope: &mut Scope,
    ) -> Res<TExpr> {
        let &(name, arity, kind) = b;
        let Some(args) = args else {
            return Err(Diag::error(span, format!("`{name}` is a function, and needs its arguments"))
                .help(format!("it takes {}", count(arity))));
        };
        let ty = match name {
            "to_bits" => Ty::F64,
            "from_bits" => Ty::I64,
            _ => self.solver.fresh(kind),
        };
        let args = self.args(name, &vec![ty.clone(); arity], args, whole, scope)?;
        let params = Some(vec![ty.clone(); arity]);
        let result = match name {
            "to_bits" => Ty::I64,
            "from_bits" => Ty::F64,
            n if CONVERSIONS.contains(&n) => Ty::from_name(n).unwrap(),
            _ => ty,
        };
        let ty = FnTy { params, result: result.clone() };
        self.facts.push(Name { span, name: name.to_string(), ty, of: Origin::Builtin });
        Ok(TExpr { kind: TKind::Builtin(name, args), ty: result })
    }

    fn finish_case(&self, case: &mut TCase) {
        case.patterns.iter_mut().for_each(|p| self.finish_pattern(p));
        if let Some(g) = &mut case.guard {
            self.finish_expr(g);
        }
        self.finish_expr(&mut case.body);
    }

    fn finish_pattern(&self, p: &mut TPat) {
        match p {
            TPat::Number(_, ty) => *ty = self.solver.finish(ty).unwrap(),
            TPat::Tuple(parts) | TPat::Or(parts) => parts.iter_mut().for_each(|p| self.finish_pattern(p)),
            _ => {}
        }
    }

    fn finish_expr(&self, e: &mut TExpr) {
        // Only a value that nothing produces or uses can still be unknown here, so any type will do.
        e.ty = self.solver.finish(&e.ty).unwrap_or(Ty::I32);
        match &mut e.kind {
            TKind::Match(_, cases) => cases.iter_mut().for_each(|c| self.finish_case(c)),
            TKind::Block(bindings, _) => bindings.iter_mut().for_each(|(p, _)| self.finish_pattern(p)),
            _ => {}
        }
        e.each_child(&mut |c| self.finish_expr(c));
    }
}

fn refutable(p: &TPat) -> bool {
    match p {
        TPat::Any | TPat::Bind(_) => false,
        TPat::Tuple(parts) => parts.iter().any(refutable),
        _ => true,
    }
}

fn count(n: usize) -> String {
    if n == 1 { "1 argument".into() } else { format!("{n} arguments") }
}

/// The candidate that is at most two edits away from `name`.
fn closest<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let distance = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.chars().enumerate() {
            let mut diagonal = std::mem::replace(&mut row[0], i + 1);
            for (j, y) in b.iter().enumerate() {
                let next = (diagonal + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
                diagonal = std::mem::replace(&mut row[j + 1], next);
            }
        }
        row[b.len()]
    };
    let limit = if name.len() <= 3 { 1 } else { 2 };
    candidates.map(|c| (distance(name, c), c)).filter(|(d, c)| *d <= limit && *d < c.len()).min().map(|(_, c)| c)
}
