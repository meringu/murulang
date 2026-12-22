//! Names, types, effects and missing cases. Turns the syntax tree into a typed one.

use crate::ast::*;
use crate::cases;
use crate::diag::{Diag, Span};
use crate::types::{Data, FnTy, Kind, Solver, Ty};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

type Res<T> = Result<T, Diag>;

pub type LocalId = usize;
/// A place in `World::fns`.
pub type DefId = usize;

#[derive(Debug, Clone)]
pub struct TExpr {
    pub kind: TKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TKind {
    Number(Number),
    Bool(bool),
    Text(Rc<[u8]>),
    Local(LocalId),
    /// The types are those chosen for the function's type parameters.
    Call(DefId, Vec<Ty>, Vec<TExpr>),
    /// Calls a function that was passed as an argument.
    CallLocal(LocalId, Vec<TExpr>),
    /// A function as an argument.
    Function(DefId, Vec<Ty>),
    Lambda(Rc<Lambda>),
    Builtin(&'static str, Vec<TExpr>),
    Negate(Box<TExpr>),
    Not(Box<TExpr>),
    Binary(&'static str, Box<TExpr>, Box<TExpr>),
    If(Box<TExpr>, Box<TExpr>, Box<TExpr>),
    Match(Box<TExpr>, Vec<TCase>),
    Block(Vec<(TPat, TExpr)>, Box<TExpr>),
    Tuple(Vec<TExpr>),
    List(Vec<TExpr>),
    Index(Box<TExpr>, Box<TExpr>),
    /// The number of the case, and its fields.
    Case(usize, Vec<TExpr>),
    /// A field by its name. Checking replaces it by a name that a pattern gives.
    Field(Box<TExpr>, String),
}

#[derive(Debug, Clone)]
pub struct Lambda {
    /// One case, so that its parameters are matched like a function's.
    pub case: TCase,
    pub ty: FnTy,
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
    /// Bytes that start with the text. Without a rest, they are the text.
    Text(Rc<[u8]>, Option<Box<TPat>>),
    /// The first items of a list or bytes. Without a rest, they are all.
    List(Vec<TPat>, Option<Box<TPat>>),
    Case(usize, Vec<TPat>),
    Or(Vec<TPat>),
}

pub enum Source {
    /// The parameters are the matched values.
    Cases(Vec<TCase>),
    Host {
        module: String,
        field: String,
    },
    /// From a compiled module, a place in `World::linked`.
    Linked {
        module: usize,
        name: String,
    },
}

pub struct FnDef {
    pub name: String,
    pub module: usize,
    pub ty: FnTy,
    pub exported: bool,
    pub source: Source,
}

#[derive(Debug, Clone)]
pub enum TypeDef {
    Alias(Vec<u8>, Ty),
    Data(usize),
}

#[derive(Default)]
pub struct Module {
    /// As it was imported.
    pub file: String,
    pub exports: HashMap<String, DefId>,
    pub types: HashMap<String, TypeDef>,
    /// The type and number of each case.
    pub cases: HashMap<String, (usize, usize)>,
}

/// Every module of a program. The first one has the names that need no import.
#[derive(Default)]
pub struct World {
    pub datas: Vec<Data>,
    pub fns: Vec<FnDef>,
    pub modules: Vec<Module>,
    pub linked: Vec<crate::wasm::Module>,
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
    /// A field of a value
    Field,
}

/// `seq[...]` or `value.field`, whose type wasn't known when it was read.
struct Later {
    of: Ty,
    item: Ty,
    field: Option<(String, Span)>,
}

struct Checker<'a> {
    world: &'a mut World,
    solver: Solver,
    module: Module,
    /// The modules this one imports, by the names it gives them.
    imports: &'a [(String, usize)],
    /// The place of this module's first function among all of them.
    base: DefId,
    fns: Vec<FnTy>,
    by_name: HashMap<&'a str, usize>,
    next_local: LocalId,
    used: HashSet<LocalId>,
    /// Bindings to warn about if nothing uses them.
    bindings: Vec<(LocalId, String, Span)>,
    /// Every local name, to see that those of functions match what they do.
    locals: Vec<(String, Ty, Span)>,
    literals: Vec<(Number, Ty, Span)>,
    later: Vec<Later>,
    /// Names for the fields of the records that have a name themselves.
    split: HashMap<LocalId, Vec<LocalId>>,
    calls: HashSet<usize>,
    /// Whether the code being read may do things, and whether it did.
    may: bool,
    did: bool,
    /// Where each function starts.
    starts: Vec<Span>,
    facts: Vec<Name>,
    errors: Vec<Diag>,
}

const CONVERSIONS: &[&str] = &["i32", "i64", "f32", "f64"];
const STORED: &str = "functions can be passed as arguments, but not stored or returned";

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
    ("len", 1, Kind::Sequence),
    ("slice", 3, Kind::Sequence),
    ("byte", 1, Kind::Whole),
];

/// The module's place in the world and warnings, or else errors.
pub type Checked = Result<(usize, Vec<Diag>), Vec<Diag>>;

/// Adds a module to the world. Also reports warnings, and what each name in the program means, as far as that is known.
/// `names` says whether to list the names in the program with their types, for editors.
pub fn check(
    program: &Program,
    file: &str,
    world: &mut World,
    imports: &[(String, usize)],
    names: bool,
) -> (Checked, Vec<Name>) {
    let base = world.fns.len();
    let mut c = Checker {
        world,
        solver: Solver::default(),
        module: Module { file: file.to_string(), ..Module::default() },
        imports,
        base,
        fns: Vec::new(),
        by_name: HashMap::new(),
        next_local: 0,
        used: HashSet::new(),
        bindings: Vec::new(),
        locals: Vec::new(),
        literals: Vec::new(),
        later: Vec::new(),
        split: HashMap::new(),
        calls: HashSet::new(),
        may: false,
        did: false,
        starts: Vec::new(),
        facts: Vec::new(),
        errors: Vec::new(),
    };
    let result = check_program(program, &mut c);
    let mut names = if names { std::mem::take(&mut c.facts) } else { Vec::new() };
    for n in &mut names {
        n.ty = n.ty.map(&mut |t| c.solver.finish(t).unwrap_or_else(|| c.solver.resolve(t)));
    }
    names.sort_by_key(|n| n.span.start);
    (result, names)
}

fn types(program: &Program, c: &mut Checker) {
    let exists = |c: &Checker, name: &str| c.module.types.contains_key(name) || Ty::from_name(name).is_some();
    // Types with cases may mention each other, so they all get their places first.
    let mut datas = Vec::new();
    let mut aliases = Vec::new();
    for t in &program.types {
        if program.types.iter().take_while(|u| !std::ptr::eq(*u, t)).any(|u| u.name == t.name) || exists(c, &t.name) {
            c.errors.push(Diag::error(t.span, format!("the type `{}` already exists", t.name)));
            continue;
        }
        match &t.body {
            TypeBody::Alias(ty) => aliases.push((t, ty.clone())),
            // `type Board = Grid(i32)` gives an existing type another name.
            TypeBody::Cases(cases)
                if cases.len() == 1
                    && cases[0].names.is_empty()
                    && cases[0].name != t.name
                    && (program.types.iter().any(|u| u.name == cases[0].name)
                        || c.world.modules.first().is_some_and(|m| m.types.contains_key(&cases[0].name))) =>
            {
                let CaseDecl { name, span, fields, .. } = cases[0].clone();
                aliases.push((t, TypeExpr::Name { module: None, name, args: fields, span }));
            }
            TypeBody::Cases(cases) => {
                let id = c.world.datas.len();
                c.world.datas.push(Data {
                    name: t.name.as_str().into(),
                    params: t.params.clone(),
                    cases: Vec::new(),
                    names: cases[0].names.clone(),
                    recursive: false,
                });
                c.module.types.insert(t.name.clone(), TypeDef::Data(id));
                datas.push((id, t, cases));
            }
        }
    }
    let unknown = |t: &TypeDecl, ty: &Ty| {
        let mut used = Vec::new();
        ty.params(&mut used);
        used.iter().find(|p| !t.params.contains(p)).map(|p| {
            let p = *p as char;
            Diag::error(t.span, format!("`{p}` isn't a parameter of `{}`", t.name))
                .help(format!("write `type {}({p}) = ...`", t.name))
        })
    };
    // Aliases may use the ones above them.
    for (t, body) in aliases {
        match c.type_expr(&body) {
            Ok(ty) => {
                c.errors.extend(unknown(t, &ty));
                c.module.types.insert(t.name.clone(), TypeDef::Alias(t.params.clone(), ty));
            }
            Err(d) => c.errors.push(d),
        }
    }
    let first = datas.first().map_or(0, |d| d.0);
    for (id, t, cases) in datas {
        for (n, case) in cases.iter().enumerate() {
            let mut fields = Vec::new();
            for f in &case.fields {
                match c.type_expr(f) {
                    Ok(ty) if ty.any(&|t| matches!(t, Ty::Fn(_))) => c.errors.push(Diag::error(case.span, STORED)),
                    Ok(ty) => {
                        c.errors.extend(unknown(t, &ty));
                        fields.push(ty);
                    }
                    Err(d) => c.errors.push(d),
                }
            }
            if c.module.cases.insert(case.name.clone(), (id, n)).is_some() {
                c.errors.push(Diag::error(case.span, format!("there is already a case called `{}`", case.name)));
            }
            c.world.datas[id].cases.push((case.name.clone(), fields));
        }
        if cases.len() > 100 {
            c.errors.push(Diag::error(t.span, "a type can have 100 cases at most"));
        }
    }
    // A type that holds itself needs a place in memory for each value. Lists already have one.
    fn holds(ty: &Ty, what: usize, datas: &[Data], seen: &mut Vec<usize>) -> bool {
        match ty {
            Ty::List(_) | Ty::Fn(_) => false,
            Ty::Data(id, _, args) => {
                *id == what || args.iter().any(|a| holds(a, what, datas, seen)) || {
                    !seen.contains(id) && {
                        seen.push(*id);
                        datas[*id].cases.iter().flat_map(|c| &c.1).any(|f| holds(f, what, datas, seen))
                    }
                }
            }
            t => t.parts().into_iter().any(|p| holds(p, what, datas, seen)),
        }
    }
    for id in first..c.world.datas.len() {
        let datas = &c.world.datas;
        let recursive = datas[id].cases.iter().flat_map(|c| &c.1).any(|f| holds(f, id, datas, &mut vec![]));
        c.world.datas[id].recursive = recursive;
    }
}

fn check_program<'a>(program: &'a Program, c: &mut Checker<'a>) -> Result<(usize, Vec<Diag>), Vec<Diag>> {
    types(program, c);
    let mut errors = std::mem::take(&mut c.errors);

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
            effect: g.name.ends_with('!'),
        };
        if let Some(s) = sigs.get(g.name) {
            match c.signature(&s.sig, g.name, s.span) {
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
    for h in &program.hosts {
        if c.by_name.insert(&h.name, c.fns.len()).is_some() {
            errors.push(Diag::error(h.span, format!("`{}` is already defined", h.name)));
        }
        let ty = c.signature(&h.sig, &h.name, h.span).and_then(|ty| match h.module.as_str() {
            crate::lower::INTERNAL => Ok(ty),
            _ => host_type(&ty, h.span).map(|_| ty),
        });
        let ty = ty.unwrap_or_else(|d| {
            errors.push(d);
            FnTy { params: None, result: Ty::unit(), effect: false }
        });
        c.facts.push(Name { span: h.span, name: h.name.clone(), ty: ty.clone(), of: Origin::Function(h.span) });
        c.starts.push(h.span);
        c.fns.push(ty);
    }
    if let Some(&i) = c.by_name.get("main")
        && i < groups.len()
    {
        let e = groups[i].equations[0];
        if e.params.is_some() {
            errors.push(
                Diag::error(e.span, "`main` doesn't take arguments")
                    .help("use `main!(args)` for a command, or another name with `export` for a function"),
            );
        }
    }
    if let Some(&i) = c.by_name.get("main!")
        && i < groups.len()
    {
        let e = groups[i].equations[0];
        let list = Ty::List(Box::new(Ty::Bytes));
        let ty = c.fns[i].clone();
        let fits = match ty.params.as_deref() {
            None => true,
            Some([p]) => c.solver.unify(&list, p),
            _ => false,
        };
        if !fits {
            errors.push(Diag::error(e.span, "`main!` takes nothing, or the command's arguments as `[bytes]`"));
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
        c.settle_later(false);
        let exported = matches!(g.name, "main" | "main!") || sigs.get(g.name).is_some_and(|s| s.exported);
        fns.push((c.fns[i].clone(), exported, cases));
    }
    while c.settle_later(false) || c.settle_later(true) {}
    errors.append(&mut c.errors);
    if !errors.is_empty() {
        return Err(errors);
    }

    // Everything is inferred now, or never will be.
    for ((ty, ..), g) in fns.iter_mut().zip(&groups) {
        let unknown = |what: String| {
            Diag::error(g.equations[0].span, what).help(format!("add a line with its type, such as `{} : ...`", g.name))
        };
        for (n, p) in ty.params.iter_mut().flatten().enumerate() {
            match c.solver.finish(p) {
                Some(t) => *p = t,
                None => errors.push(unknown(format!("can't work out the type of parameter {} of `{}`", n + 1, g.name))),
            }
        }
        match c.solver.finish(&ty.result) {
            Some(t) => ty.result = t,
            None => errors.push(unknown(format!("can't work out what type `{}` returns", g.name))),
        }
        if !sigs.contains_key(g.name) && !ty.generics().is_empty() {
            errors.push(unknown(format!("`{}` works on any type, so it needs its type written down", g.name)));
        }
        if !passed_only(ty) {
            errors.push(Diag::error(g.equations[0].span, STORED));
        }
        if g.name == "main!" && ty.result != Ty::I32 && ty.result != Ty::unit() {
            errors.push(
                Diag::error(g.equations[0].span, format!("`main!` gives a `{}`", ty.result))
                    .help("it ends with `()`, or with the command's exit code, an `i32`"),
            );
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
    for (name, ty, span) in &c.locals {
        let effect = name.ends_with('!');
        match c.solver.resolve(ty) {
            Ty::Fn(f) if f.effect && !effect => errors.push(
                Diag::error(*span, format!("`{name}` is a function that does something, so its name ends in `!`"))
                    .help(format!("call it `{name}!`")),
            ),
            Ty::Fn(f) if f.effect == effect => {}
            t if effect => errors.push(Diag::error(
                *span,
                format!(
                    "`{name}` ends in `!`, but it is {}",
                    if matches!(t, Ty::Fn(_)) { "a pure function" } else { "a value" }
                ),
            )),
            _ => {}
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let mut warnings = Vec::new();
    for ((ty, _, cases), g) in fns.iter_mut().zip(&groups) {
        let tys = ty.params.clone().unwrap_or_default();
        for case in cases.iter_mut() {
            c.finish_case(case);
        }
        let name = g.equations[0].span;
        let what = if tys.is_empty() { "equation" } else { "equations" };
        let mut m = Matches { datas: &c.world.datas, errors: &mut errors, warnings: &mut warnings };
        m.cases(cases, &tys, name, &format!("{what} of `{}`", g.name));
        for case in cases {
            m.nested(case);
        }
    }
    errors.append(&mut c.errors);
    let library = c.module.file.starts_with("std/");
    if !library && !fns.iter().any(|f| f.1) && errors.is_empty() && program.types.is_empty() {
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
    let mut live = vec![false; c.fns.len()];
    let mut queue: Vec<usize> = (0..fns.len()).filter(|&i| fns[i].1).collect();
    while let Some(i) = queue.pop() {
        if !std::mem::replace(&mut live[i], true) && i < uses.len() {
            queue.extend(uses[i].iter().copied());
        }
    }
    let all = groups.iter().map(|g| (g.name, g.equations[0].span));
    for (i, (name, span)) in all.chain(program.hosts.iter().map(|h| (h.name.as_str(), h.span))).enumerate() {
        if !live[i] {
            warnings.push(Diag::warning(span, format!("`{name}` is never used, so it is left out")));
        }
    }
    warnings.sort_by_key(|d| d.span.start);

    let module = c.world.modules.len();
    for (g, (ty, exported, cases)) in groups.iter().zip(fns) {
        if exported {
            c.module.exports.insert(g.name.to_string(), c.world.fns.len());
        }
        let source = Source::Cases(cases);
        c.world.fns.push(FnDef { name: g.name.to_string(), module, ty, exported, source });
    }
    for (h, ty) in program.hosts.iter().zip(c.fns.drain(groups.len()..)) {
        let source = Source::Host { module: h.module.clone(), field: h.field.clone() };
        c.world.fns.push(FnDef { name: h.name.clone(), module, ty, exported: false, source });
    }
    c.world.modules.push(std::mem::take(&mut c.module));
    Ok((module, warnings))
}

/// Whether functions only occur as arguments.
fn passed_only(f: &FnTy) -> bool {
    let stored = |t: &Ty| t.any(&|t| matches!(t, Ty::Fn(_)));
    !stored(&f.result)
        && f.params.iter().flatten().all(|p| match p {
            Ty::Fn(g) => passed_only(g),
            p => !stored(p),
        })
}

/// What can cross to the host: numbers, bools, tuples of them, and as arguments also bytes and functions.
fn host_type(f: &FnTy, span: Span) -> Res<()> {
    fn plain(t: &Ty) -> bool {
        match t {
            Ty::Tuple(parts) => parts.iter().all(plain),
            Ty::Param(_) => true,
            t => matches!(t, Ty::I32 | Ty::I64 | Ty::F32 | Ty::F64 | Ty::Bool),
        }
    }
    let bad = |t: &Ty| {
        Err(Diag::error(span, format!("a `{t}` can't pass between a program and its host"))
            .help("numbers, bools and tuples of them can, and as arguments also `bytes` and functions"))
    };
    for p in f.params.iter().flatten() {
        match p {
            Ty::Bytes => {}
            Ty::Fn(g) => {
                if let Some(t) = g.params.iter().flatten().chain([&g.result]).find(|t| !plain(t)) {
                    return bad(t);
                }
            }
            p if !plain(p) => return bad(p),
            _ => {}
        }
    }
    if plain(&f.result) { Ok(()) } else { bad(&f.result) }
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

struct Matches<'a> {
    datas: &'a [Data],
    errors: &'a mut Vec<Diag>,
    warnings: &'a mut Vec<Diag>,
}

impl Matches<'_> {
    /// Reports missing cases, and drops the ones that can never be reached.
    fn cases(&mut self, cases: &mut Vec<TCase>, tys: &[Ty], span: Span, what: &str) {
        let mut rows: Vec<Vec<TPat>> = Vec::new();
        let datas = self.datas;
        cases.retain(|case| {
            let reachable = cases::missing(&rows, &case.patterns, tys, datas).is_some();
            if !reachable {
                let message = "this case can never be reached, because the ones above cover it";
                self.warnings.push(Diag::warning(case.span, message));
            }
            if case.guard.is_none() {
                rows.push(case.patterns.clone());
            }
            reachable
        });
        if let Some(example) = cases::missing(&rows, &vec![TPat::Any; tys.len()], tys, datas) {
            let message = if tys.is_empty() {
                format!("the {what} only has a value when its guard is true")
            } else {
                format!("the {what} don't cover every case: nothing matches `{}`", example.join(", "))
            };
            let d = Diag::error(span, message);
            self.errors.push(d.help("end with a case that has no guard and uses names or `_`"));
        }
    }

    fn nested(&mut self, case: &mut TCase) {
        if let Some(g) = &mut case.guard {
            self.walk(g);
        }
        self.walk(&mut case.body);
    }

    fn walk(&mut self, e: &mut TExpr) {
        match &mut e.kind {
            TKind::Match(value, cases) => {
                self.cases(cases, std::slice::from_ref(&value.ty), cases[0].span, "cases of this `match`");
                cases.iter_mut().for_each(|c| self.nested(c));
            }
            TKind::Lambda(l) => self.nested(&mut Rc::make_mut(l).case),
            _ => {}
        }
        e.each_child(&mut |child| self.walk(child));
    }
}

impl TExpr {
    /// Visits direct children in the order they run, except the insides of `match` cases and lambdas.
    pub fn each_child(&mut self, f: &mut dyn FnMut(&mut TExpr)) {
        match &mut self.kind {
            TKind::Number(_)
            | TKind::Bool(_)
            | TKind::Text(_)
            | TKind::Local(_)
            | TKind::Function(..)
            | TKind::Lambda(_) => {}
            TKind::Call(_, _, args)
            | TKind::CallLocal(_, args)
            | TKind::Builtin(_, args)
            | TKind::Tuple(args)
            | TKind::List(args)
            | TKind::Case(_, args) => args.iter_mut().for_each(f),
            TKind::Negate(a) | TKind::Not(a) | TKind::Match(a, _) | TKind::Field(a, _) => f(a),
            TKind::Binary(_, a, b) | TKind::Index(a, b) => {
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

/// What a name stands for.
enum Meaning {
    Local(LocalId, Ty),
    Function(DefId, FnTy),
    Builtin(&'static (&'static str, usize, Kind)),
}

impl Checker<'_> {
    fn find_module(&self, name: &str, span: Span) -> Res<&Module> {
        match self.imports.iter().find(|i| i.0 == name) {
            Some(i) => Ok(&self.world.modules[i.1]),
            None => {
                let d = Diag::error(span, format!("there is no module called `{name}` here"));
                Err(if crate::std_modules::source(&format!("std/{name}")).is_some() {
                    d.help(format!("add `import std/{name}` at the top"))
                } else {
                    d.help(format!("add `import \"{name}.muru\"` at the top"))
                })
            }
        }
    }

    fn type_expr(&self, t: &TypeExpr) -> Res<Ty> {
        Ok(match t {
            TypeExpr::Tuple(parts) if parts.len() == 1 => self.type_expr(&parts[0])?,
            TypeExpr::Tuple(parts) => Ty::Tuple(parts.iter().map(|p| self.type_expr(p)).collect::<Res<_>>()?),
            TypeExpr::List(item) => Ty::List(Box::new(self.type_expr(item)?)),
            TypeExpr::Fn(f) => Ty::Fn(Box::new(self.fn_type(f)?)),
            TypeExpr::Name { module, name, args, span } => {
                let args: Vec<Ty> = args.iter().map(|a| self.type_expr(a)).collect::<Res<_>>()?;
                let found = match module {
                    Some(m) => self.find_module(m, *span)?.types.get(name),
                    None => {
                        let simple = Ty::from_name(name).or(match name.as_bytes() {
                            &[p @ b'a'..=b'z'] if !self.module.types.contains_key(name) => Some(Ty::Param(p)),
                            _ => None,
                        });
                        if let (Some(ty), true) = (simple, args.is_empty()) {
                            return Ok(ty);
                        }
                        self.module.types.get(name).or_else(|| self.world.modules.first()?.types.get(name))
                    }
                };
                let Some(def) = found else {
                    let d = Diag::error(*span, format!("there is no type called `{name}`"));
                    return Err(match name.as_str() {
                        "int" => d.help("whole numbers are `i32` or `i64`"),
                        "float" => d.help("floating-point numbers are `f32` or `f64`"),
                        "string" | "str" | "String" => d.help("text is `bytes`"),
                        _ => d,
                    });
                };
                let params = match def {
                    TypeDef::Alias(params, _) => params,
                    TypeDef::Data(id) => &self.world.datas[*id].params,
                };
                if params.len() != args.len() {
                    let n = params.len();
                    let example = params.iter().map(|_| "i32").collect::<Vec<_>>().join(", ");
                    let d = Diag::error(*span, format!("the type `{name}` takes {}", count(n)));
                    return Err(if n > 0 { d.help(format!("as in `{name}({example})`")) } else { d });
                }
                match def {
                    TypeDef::Alias(params, ty) => ty.with(params, &args),
                    TypeDef::Data(id) => Ty::Data(*id, self.world.datas[*id].name.clone(), args),
                }
            }
        })
    }

    fn fn_type(&self, s: &Signature) -> Res<FnTy> {
        let params = match &s.params {
            Some(p) => Some(p.iter().map(|t| self.type_expr(t)).collect::<Res<_>>()?),
            None => None,
        };
        Ok(FnTy { params, result: self.type_expr(&s.result)?, effect: s.effect })
    }

    /// The type of the function `name`, whose name says whether it does something.
    fn signature(&self, s: &Signature, name: &str, span: Span) -> Res<FnTy> {
        let ty = FnTy { effect: name.ends_with('!'), ..self.fn_type(s)? };
        if !passed_only(&ty) {
            return Err(Diag::error(span, STORED));
        }
        Ok(ty)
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
        self.may = ty.effect;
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
                let id = self.local(name, ty, p.span);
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
            PatternKind::Text(text) => {
                self.expect(ty, &Ty::Bytes, p.span)?;
                TPat::Text(text.as_slice().into(), None)
            }
            PatternKind::Prefix(text, rest) => {
                self.expect(ty, &Ty::Bytes, p.span)?;
                TPat::Text(text.as_slice().into(), Some(Box::new(self.pattern(rest, ty, scope, warn)?)))
            }
            PatternKind::List(items, rest) => {
                let item = match self.solver.shallow(ty) {
                    Ty::Bytes => Ty::I32,
                    _ => {
                        let item = self.solver.fresh(Kind::Any);
                        self.expect(ty, &Ty::List(Box::new(item.clone())), p.span)?;
                        item
                    }
                };
                let items = items.iter().map(|p| self.pattern(p, &item, scope, warn)).collect::<Res<_>>()?;
                let rest = match rest {
                    Some(r) => Some(Box::new(self.pattern(r, ty, scope, warn)?)),
                    None => None,
                };
                TPat::List(items, rest)
            }
            PatternKind::Case { module, name, args } => {
                let (n, data, fields) = self.case(module.as_deref(), name, p.span)?;
                self.expect(ty, &data, p.span)?;
                if fields.len() != args.len() {
                    return Err(self.fields(name, &fields, args.len(), p.span));
                }
                let args = args.iter().zip(&fields);
                TPat::Case(n, args.map(|(p, t)| self.pattern(p, t, scope, warn)).collect::<Res<_>>()?)
            }
            PatternKind::Record { module, name, fields, rest } => {
                let (id, data, tys) = self.record(module.as_deref(), name, p.span)?;
                self.expect(ty, &data, p.span)?;
                let mut parts = vec![None; tys.len()];
                for (field, span, p) in fields {
                    let i = self.place(id, field, *span)?;
                    if parts[i].is_some() {
                        return Err(Diag::error(*span, format!("`{field}` is here twice")));
                    }
                    parts[i] = Some(self.pattern(p, &tys[i], scope, warn)?);
                }
                if let Some(i) = parts.iter().position(Option::is_none)
                    && !rest
                {
                    let missing = &self.world.datas[id].names[i];
                    return Err(Diag::error(p.span, format!("the field `{missing}` is missing"))
                        .help("end with `..` to leave out the fields that you don't need"));
                }
                TPat::Case(0, parts.into_iter().map(|p| p.unwrap_or(TPat::Any)).collect())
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

    fn local(&mut self, name: &str, ty: &Ty, span: Span) -> LocalId {
        self.next_local += 1;
        self.locals.push((name.to_string(), ty.clone(), span));
        self.next_local - 1
    }

    /// A type whose fields have names: its place, and the types of the fields.
    fn record(&mut self, module: Option<&str>, name: &str, span: Span) -> Res<(usize, Ty, Vec<Ty>)> {
        let (_, ty, fields) = self.case(module, name, span)?;
        let Ty::Data(id, ..) = ty else { unreachable!() };
        if self.world.datas[id].names.is_empty() {
            return Err(Diag::error(span, format!("the fields of `{name}` have no names"))
                .help("a type with one case can give them: `type Point = Point(x : f64, y : f64)`"));
        }
        Ok((id, ty, fields))
    }

    /// The place of a field.
    fn place(&self, id: usize, field: &str, span: Span) -> Res<usize> {
        let data = &self.world.datas[id];
        if let Some(i) = data.names.iter().position(|n| n == field) {
            return Ok(i);
        }
        let d = Diag::error(span, format!("`{}` has no field `{field}`", data.name));
        Err(match closest(field, data.names.iter().map(String::as_str)) {
            Some(n) => d.help(format!("did you mean `{n}`?")),
            None if data.names.is_empty() => d.help("its fields have no names"),
            None => d.help(format!("it has {}", data.names.join(", "))),
        })
    }

    /// The type of a field, if it is known what it is a field of.
    fn field(&mut self, of: &Ty, field: &str, span: Span) -> Res<Option<Ty>> {
        match self.solver.shallow(of) {
            Ty::Var(_) => Ok(None),
            Ty::Data(id, _, args) => {
                let i = self.place(id, field, span)?;
                let data = &self.world.datas[id];
                Ok(Some(data.cases[0].1[i].with(&data.params, &args)))
            }
            t => Err(Diag::error(span, format!("this is {}, which has no fields", self.solver.describe(&t)))),
        }
    }

    /// The only type in reach that has a field with this name.
    fn guess(&mut self, field: &str, span: Span) -> Res<Ty> {
        let has = |t: &TypeDef| match t {
            TypeDef::Data(id) if self.world.datas[*id].names.iter().any(|n| n == field) => Some(*id),
            _ => None,
        };
        let mut found: Vec<usize> = self.module.types.values().filter_map(has).collect();
        if found.is_empty() {
            found = self.imports.iter().flat_map(|i| self.world.modules[i.1].types.values().filter_map(has)).collect();
            found.sort_unstable();
            found.dedup();
        }
        let [id] = found[..] else {
            let what = if found.is_empty() { "no type here has" } else { "more than one type has" };
            return Err(Diag::error(span, format!("{what} a field `{field}`"))
                .help("write down the type of the function that this is in"));
        };
        let data = &self.world.datas[id];
        let (name, n) = (data.name.clone(), data.params.len());
        Ok(Ty::Data(id, name, (0..n).map(|_| self.solver.fresh(Kind::Any)).collect()))
    }

    /// `Ball(x = 1, ..old)`
    fn build(
        &mut self,
        (module, name): (Option<&str>, &str),
        fields: &[(String, Span, Expr)],
        base: Option<&Expr>,
        span: Span,
        scope: &mut Scope,
    ) -> Res<(TKind, Ty)> {
        let (id, ty, tys) = self.record(module, name, span)?;
        let mut order = Vec::new();
        let mut values = Vec::new();
        for (field, at, value) in fields {
            let i = self.place(id, field, *at)?;
            if order.contains(&i) {
                return Err(Diag::error(*at, format!("`{field}` is here twice")));
            }
            order.push(i);
            values.push(self.expr_of(value, &tys[i], scope)?);
        }
        if base.is_none() {
            if let Some(i) = (0..tys.len()).find(|i| !order.contains(i)) {
                let missing = &self.world.datas[id].names[i];
                return Err(Diag::error(span, format!("the field `{missing}` is missing"))
                    .help("give every field, or take the others from a value with `..value` at the end"));
            }
            if order.is_sorted() {
                return Ok((TKind::Case(0, values), ty));
            }
        }
        // The values are worked out in the order in which they are written.
        let mut lines = Vec::new();
        let names: Vec<LocalId> = tys.iter().map(|t| self.local("", t, span)).collect();
        for (i, value) in order.iter().zip(values) {
            lines.push((TPat::Bind(names[*i]), value));
        }
        if let Some(base) = base {
            let base = self.expr_of(base, &ty, scope)?;
            let bind = |i| if order.contains(&i) { TPat::Any } else { TPat::Bind(names[i]) };
            lines.push((TPat::Case(0, (0..tys.len()).map(bind).collect()), base));
        }
        let parts = names.iter().zip(&tys).map(|(id, t)| TExpr { kind: TKind::Local(*id), ty: t.clone(), span });
        let result = TExpr { kind: TKind::Case(0, parts.collect()), ty: ty.clone(), span };
        Ok((TKind::Block(lines, Box::new(result)), ty))
    }

    /// A case's number, its type, and the types of its fields.
    fn case(&mut self, module: Option<&str>, name: &str, span: Span) -> Res<(usize, Ty, Vec<Ty>)> {
        let found = match module {
            Some(m) => self.find_module(m, span)?.cases.get(name),
            None => self.module.cases.get(name).or_else(|| self.world.modules.first()?.cases.get(name)),
        };
        let Some(&(id, n)) = found else {
            let d = Diag::error(span, format!("there is no case called `{name}`"));
            if let Some((m, _)) = self.imports.iter().find(|(_, i)| self.world.modules[*i].cases.contains_key(name)) {
                return Err(d.help(format!("did you mean `{m}.{name}`?")));
            }
            return Err(
                d.help("only the cases of a `type` start with a capital letter; other names start with a small one")
            );
        };
        let data = &self.world.datas[id];
        let args: Vec<Ty> = data.params.iter().map(|_| self.solver.fresh(Kind::Any)).collect();
        let fields = data.cases[n].1.iter().map(|f| f.with(&data.params, &args)).collect();
        Ok((n, Ty::Data(id, data.name.clone(), args), fields))
    }

    fn fields(&self, name: &str, fields: &[Ty], got: usize, span: Span) -> Diag {
        let d = Diag::error(span, format!("`{name}` has {}, but this has {got}", count(fields.len())));
        let show: Vec<String> = fields.iter().map(|f| self.solver.resolve(f).to_string()).collect();
        if show.is_empty() { d } else { d.help(format!("it is `{name}({})`", show.join(", "))) }
    }

    /// Works out the items and fields of what has a known type by now. With `guess`, takes the first unknown one to be a
    /// list, or the type that has such a field.
    fn settle_later(&mut self, mut guess: bool) -> bool {
        let mut any = false;
        for l in std::mem::take(&mut self.later) {
            if let Some((field, span)) = &l.field {
                if guess && matches!(self.solver.shallow(&l.of), Ty::Var(_)) {
                    guess = false;
                    match self.guess(field, *span) {
                        Ok(ty) => _ = self.solver.unify(&l.of, &ty),
                        Err(d) => {
                            self.errors.push(d);
                            continue;
                        }
                    }
                }
                match self.field(&l.of, field, *span) {
                    Ok(None) => self.later.push(l),
                    Ok(Some(ty)) => {
                        any = true;
                        if let Err(d) = self.expect(&l.item, &ty, *span) {
                            self.errors.push(d);
                        }
                    }
                    Err(d) => self.errors.push(d),
                }
                continue;
            }
            let item = match self.solver.shallow(&l.of) {
                Ty::Bytes => Ty::I32,
                Ty::List(t) => *t,
                _ if guess => {
                    guess = false;
                    self.solver.unify(&l.of, &Ty::List(Box::new(l.item.clone())));
                    l.item.clone()
                }
                _ => {
                    self.later.push(l);
                    continue;
                }
            };
            any = true;
            if !self.solver.unify(&l.item, &item) {
                let d = Diag::error(Span::default(), "the items of this have another type than is used here");
                self.errors.push(d);
            }
        }
        any
    }

    fn local_fact(&mut self, name: &str, ty: &Ty, span: Span, start: Span) {
        let ty = FnTy { params: None, result: ty.clone(), effect: false };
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
            ExprKind::Text(t) => (TKind::Text(t.as_slice().into()), Ty::Bytes),
            ExprKind::Name { module: Some(of), name } if self.is_value(of, name, scope) => {
                let at = Span::new(e.span.start, e.span.start + of.len());
                let of = self.call(None, of, at, None, at, scope)?;
                let end = Span::new(e.span.end - name.len(), e.span.end);
                self.get(of, name, end)?
            }
            ExprKind::Field(of, name, at) => {
                let of = self.expr(of, scope)?;
                self.get(of, name, *at)?
            }
            ExprKind::Record { module, name, fields, base } => {
                self.build((module.as_deref(), name), fields, base.as_deref(), e.span, scope)?
            }
            ExprKind::Name { module, name } => {
                return self.call(module.as_deref(), name, e.span, None, e.span, scope);
            }
            ExprKind::Call { module, name, name_span, args } => {
                return self.call(module.as_deref(), name, *name_span, Some(args), e.span, scope);
            }
            ExprKind::Lambda(..) => {
                return Err(Diag::error(e.span, STORED).help("pass it straight to the function that uses it"));
            }
            ExprKind::Case { module, name, args } => {
                let (n, ty, fields) = self.case(module.as_deref(), name, e.span)?;
                if fields.len() != args.len() {
                    return Err(self.fields(name, &fields, args.len(), e.span));
                }
                let args = args.iter().zip(&fields).map(|(a, t)| self.expr_of(a, t, scope)).collect::<Res<_>>()?;
                (TKind::Case(n, args), ty)
            }
            ExprKind::List(items) => {
                let item = self.solver.fresh(Kind::Any);
                let items = items.iter().map(|i| self.expr_of(i, &item, scope)).collect::<Res<_>>()?;
                (TKind::List(items), Ty::List(Box::new(item)))
            }
            ExprKind::Index(sequence, index) => {
                let want = self.solver.fresh(Kind::Sequence);
                let sequence = self.expr_of(sequence, &want, scope)?;
                let index = self.expr_of(index, &Ty::I32, scope)?;
                let item = self.solver.fresh(Kind::Any);
                self.later.push(Later { of: want, item: item.clone(), field: None });
                self.settle_later(false);
                (TKind::Index(Box::new(sequence), Box::new(index)), item)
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
                    "==" | "!=" | "<" | "<=" | ">" | ">=" => (self.solver.fresh(Kind::Any), Some(Ty::Bool)),
                    "++" => (self.solver.fresh(Kind::Sequence), None),
                    "<<" | ">>" | ">>>" | "&" | "|" | "^" => (self.solver.fresh(Kind::Whole), None),
                    _ => (self.solver.fresh(Kind::Number), None),
                };
                let l = self.expr(left, scope)?;
                let r = self.expr(right, scope)?;
                let (lt, rt) = (self.solver.describe(&l.ty), self.solver.describe(&r.ty));
                let want = self.solver.describe(&operands);
                if !self.solver.unify(&operands, &l.ty) {
                    let d = Diag::error(left.span, format!("`{op}` works on {want}, but this is {lt}"));
                    let joins = *op == "+" && matches!(self.solver.shallow(&l.ty), Ty::Bytes | Ty::List(_));
                    return Err(if joins { d.help("`++` joins bytes and lists") } else { d });
                }
                if !self.solver.unify(&operands, &r.ty) {
                    if want.starts_with('`') {
                        return Err(Diag::error(right.span, format!("`{op}` works on {want}, but this is {rt}")));
                    }
                    let d = Diag::error(*op_span, format!("the two sides of `{op}` differ: {lt} and {rt}"));
                    let number = |t: &Ty| matches!(self.solver.shallow(t), Ty::I32 | Ty::I64 | Ty::F32 | Ty::F64);
                    return Err(if number(&l.ty) && number(&r.ty) {
                        d.help("convert one side, for example with `f64(...)` or `i32(...)`")
                    } else {
                        d
                    });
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
                (TKind::Match(Box::new(value), out), result)
            }
            ExprKind::Block(bindings, result) => {
                let depth = scope.names.len();
                let mut out = Vec::new();
                for (p, v) in bindings {
                    let value = self.expr(v, scope)?;
                    let Some(p) = p else {
                        if !self.solver.unify(&Ty::unit(), &value.ty) {
                            let d = Diag::error(v.span, "this value isn't used");
                            return Err(if self.did {
                                d.help("name it with `name = ...`, or write `_ = ...` if it doesn't matter")
                            } else {
                                d.help("only the last line of a block is its value; name this one with `name = ...`")
                            });
                        }
                        out.push((TPat::Any, value));
                        continue;
                    };
                    let pattern = self.pattern(p, &value.ty, scope, true)?;
                    if refutable(&pattern, &value.ty, &self.solver, &self.world.datas) {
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
        Ok(TExpr { kind, ty, span: e.span })
    }

    /// Whether `of.name` is a field of a value, and not something of a module.
    fn is_value(&self, of: &str, name: &str, scope: &Scope) -> bool {
        let module = self.imports.iter().find(|i| i.0 == of);
        match scope.names.iter().find(|n| n.0 == of) {
            Some((_, _, ty, _)) => match self.solver.shallow(ty) {
                Ty::Data(..) => true,
                Ty::Var(_) => {
                    !name.ends_with('!') && module.is_none_or(|m| !self.world.modules[m.1].exports.contains_key(name))
                }
                _ => module.is_none(),
            },
            None => module.is_none() && self.by_name.contains_key(of),
        }
    }

    fn get(&mut self, of: TExpr, field: &str, span: Span) -> Res<(TKind, Ty)> {
        let ty = match self.field(&of.ty, field, span)? {
            Some(ty) => ty,
            None => {
                let item = self.solver.fresh(Kind::Any);
                self.later.push(Later {
                    of: of.ty.clone(),
                    item: item.clone(),
                    field: Some((field.to_string(), span)),
                });
                item
            }
        };
        let fact = FnTy { params: None, result: ty.clone(), effect: false };
        self.facts.push(Name { span, name: field.to_string(), ty: fact, of: Origin::Field });
        Ok((TKind::Field(Box::new(of), field.to_string()), ty))
    }

    fn meaning(&mut self, module: Option<&str>, name: &str, span: Span, call: bool, scope: &Scope) -> Res<Meaning> {
        if let Some(m) = module {
            if scope.names.iter().any(|n| n.0 == m) && !self.imports.iter().any(|i| i.0 == m) {
                return Err(Diag::error(span, format!("`{m}` is a value, and values don't have functions"))
                    .help(format!("call a function with it: `{name}({m}, ...)`")));
            }
            let found = self.find_module(m, span)?;
            if let Some(&id) = found.exports.get(name) {
                let ty = self.world.fns[id].ty.clone();
                let of = Origin::Module(m.to_string());
                self.facts.push(Name { span, name: name.to_string(), ty: ty.clone(), of });
                return Ok(Meaning::Function(id, ty));
            }
            let d = Diag::error(span, format!("the module `{m}` has no `{name}`"));
            return Err(match closest(name, found.exports.keys().map(String::as_str)) {
                Some(n) => d.help(format!("did you mean `{m}.{n}`?")),
                None if found.file.ends_with(".wasm") => {
                    d.help("a `.wasm` file only offers pure functions on numbers and bools; import the `.muru` file for the rest")
                }
                None => d,
            });
        }
        let local = scope.names.iter().find(|(n, ..)| n == name).cloned();
        // `f(x)` can't mean a number called `f`, when there is also a function.
        let callable = |c: &Self, ty: &Ty| matches!(c.solver.shallow(ty), Ty::Fn(_) | Ty::Var(_));
        if let Some((_, id, ty, start)) = &local
            && (!call || callable(self, ty))
        {
            self.used.insert(*id);
            self.local_fact(name, ty, span, *start);
            return Ok(Meaning::Local(*id, ty.clone()));
        }
        if let Some(&i) = self.by_name.get(name) {
            self.calls.insert(i);
            let ty = self.fns[i].clone();
            let of = Origin::Function(self.starts[i]);
            self.facts.push(Name { span, name: name.to_string(), ty: ty.clone(), of });
            return Ok(Meaning::Function(self.base + i, ty));
        }
        if let Some(b) = BUILTINS.iter().find(|b| b.0 == name) {
            return Ok(Meaning::Builtin(b));
        }
        // The libraries may use the functions that manage memory.
        if self.module.file.starts_with("std/")
            && let Some(&id) = self.world.modules.first().and_then(|m| m.exports.get(name))
        {
            return Ok(Meaning::Function(id, self.world.fns[id].ty.clone()));
        }
        if local.is_some() {
            return Err(Diag::error(span, format!("`{name}` is a value, not a function")));
        }
        let d = Diag::error(span, format!("there is nothing called `{name}` here"));
        if self.imports.iter().any(|m| m.0 == name) {
            return Err(d.help(format!("use one of the module's functions, as in `{name}.example(...)`")));
        }
        if let Some(m) = self.imports.iter().find(|m| self.world.modules[m.1].exports.contains_key(name)) {
            return Err(d.help(format!("did you mean `{}.{name}`?", m.0)));
        }
        let names = self.by_name.keys().copied().chain(scope.names.iter().map(|(n, ..)| n.as_str()));
        Err(match closest(name, names.chain(BUILTINS.iter().map(|b| b.0))) {
            Some(n) => d.help(format!("did you mean `{n}`?")),
            None => d,
        })
    }

    /// Chooses new types for a function's type parameters.
    fn instance(&mut self, ty: &FnTy) -> (Vec<Ty>, FnTy) {
        let names = ty.generics();
        let types: Vec<Ty> = names.iter().map(|_| self.solver.fresh(Kind::Any)).collect();
        let ty = ty.map(&mut |t| t.with(&names, &types));
        (types, ty)
    }

    fn effect(&mut self, name: &str, span: Span) -> Res<()> {
        self.did = true;
        if self.may {
            return Ok(());
        }
        Err(Diag::error(span, format!("`{name}` does something, so a pure function can't use it"))
            .help("only functions whose names end in `!` can use others like that, as in `main! = ...`"))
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
        match self.meaning(module, name, span, args.is_some(), scope)? {
            Meaning::Local(id, ty) => {
                let Some(args) = args else { return Ok(TExpr { kind: TKind::Local(id), ty, span }) };
                let ty = match self.solver.shallow(&ty) {
                    Ty::Fn(f) => *f,
                    // Nothing is known about it yet, except that it is called here.
                    _ => {
                        let params = Some(args.iter().map(|_| self.solver.fresh(Kind::Any)).collect());
                        let f = FnTy { params, result: self.solver.fresh(Kind::Any), effect: name.ends_with('!') };
                        self.solver.unify(&ty, &Ty::Fn(Box::new(f.clone())));
                        f
                    }
                };
                if ty.effect {
                    self.effect(name, span)?;
                }
                let args = self.args(&shown, ty.params.as_deref().unwrap_or(&[]), args, whole, scope)?;
                Ok(TExpr { kind: TKind::CallLocal(id, args), ty: ty.result, span: whole })
            }
            Meaning::Builtin(b) => self.builtin(b, span, args, whole, scope),
            Meaning::Function(id, ty) => {
                let (types, ty) = self.instance(&ty);
                let params = match (&ty.params, args) {
                    (None, None) => &vec![],
                    (None, Some(_)) => {
                        let what = if ty.effect { "takes nothing" } else { "is a constant" };
                        return Err(Diag::error(whole, format!("`{shown}` {what}"))
                            .help(format!("use it without parentheses: `{shown}`")));
                    }
                    (Some(p), None) => {
                        return Err(Diag::error(span, format!("`{shown}` is a function, and needs its arguments"))
                            .help(format!("it takes {}", count(p.len()))));
                    }
                    (Some(p), Some(_)) => p,
                };
                if ty.effect {
                    self.effect(&shown, span)?;
                }
                let args = self.args(&shown, params, args.unwrap_or(&[]), whole, scope)?;
                Ok(TExpr { kind: TKind::Call(id, types, args), ty: ty.result, span: whole })
            }
        }
    }

    fn args(&mut self, name: &str, params: &[Ty], args: &[Expr], span: Span, scope: &mut Scope) -> Res<Vec<TExpr>> {
        if params.len() != args.len() {
            return Err(Diag::error(
                span,
                format!("`{name}` takes {}, but this call has {}", count(params.len()), args.len()),
            ));
        }
        // Functions are read last, when the other arguments have settled the types of their parameters.
        let mut out: Vec<Option<TExpr>> = args.iter().map(|_| None).collect();
        for lambdas in [false, true] {
            for (i, (a, p)) in args.iter().zip(params).enumerate() {
                if matches!(a.kind, ExprKind::Lambda(..)) == lambdas {
                    out[i] = Some(self.argument(a, p, scope)?);
                }
            }
        }
        Ok(out.into_iter().map(Option::unwrap).collect())
    }

    /// An argument may also be a function.
    fn argument(&mut self, e: &Expr, want: &Ty, scope: &mut Scope) -> Res<TExpr> {
        match (&e.kind, self.solver.shallow(want)) {
            (ExprKind::Lambda(params, body), wanted) => {
                let ty = match wanted {
                    Ty::Fn(f) => *f,
                    Ty::Var(_) => FnTy {
                        params: Some(params.iter().map(|_| self.solver.fresh(Kind::Any)).collect()),
                        result: self.solver.fresh(Kind::Any),
                        effect: false,
                    },
                    t => {
                        return Err(Diag::error(
                            e.span,
                            format!("this should be {}, not a function", self.solver.describe(&t)),
                        ));
                    }
                };
                let tys = ty.params.clone().unwrap_or_default();
                if tys.len() != params.len() {
                    let message = format!("this function gets {}, but takes {}", count(tys.len()), params.len());
                    return Err(Diag::error(e.span, message));
                }
                let depth = scope.names.len();
                let outer = (std::mem::replace(&mut self.may, ty.effect), self.did);
                let mut patterns = Vec::new();
                for (p, t) in params.iter().zip(&tys) {
                    let pattern = self.pattern(p, t, scope, true)?;
                    if refutable(&pattern, t, &self.solver, &self.world.datas) {
                        return Err(Diag::error(p.span, "this has to match every value")
                            .help("use a name here, and `match` in the function"));
                    }
                    patterns.push(pattern);
                }
                let body = self.expr_of(body, &ty.result, scope)?;
                (self.may, self.did) = outer;
                scope.names.truncate(depth);
                let case = TCase { patterns, guard: None, body, span: e.span };
                let whole = Ty::Fn(Box::new(ty.clone()));
                self.expect(want, &whole, e.span)?;
                Ok(TExpr { kind: TKind::Lambda(Rc::new(Lambda { case, ty })), ty: whole, span: e.span })
            }
            (ExprKind::Name { module, name }, Ty::Fn(_)) => {
                let (kind, ty) = match self.meaning(module.as_deref(), name, e.span, true, scope)? {
                    Meaning::Local(id, ty) => (TKind::Local(id), ty),
                    Meaning::Function(id, ty) => {
                        let (types, ty) = self.instance(&ty);
                        let params = Some(ty.params.clone().unwrap_or_default());
                        (TKind::Function(id, types), Ty::Fn(Box::new(FnTy { params, ..ty })))
                    }
                    Meaning::Builtin(b) => {
                        let names = ["x", "y", "z"][..b.1].join(", ");
                        let left = if b.1 == 1 { names.clone() } else { format!("({names})") };
                        return Err(Diag::error(e.span, format!("the built-in `{name}` can't be passed itself"))
                            .help(format!("write `{left} => {name}({names})`")));
                    }
                };
                self.expect(want, &ty, e.span)?;
                Ok(TExpr { kind, ty, span: e.span })
            }
            _ => self.expr_of(e, want, scope),
        }
    }

    fn builtin(
        &mut self,
        b: &'static (&'static str, usize, Kind),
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
        let params = match name {
            "slice" => vec![ty.clone(), Ty::I32, Ty::I32],
            "byte" => vec![Ty::I32],
            _ => vec![ty.clone(); arity],
        };
        let args = self.args(name, &params, args, whole, scope)?;
        let result = match name {
            "to_bits" => Ty::I64,
            "from_bits" => Ty::F64,
            "len" => Ty::I32,
            "byte" => Ty::Bytes,
            n if CONVERSIONS.contains(&n) => Ty::from_name(n).unwrap(),
            _ => ty,
        };
        let ty = FnTy { params: Some(params), result: result.clone(), effect: false };
        self.facts.push(Name { span, name: name.to_string(), ty, of: Origin::Builtin });
        Ok(TExpr { kind: TKind::Builtin(name, args), ty: result, span: whole })
    }

    /// Only a type that nothing decided or cares about can still be unknown here, so any will do.
    fn known(&self, ty: &Ty) -> Ty {
        match self.solver.finish(ty) {
            Some(t) => t,
            None => match self.solver.shallow(ty) {
                Ty::Var(_) => Ty::I32,
                t => t.map(&mut |p| self.known(p)),
            },
        }
    }

    fn finish_case(&mut self, case: &mut TCase) {
        case.patterns.iter_mut().for_each(|p| self.finish_pattern(p));
        if let Some(g) = &mut case.guard {
            self.finish_expr(g, false);
        }
        self.finish_expr(&mut case.body, false);
    }

    /// Gives each field of a record a name of its own, so that it is kept, changed and dropped by itself.
    fn finish_pattern(&mut self, p: &mut TPat) {
        match p {
            TPat::Bind(id) => {
                if let Some(ids) = self.split_name(*id) {
                    *p = TPat::Case(0, ids.into_iter().map(TPat::Bind).collect());
                    self.finish_pattern(p);
                }
            }
            TPat::Number(_, ty) => *ty = self.solver.finish(ty).unwrap(),
            TPat::Tuple(parts) | TPat::Or(parts) | TPat::Case(_, parts) | TPat::List(parts, _) => {
                parts.iter_mut().for_each(|p| self.finish_pattern(p))
            }
            _ => {}
        }
    }

    fn split_name(&mut self, id: LocalId) -> Option<Vec<LocalId>> {
        let (name, ty, span) = self.locals[id].clone();
        let Ty::Data(data, _, args) = self.known(&ty) else { return None };
        let data = &self.world.datas[data];
        if data.names.is_empty() || data.recursive {
            return None;
        }
        let tys: Vec<Ty> = data.cases[0].1.iter().map(|t| t.with(&data.params, &args)).collect();
        let ids: Vec<LocalId> = tys.iter().map(|t| self.local(&name, t, span)).collect();
        self.split.insert(id, ids.clone());
        Some(ids)
    }

    /// Takes the fields of a record apart, now that the types are known.
    fn finish_record(&mut self, e: &mut TExpr) {
        match &mut e.kind {
            TKind::Local(id) => {
                let Some(ids) = self.split.get(id).cloned() else { return };
                let mut part = |id: LocalId| {
                    let ty = self.known(&self.locals[id].1);
                    let mut part = TExpr { kind: TKind::Local(id), ty, span: e.span };
                    self.finish_record(&mut part);
                    part
                };
                e.kind = TKind::Case(0, ids.into_iter().map(&mut part).collect());
            }
            TKind::Field(of, name) => {
                let Ty::Data(data, ..) = of.ty else { unreachable!() };
                let i = self.world.datas[data].names.iter().position(|n| n == name).unwrap();
                if let TKind::Case(_, parts) = &mut of.kind
                    && parts.iter().all(only_names)
                {
                    *e = parts.swap_remove(i);
                    return;
                }
                let id = self.local("", &e.ty, e.span);
                let mut parts = vec![TPat::Any; self.world.datas[data].names.len()];
                parts[i] = TPat::Bind(id);
                let mut pattern = TPat::Case(0, parts);
                self.finish_pattern(&mut pattern);
                let mut result = TExpr { kind: TKind::Local(id), ty: e.ty.clone(), span: e.span };
                self.finish_record(&mut result);
                let of = std::mem::replace(&mut **of, result.clone());
                e.kind = TKind::Block(vec![(pattern, of)], Box::new(result));
            }
            TKind::Block(lines, _) => {
                // `Ball(x = 1, ..old)` only uses the other fields of `old`.
                for (pattern, value) in std::mem::take(lines) {
                    match (pattern, value) {
                        (TPat::Case(0, ps), TExpr { kind: TKind::Case(0, parts), .. })
                            if parts.iter().all(only_names) =>
                        {
                            let used = ps.into_iter().zip(parts).filter(|(p, _)| !matches!(p, TPat::Any));
                            lines.extend(used);
                        }
                        line => lines.push(line),
                    }
                }
            }
            _ => {}
        }
    }

    /// `argument` says whether this may be a function.
    fn finish_expr(&mut self, e: &mut TExpr, argument: bool) {
        e.ty = self.known(&e.ty);
        let stored = |t: &Ty| t.any(&|t| matches!(t, Ty::Fn(_)));
        if stored(&e.ty) && !argument {
            self.errors.push(Diag::error(e.span, STORED));
            return;
        }
        match &mut e.kind {
            TKind::Match(_, cases) => cases.iter_mut().for_each(|c| self.finish_case(c)),
            TKind::Block(bindings, _) => {
                bindings.iter_mut().for_each(|(p, _)| self.finish_pattern(p));
            }
            TKind::Lambda(l) => {
                let l = Rc::make_mut(l);
                l.ty = l.ty.map(&mut |t| self.known(t));
                self.finish_case(&mut l.case);
            }
            TKind::Call(_, types, _) | TKind::Function(_, types) => {
                types.iter_mut().for_each(|t| *t = self.known(t));
                if types.iter().any(stored) {
                    self.errors.push(Diag::error(e.span, STORED));
                }
            }
            _ => {}
        }
        let call = matches!(e.kind, TKind::Call(..) | TKind::CallLocal(..));
        e.each_child(&mut |c| self.finish_expr(c, call));
        self.finish_record(e);
    }
}

/// Whether an expression is a name, or a record of names.
fn only_names(e: &TExpr) -> bool {
    match &e.kind {
        TKind::Local(_) => true,
        TKind::Case(_, parts) => parts.iter().all(only_names),
        _ => false,
    }
}

fn refutable(p: &TPat, ty: &Ty, solver: &Solver, datas: &[Data]) -> bool {
    match p {
        TPat::Any | TPat::Bind(_) => false,
        TPat::List(items, rest) => !items.is_empty() || rest.is_none(),
        TPat::Tuple(parts) => match solver.shallow(ty) {
            Ty::Tuple(tys) => parts.iter().zip(&tys).any(|(p, t)| refutable(p, t, solver, datas)),
            _ => true,
        },
        TPat::Case(n, parts) => match solver.shallow(ty) {
            Ty::Data(id, _, args) if datas[id].cases.len() == 1 => {
                let data = &datas[id];
                let tys = data.cases[*n].1.iter().map(|f| f.with(&data.params, &args));
                parts.iter().zip(tys).any(|(p, t)| refutable(p, &t, solver, datas))
            }
            _ => true,
        },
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
