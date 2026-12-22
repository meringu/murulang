//! The typed tree to the optimiser's expressions. Generic functions, and functions that take functions, get a copy for
//! each use. Values in memory are counted here: whoever has a value owns one count, and gives it away by passing the
//! value on. A value that is needed again later is counted once more, and one that isn't needed is dropped.

use crate::ast::Number;
use crate::check::{DefId, Lambda, LocalId, Source, TCase, TExpr, TKind, TPat, World};
use crate::diag::{Diag, Span};
use crate::ir::*;
use crate::link;
use crate::types::{FnTy, Ty};
use crate::wasm::{ValTy, mem, op};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Addresses below this one aren't blocks: they hold the lists of free blocks, and a little space for calls to the
/// host. The program's constants come next.
const DATA: i32 = 192;
const SCRATCH: i32 = 128;
/// Where the items of a block start. Before them are the count, the size class, and how many bytes are used.
const ITEMS: i32 = 12;
/// Copies of functions, before giving up.
const MAX_COPIES: usize = 5000;
/// A module whose functions are instructions. Only the libraries that come with Murulang can use it.
pub const INTERNAL: &str = "murulang";

/// A function known while compiling. What a lambda captures from around it is passed along as a value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum FnVal {
    Def(DefId, Vec<Ty>),
    Lambda { id: usize, names: Vec<u8>, types: Vec<Ty>, captures: Vec<(LocalId, Ty, Option<FnVal>)> },
}

impl FnVal {
    /// The types of what it captured.
    fn captured(&self) -> Ty {
        Ty::Tuple(match self {
            FnVal::Def(..) => vec![],
            FnVal::Lambda { captures, .. } => captures.iter().map(|c| c.1.clone()).collect(),
        })
    }

    fn depth(&self) -> usize {
        match self {
            FnVal::Def(..) => 1,
            FnVal::Lambda { captures, .. } => {
                1 + captures.iter().filter_map(|c| c.2.as_ref()).map(FnVal::depth).max().unwrap_or(0)
            }
        }
    }
}

/// What a function was made from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    /// A function, and the functions it is given.
    Copy(FnVal, Vec<FnVal>),
    Drop(Ty),
    DropEach(Ty),
    Dup(Ty),
    DupEach(Ty),
    Equal(Ty),
    EqualEach(Ty),
    Compare(Ty),
    CompareEach(Ty),
    /// Makes place at the end of a list whose items are in memory themselves.
    Extend(Ty),
}

/// How the cases of a type share the same values.
struct Layout {
    /// Whether values live in memory, and only their address is passed around.
    boxed: bool,
    tagged: bool,
    slots: Vec<ValTy>,
    /// For each case and field, the slots it uses.
    cases: Vec<Vec<Vec<usize>>>,
    fields: Vec<Vec<Ty>>,
}

type Set = HashSet<LocalId>;

pub struct Lowered {
    pub funcs: Vec<Func>,
    /// The constants, from address `DATA`.
    pub data: Vec<u8>,
    pub data_start: i32,
}

/// Whether a value is text, or a tuple with some. The host can read that from memory.
fn text(t: &Ty) -> bool {
    match t {
        Ty::Tuple(parts) => parts.iter().all(text),
        t => *t == Ty::Bytes || crate::load::plain(t),
    }
}

/// An error, with the place in the main file that led to it.
pub fn lower(world: &World, root: usize) -> Result<Lowered, Diag> {
    let mut b = Builder::new(world, root);
    for (id, f) in world.fns.iter().enumerate().filter(|(_, f)| f.module == root && f.exported) {
        if f.name == "main!" {
            b.start(id);
        } else if f.ty.generics().is_empty()
            && f.ty.params.iter().flatten().all(|t| !matches!(t, Ty::Fn(_)) && !b.managed(t))
            && (!b.managed(&f.ty.result) || text(&f.ty.result))
        {
            let id = b.copy(FnVal::Def(id, vec![]), vec![], Span::default());
            b.funcs[id].export = Some(f.name.trim_end_matches('!').to_string());
        }
    }
    while let Some(job) = b.todo.pop() {
        if b.error.is_some() {
            break;
        }
        b.run(job);
    }
    match b.error {
        Some(e) => Err(e),
        None => Ok(Lowered { funcs: b.funcs, data: b.data, data_start: DATA }),
    }
}

/// The values that carry a type, without the number of the case.
pub fn slots(world: &World, ty: &Ty) -> Vec<ValTy> {
    let b = Builder::new(world, 0);
    match ty {
        Ty::Data(id, ..) if !world.datas[*id].recursive => b.layout(ty).slots.clone(),
        ty => b.flatten(ty),
    }
}

struct Job {
    key: Key,
    id: FnId,
    /// The place in the main file that led to it.
    span: Span,
}

struct Builder<'a> {
    world: &'a World,
    funcs: Vec<Func>,
    made: HashMap<Key, FnId>,
    todo: Vec<Job>,
    lambdas: HashMap<usize, (&'a Lambda, usize)>,
    placed: Vec<Vec<Option<FnId>>>,
    data: Vec<u8>,
    layouts: RefCell<HashMap<Ty, Rc<Layout>>>,
    /// The names that occur in each expression.
    mentions: HashMap<*const TExpr, Rc<Set>>,
    error: Option<Diag>,
    root: usize,
}

fn blank(name: String, params: Vec<ValTy>, results: Vec<ValTy>) -> Func {
    let body = Body::Ir(E::Multi(vec![]));
    Func { name, params: params.len(), locals: params, results, body, export: None }
}

fn size(ty: ValTy) -> i32 {
    match ty {
        ValTy::I32 | ValTy::F32 => 4,
        ValTy::I64 | ValTy::F64 => 8,
    }
}

fn sizes(tys: &[ValTy]) -> i32 {
    tys.iter().map(|t| size(*t)).sum()
}

/// Reads values that are stored one after the other.
fn load(tys: &[ValTy], at: &E, mut offset: i32) -> Vec<E> {
    tys.iter()
        .map(|t| {
            offset += size(*t);
            E::Mem(mem::load(*t), (offset - size(*t)) as u32, vec![at.clone()])
        })
        .collect()
}

fn store(tys: &[ValTy], at: &E, mut offset: i32, values: Vec<E>) -> Vec<E> {
    tys.iter()
        .zip(values)
        .map(|(t, v)| {
            offset += size(*t);
            E::Mem(mem::store(*t), (offset - size(*t)) as u32, vec![at.clone(), v])
        })
        .collect()
}

fn word(at: E, offset: u32) -> E {
    E::Mem(mem::load(ValTy::I32), offset, vec![at])
}

fn is_block(p: E) -> E {
    op2(op::binary(">=", ValTy::I32), p, i32_(DATA))
}

fn nothing() -> E {
    E::Multi(vec![])
}

impl<'a> Builder<'a> {
    fn new(world: &'a World, root: usize) -> Self {
        Builder {
            world,
            funcs: Vec::new(),
            made: HashMap::new(),
            todo: Vec::new(),
            lambdas: HashMap::new(),
            placed: world.linked.iter().map(|m| vec![None; m.funcs.len()]).collect(),
            data: Vec::new(),
            layouts: RefCell::new(HashMap::new()),
            mentions: HashMap::new(),
            error: None,
            root,
        }
    }

    fn fail(&mut self, span: Span, message: String, help: &str) {
        self.error.get_or_insert(Diag::error(span, message).help(help));
    }

    fn layout(&self, ty: &Ty) -> Rc<Layout> {
        if let Some(l) = self.layouts.borrow().get(ty) {
            return l.clone();
        }
        let Ty::Data(id, _, args) = ty else { unreachable!() };
        let data = &self.world.datas[*id];
        let fields: Vec<Vec<Ty>> =
            data.cases.iter().map(|c| c.1.iter().map(|f| f.with(&data.params, args)).collect()).collect();
        let mut slots: Vec<ValTy> = Vec::new();
        let mut cases = Vec::new();
        for case in &fields {
            let mut taken = vec![false; slots.len()];
            let mut places = Vec::new();
            for f in case {
                let mut place = Vec::new();
                for t in self.flatten(f) {
                    let free = (0..slots.len()).find(|&i| slots[i] == t && !taken[i]);
                    let i = free.unwrap_or_else(|| {
                        slots.push(t);
                        taken.push(false);
                        slots.len() - 1
                    });
                    taken[i] = true;
                    place.push(i);
                }
                places.push(place);
            }
            cases.push(places);
        }
        let layout = Rc::new(Layout { boxed: data.recursive, tagged: cases.len() > 1, slots, cases, fields });
        self.layouts.borrow_mut().insert(ty.clone(), layout.clone());
        layout
    }

    /// A type as the WebAssembly values that carry it.
    fn flatten(&self, ty: &Ty) -> Vec<ValTy> {
        match ty {
            // Where the block is (0 for a constant), where the first item is, and how many there are.
            Ty::Bytes | Ty::List(_) => vec![ValTy::I32; 3],
            Ty::Tuple(parts) => parts.iter().flat_map(|p| self.flatten(p)).collect(),
            Ty::Data(id, ..) if self.world.datas[*id].recursive => vec![ValTy::I32],
            Ty::Data(..) => {
                let l = self.layout(ty);
                l.tagged.then_some(ValTy::I32).into_iter().chain(l.slots.iter().copied()).collect()
            }
            ty => flatten(ty),
        }
    }

    /// Whether values of the type may hold blocks of memory.
    fn managed(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Bytes | Ty::List(_) => true,
            Ty::Tuple(parts) => parts.iter().any(|p| self.managed(p)),
            Ty::Data(id, ..) => {
                self.world.datas[*id].recursive || self.layout(ty).fields.iter().flatten().any(|f| self.managed(f))
            }
            _ => false,
        }
    }

    /// The type of the items, or None for single bytes.
    fn item(ty: &Ty) -> Option<Ty> {
        match ty {
            Ty::List(t) => Some((**t).clone()),
            _ => None,
        }
    }

    fn item_size(&self, ty: &Ty) -> i32 {
        Self::item(ty).map_or(1, |t| sizes(&self.flatten(&t)))
    }

    fn load_item(&self, sequence: &Ty, at: &E, n: i32) -> Vec<E> {
        match Self::item(sequence) {
            None => vec![E::Mem(mem::LOAD_BYTE, n as u32, vec![at.clone()])],
            Some(t) => {
                let tys = self.flatten(&t);
                load(&tys, at, n * sizes(&tys))
            }
        }
    }

    fn store_item(&self, sequence: &Ty, at: &E, n: i32, values: Vec<E>) -> Vec<E> {
        match Self::item(sequence) {
            None => values.into_iter().map(|v| E::Mem(mem::STORE_BYTE, n as u32, vec![at.clone(), v])).collect(),
            Some(t) => {
                let tys = self.flatten(&t);
                store(&tys, at, n * sizes(&tys), values)
            }
        }
    }

    /// The address of a constant.
    fn constant(&mut self, bytes: &[u8]) -> i32 {
        if bytes.is_empty() {
            return 0;
        }
        let found =
            if self.data.len() < 100_000 { self.data.windows(bytes.len()).position(|w| w == bytes) } else { None };
        let at = found.unwrap_or_else(|| {
            self.data.extend_from_slice(bytes);
            self.data.len() - bytes.len()
        });
        DATA + at as i32
    }

    /// One of the functions in `prelude.muru` that manage memory.
    fn runtime(&mut self, name: &str, args: Vec<E>) -> E {
        let id = self.world.modules[0].exports[name];
        E::Call(self.copy(FnVal::Def(id, vec![]), vec![], Span::default()), args)
    }

    fn fn_ty(&self, f: &FnVal) -> FnTy {
        match f {
            FnVal::Def(id, types) => {
                let ty = &self.world.fns[*id].ty;
                let names = ty.generics();
                ty.map(&mut |t| t.with(&names, types))
            }
            FnVal::Lambda { id, names, types, .. } => self.lambdas[id].0.ty.map(&mut |t| t.with(names, types)),
        }
    }

    /// The compiled function for `f` when it is given the functions `given`.
    fn copy(&mut self, f: FnVal, given: Vec<FnVal>, span: Span) -> FnId {
        let key = Key::Copy(f.clone(), given.clone());
        if let Some(&id) = self.made.get(&key) {
            return id;
        }
        let ty = self.fn_ty(&f);
        let mut given = given.iter();
        let mut params = self.flatten(&f.captured());
        for p in ty.params.iter().flatten() {
            let p = if matches!(p, Ty::Fn(_)) { given.next().unwrap().captured() } else { p.clone() };
            params.extend(self.flatten(&p));
        }
        let results = self.flatten(&ty.result);
        let name = match &f {
            FnVal::Def(id, _) => {
                let def = &self.world.fns[*id];
                if let Source::Linked { module, name } = &def.source {
                    let (m, placed) = (&self.world.linked[*module], &mut self.placed[*module]);
                    let file = &self.world.modules[def.module].file;
                    let id = link::link(m, file, name, placed, &mut self.funcs).expect("the checker found this export");
                    self.made.insert(key, id);
                    return id;
                }
                if let Source::Host { module, field } = &def.source {
                    let mut params = Vec::new();
                    // Only what is declared as text goes as an address and a length. A value of any type goes whole.
                    let declared = def.ty.params.iter().flatten();
                    for (p, d) in ty.params.iter().flatten().zip(declared) {
                        match p {
                            Ty::Bytes if *d == Ty::Bytes => params.extend([ValTy::I32; 2]),
                            Ty::Fn(_) => params.push(ValTy::I32),
                            p => params.extend(self.flatten(p)),
                        }
                    }
                    let mut func = blank(def.name.clone(), params, results);
                    func.body = Body::Host { module: module.clone(), field: field.clone(), pure: !ty.effect };
                    self.funcs.push(func);
                    self.made.insert(key, self.funcs.len() - 1);
                    return self.funcs.len() - 1;
                }
                def.name.clone()
            }
            FnVal::Lambda { .. } => "lambda".into(),
        };
        if f.depth() > 40 {
            self.fail(span, "this keeps making new functions out of functions, without end".into(), DEEP);
        }
        self.make(key, name, params, results, span)
    }

    fn make(&mut self, key: Key, name: String, params: Vec<ValTy>, results: Vec<ValTy>, span: Span) -> FnId {
        if let Some(&id) = self.made.get(&key) {
            return id;
        }
        let id = self.funcs.len();
        if id > MAX_COPIES {
            self.fail(span, format!("`{name}` needs a new copy for each new type, without end"), DEEP);
        }
        self.funcs.push(blank(name, params, results));
        self.made.insert(key.clone(), id);
        self.todo.push(Job { key, id, span });
        id
    }

    /// The function the host starts a command with.
    fn start(&mut self, main: DefId) {
        let ty = self.world.fns[main].ty.clone();
        let id = self.copy(FnVal::Def(main, vec![]), vec![], Span::default());
        if ty.params.is_none() && ty.result == Ty::unit() {
            self.funcs[id].export = Some("_start".into());
            return;
        }
        let process = self.world.modules.iter().find(|m| m.file == "std/process").expect("loaded with a `main!`");
        let (args, exit) = (process.exports["args!"], process.exports["exit!"]);
        let mut func = blank("start".into(), vec![], vec![]);
        let given = if ty.params.is_some() {
            vec![E::Call(self.copy(FnVal::Def(args, vec![]), vec![], Span::default()), vec![])]
        } else {
            vec![]
        };
        let call = E::Call(id, given);
        func.body = Body::Ir(if ty.result == Ty::I32 {
            let code = func.local(ValTy::I32);
            let exit = self.copy(FnVal::Def(exit, vec![]), vec![], Span::default());
            let failed = op2(0x47, E::Local(code), i32_(0));
            let_(vec![code], call, if_(failed, E::Call(exit, vec![E::Local(code)]), nothing()))
        } else {
            call
        });
        func.export = Some("_start".into());
        self.funcs.push(func);
    }

    fn run(&mut self, job: Job) {
        let mut func = self.funcs[job.id].clone();
        let mut l = Lower {
            func: &mut func,
            names: HashMap::new(),
            owned: HashMap::new(),
            statics: HashMap::new(),
            letters: vec![],
            types: vec![],
            span: job.span,
            module: self.root,
            b: self,
        };
        let body = match job.key {
            Key::Copy(f, given) => l.body(f, given),
            Key::Drop(t) => l.drop_body(&t),
            Key::Dup(t) => l.dup_body(&t),
            Key::DropEach(t) => l.each_body(&t, Key::DropEach(t.clone())),
            Key::DupEach(t) => l.each_body(&t, Key::DupEach(t.clone())),
            Key::Equal(t) => l.equal_body(&t),
            Key::EqualEach(t) => l.equal_each_body(&t),
            Key::Compare(t) => l.compare_body(&t),
            Key::CompareEach(t) => l.compare_each_body(&t),
            Key::Extend(t) => l.extend_body(&t),
        };
        func.body = Body::Ir(body);
        self.funcs[job.id] = func;
    }

    /// The names that occur in an expression.
    fn mentioned(&mut self, e: &TExpr) -> Rc<Set> {
        if let Some(s) = self.mentions.get(&(e as *const _)) {
            return s.clone();
        }
        let mut out = Set::new();
        if let TKind::Local(id) | TKind::CallLocal(id, _) = &e.kind {
            out.insert(*id);
        }
        for c in children(e) {
            out.extend(self.mentioned(c).iter());
        }
        let out = Rc::new(out);
        self.mentions.insert(e, out.clone());
        out
    }
}

const DEEP: &str = "a function that calls itself has to do so with the same kinds of arguments";

/// Every expression directly inside this one.
fn children(e: &TExpr) -> Vec<&TExpr> {
    match &e.kind {
        TKind::Number(_) | TKind::Bool(_) | TKind::Text(_) | TKind::Local(_) | TKind::Function(..) => vec![],
        TKind::Lambda(l) => l.case.guard.iter().chain([&l.case.body]).collect(),
        TKind::Call(_, _, v)
        | TKind::CallLocal(_, v)
        | TKind::Builtin(_, v)
        | TKind::Tuple(v)
        | TKind::List(v)
        | TKind::Case(_, v) => v.iter().collect(),
        TKind::Negate(a) | TKind::Not(a) | TKind::Field(a, _) => vec![a],
        TKind::Binary(_, a, b) | TKind::Index(a, b) => vec![a, b],
        TKind::If(a, b, c) => vec![a, b, c],
        TKind::Match(v, cases) => {
            let cases = cases.iter().flat_map(|c| c.guard.iter().chain([&c.body]));
            std::iter::once(&**v).chain(cases).collect()
        }
        TKind::Block(lines, result) => lines.iter().map(|l| &l.1).chain([&**result]).collect(),
    }
}

/// Who a value belongs to when a pattern takes it apart.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// To the pattern: what it doesn't name is dropped.
    Owned,
    /// To something else: what it names is counted.
    Borrowed,
    /// To something else, and the names are only looked at.
    Peek,
}

/// A pattern for each matched value, and what follows.
struct Arm<'a> {
    patterns: Vec<TPat>,
    guard: Option<&'a TExpr>,
    body: &'a TExpr,
}

struct Lower<'b, 'a> {
    b: &'b mut Builder<'a>,
    func: &'b mut Func,
    /// Where each source-level name lives.
    names: HashMap<LocalId, Vec<Local>>,
    /// The types of the names whose values hold memory.
    owned: HashMap<LocalId, Ty>,
    /// The names that are functions.
    statics: HashMap<LocalId, FnVal>,
    /// The function's type parameters, and what they are in this copy.
    letters: Vec<u8>,
    types: Vec<Ty>,
    span: Span,
    module: usize,
}

impl<'a> Lower<'_, 'a> {
    fn ty(&self, t: &Ty) -> Ty {
        t.with(&self.letters, &self.types)
    }

    fn val(&self, t: &Ty) -> ValTy {
        self.b.flatten(&self.ty(t))[0]
    }

    /// Errors point into the main file, at what led here.
    fn at(&self, e: &TExpr) -> Span {
        if self.module == self.b.root { e.span } else { self.span }
    }

    fn body(&mut self, f: FnVal, given: Vec<FnVal>) -> E {
        let ty = self.b.fn_ty(&f);
        let mut patterns = Vec::new();
        let mut tys = Vec::new();
        let cases: &'a [TCase] = match f {
            FnVal::Def(id, types) => {
                let def = &self.b.world.fns[id];
                self.letters = def.ty.generics();
                self.types = types;
                self.module = def.module;
                let Source::Cases(cases) = &def.source else { unreachable!() };
                cases
            }
            FnVal::Lambda { id, names, types, captures } => {
                let (lambda, module) = self.b.lambdas[&id];
                self.letters = names;
                self.types = types;
                self.module = module;
                for (id, ty, function) in captures {
                    if let Some(f) = function {
                        self.statics.insert(id, f);
                    }
                    patterns.push(TPat::Bind(id));
                    tys.push(ty);
                }
                std::slice::from_ref(&lambda.case)
            }
        };
        let captured = patterns.len();
        let mut given = given.into_iter();
        for (i, p) in ty.params.into_iter().flatten().enumerate() {
            if !matches!(p, Ty::Fn(_)) {
                tys.push(p);
                continue;
            }
            let f = given.next().unwrap();
            tys.push(f.captured());
            for c in cases {
                if let TPat::Bind(id) = &c.patterns[i] {
                    self.statics.insert(*id, f.clone());
                }
            }
        }
        let mut next = 0;
        let values: Vec<(Vec<Local>, Ty)> = tys
            .into_iter()
            .map(|t| {
                let n = self.b.flatten(&t).len();
                next += n;
                ((next - n..next).collect(), t)
            })
            .collect();
        let arms: Vec<Arm> = cases
            .iter()
            .map(|c| Arm {
                patterns: patterns[..captured].iter().chain(&c.patterns).cloned().collect(),
                guard: c.guard.as_ref(),
                body: &c.body,
            })
            .collect();
        self.cases(&values, &arms, &Set::new())
    }

    /// The names an expression uses whose values hold memory.
    fn uses(&mut self, e: &TExpr) -> Set {
        if self.owned.is_empty() {
            return Set::new();
        }
        self.b.mentioned(e).iter().filter(|id| self.owned.contains_key(id)).copied().collect()
    }

    fn uses_all<'e>(&mut self, es: impl IntoIterator<Item = &'e TExpr>) -> Set {
        es.into_iter().fold(Set::new(), |mut all, e| {
            all.extend(self.uses(e));
            all
        })
    }

    /// Drops the names that nothing uses from here on.
    fn drop_names(&mut self, all: &Set, keep: &[&Set]) -> Vec<E> {
        let mut gone: Vec<LocalId> = all.iter().filter(|id| !keep.iter().any(|k| k.contains(id))).copied().collect();
        gone.sort_unstable();
        gone.into_iter().map(|id| self.drop_name(id)).collect()
    }

    fn drop_name(&mut self, id: LocalId) -> E {
        let (ty, at) = (self.owned[&id].clone(), locals(&self.names[&id]));
        self.drop(&ty, &at)
    }

    /// Gives one count back. `v` are the parts of the value, which have to be cheap to repeat.
    fn drop(&mut self, ty: &Ty, v: &[E]) -> E {
        if !self.b.managed(ty) {
            return nothing();
        }
        match ty {
            Ty::Tuple(parts) => {
                let mut at = 0;
                let mut all = Vec::new();
                for p in parts {
                    let n = self.b.flatten(p).len();
                    if self.b.managed(p) {
                        all.push(self.drop(p, &v[at..at + n]));
                    }
                    at += n;
                }
                seq(all, nothing())
            }
            Ty::Bytes => self.b.runtime("release!", vec![v[0].clone()]),
            Ty::List(t) if !self.b.managed(t) => self.b.runtime("release!", vec![v[0].clone()]),
            Ty::List(_) => self.helper(Key::Drop(ty.clone()), "drop", vec![ValTy::I32], vec![], vec![v[0].clone()]),
            _ => self.helper(Key::Drop(ty.clone()), "drop", self.b.flatten(ty), vec![], v.to_vec()),
        }
    }

    /// Counts a value once more.
    fn dup(&mut self, ty: &Ty, v: &[E]) -> E {
        if !self.b.managed(ty) {
            return nothing();
        }
        match ty {
            Ty::Tuple(parts) => {
                let mut at = 0;
                let mut all = Vec::new();
                for p in parts {
                    let n = self.b.flatten(p).len();
                    if self.b.managed(p) {
                        all.push(self.dup(p, &v[at..at + n]));
                    }
                    at += n;
                }
                seq(all, nothing())
            }
            Ty::Data(id, ..) if !self.b.world.datas[*id].recursive => {
                self.helper(Key::Dup(ty.clone()), "dup", self.b.flatten(ty), vec![], v.to_vec())
            }
            _ => self.b.runtime("dup!", vec![v[0].clone()]),
        }
    }

    fn helper(&mut self, key: Key, name: &str, params: Vec<ValTy>, results: Vec<ValTy>, args: Vec<E>) -> E {
        E::Call(self.b.make(key, name.into(), params, results, self.span), args)
    }

    #[allow(clippy::type_complexity)]
    /// Runs `f` for the fields of the case that a value is. `v` is the tag and slots, or the address of the block.
    fn per_case(&mut self, ty: &Ty, v: &[E], f: &mut dyn FnMut(&mut Self, usize, &[(Ty, Vec<E>)]) -> E) -> E {
        let l = self.b.layout(ty);
        let n = l.cases.len();
        let mut out = None;
        for i in (0..n).rev() {
            let fields: Vec<(Ty, Vec<E>)> =
                (0..l.fields[i].len()).map(|j| (l.fields[i][j].clone(), self.field(&l, v, i, j))).collect();
            let body = f(self, i, &fields);
            out = Some(match out {
                None => body,
                Some(rest) if rest == body => rest,
                Some(rest) => if_(self.is_case(&l, v, i), body, rest),
            });
        }
        out.unwrap_or_else(nothing)
    }

    /// The parts of a field, read from memory if the value lives there.
    fn field(&self, l: &Layout, v: &[E], case: usize, field: usize) -> Vec<E> {
        let offset = |slot: usize| ITEMS + sizes(&l.slots[..slot]);
        l.cases[case][field]
            .iter()
            .map(|&s| match l.boxed {
                true => load(&l.slots[s..s + 1], &v[0], offset(s)).remove(0),
                false => v[s + l.tagged as usize].clone(),
            })
            .collect()
    }

    fn is_case(&self, l: &Layout, v: &[E], case: usize) -> E {
        let tag = |v: E| op2(op::eq(ValTy::I32), v, i32_(case as i32));
        match (l.boxed, l.cases[case].is_empty()) {
            (false, _) if l.tagged => tag(v[0].clone()),
            (false, _) => truth(true),
            // A case without fields needs no block: its number is the value.
            (true, true) => tag(v[0].clone()),
            (true, false) if l.cases.iter().filter(|c| !c.is_empty()).count() == 1 => is_block(v[0].clone()),
            (true, false) => if_(is_block(v[0].clone()), tag(word(v[0].clone(), 8)), truth(false)),
        }
    }

    fn params(&self) -> Vec<E> {
        (0..self.func.params).map(E::Local).collect()
    }

    /// Frees a block when the last count is given back, after `inside`.
    fn last(&mut self, inside: E) -> E {
        let p = E::Local(0);
        let left = self.func.local(ValTy::I32);
        let free = self.b.runtime("free!", vec![p.clone()]);
        let less = E::Mem(mem::store(ValTy::I32), 0, vec![p.clone(), E::Local(left)]);
        let count = op2(0x6b, word(p.clone(), 0), i32_(1));
        let more = op2(0x47, E::Local(left), i32_(0));
        let used = if_(more, less, let_(vec![], inside, free));
        if_(is_block(p), let_(vec![left], count, used), nothing())
    }

    fn drop_body(&mut self, ty: &Ty) -> E {
        let v = self.params();
        if let Ty::List(item) = ty {
            let start = add(v[0].clone(), ITEMS);
            let end = op2(0x6a, start.clone(), word(v[0].clone(), 8));
            let each = self.helper(
                Key::DropEach((**item).clone()),
                "drop_each",
                vec![ValTy::I32; 2],
                vec![],
                vec![start, end],
            );
            return self.last(each);
        }
        let inside = self.per_case(ty, &v, &mut |l, _, fields| {
            let mut all = Vec::new();
            for (t, v) in fields {
                if l.b.managed(t) {
                    all.push(l.with_names(&l.b.flatten(t), v.clone(), |l, v| l.drop(t, v)));
                }
            }
            seq(all, nothing())
        });
        if self.b.layout(ty).boxed { self.last(inside) } else { inside }
    }

    fn dup_body(&mut self, ty: &Ty) -> E {
        let v = self.params();
        self.per_case(ty, &v, &mut |l, _, fields| {
            let all = fields.iter().map(|(t, v)| l.dup(t, v)).collect();
            seq(all, nothing())
        })
    }

    /// Goes through the items between two addresses.
    fn each_body(&mut self, item: &Ty, key: Key) -> E {
        let (at, end) = (E::Local(0), E::Local(1));
        let tys = self.b.flatten(item);
        let drops = matches!(key, Key::DropEach(_));
        let values = load(&tys, &at, 0);
        let one = self.with_names(&tys, values, |l, v| if drops { l.drop(item, v) } else { l.dup(item, v) });
        let next = vec![add(at.clone(), sizes(&tys)), end.clone()];
        let rest = self.helper(key, "", vec![ValTy::I32; 2], vec![], next);
        if_(op2(op::eq(ValTy::I32), at, end), nothing(), let_(vec![], one, rest))
    }

    fn with_names(&mut self, tys: &[ValTy], values: Vec<E>, f: impl FnOnce(&mut Self, &[E]) -> E) -> E {
        if values.iter().all(|v| matches!(v, E::Local(_) | E::Const(_))) {
            return f(self, &values);
        }
        let at = self.func.new_locals(tys);
        let body = f(self, &locals(&at));
        let_(at, multi(values), body)
    }

    /// Whether two values are the same. Their parts have to be cheap to repeat.
    fn equal(&mut self, ty: &Ty, a: &[E], b: &[E]) -> E {
        match ty {
            Ty::Tuple(parts) => {
                let mut at = 0;
                let mut out = truth(true);
                for p in parts {
                    let n = self.b.flatten(p).len();
                    let same = self.equal(p, &a[at..at + n], &b[at..at + n]);
                    out = and(out, same);
                    at += n;
                }
                out
            }
            Ty::Bytes => {
                let same = self.b.runtime("same!", vec![a[1].clone(), b[1].clone(), a[2].clone()]);
                if_(op2(op::eq(ValTy::I32), a[2].clone(), b[2].clone()), same, truth(false))
            }
            Ty::List(t) => {
                let args = vec![a[1].clone(), b[1].clone(), a[2].clone()];
                let key = Key::EqualEach((**t).clone());
                let same = self.helper(key, "equal_each", vec![ValTy::I32; 3], vec![ValTy::I32], args);
                if_(op2(op::eq(ValTy::I32), a[2].clone(), b[2].clone()), same, truth(false))
            }
            Ty::Data(..) => {
                let tys = self.b.flatten(ty);
                let params = tys.iter().chain(&tys).copied().collect();
                let args = a.iter().chain(b).cloned().collect();
                self.helper(Key::Equal(ty.clone()), "equal", params, vec![ValTy::I32], args)
            }
            _ => op2(op::eq(flatten(ty)[0]), a[0].clone(), b[0].clone()),
        }
    }

    fn halves(&self) -> (Vec<E>, Vec<E>) {
        let mut a = self.params();
        let b = a.split_off(a.len() / 2);
        (a, b)
    }

    fn equal_body(&mut self, ty: &Ty) -> E {
        let (a, b) = self.halves();
        let layout = self.b.layout(ty);
        self.per_case(ty, &a, &mut |l, i, fields| {
            let mut out = l.is_case(&layout, &b, i);
            for (j, (t, v)) in fields.iter().enumerate() {
                let other = l.field(&layout, &b, i, j);
                let tys = l.b.flatten(t);
                let same = l.with_names(&tys, v.clone(), |l, v| l.with_names(&tys, other, |l, w| l.equal(t, v, w)));
                out = and(out, same);
            }
            out
        })
    }

    fn equal_each_body(&mut self, item: &Ty) -> E {
        let (a, b, n) = (E::Local(0), E::Local(1), E::Local(2));
        let tys = self.b.flatten(item);
        let (x, y) = (load(&tys, &a, 0), load(&tys, &b, 0));
        let same = self.with_names(&tys, x, |l, x| l.with_names(&tys, y, |l, y| l.equal(item, x, y)));
        let by = sizes(&tys);
        let next = vec![add(a, by), add(b, by), add(n.clone(), -1)];
        let rest = self.helper(Key::EqualEach(item.clone()), "", vec![ValTy::I32; 3], vec![ValTy::I32], next);
        if_(op1(op::I32_EQZ, n), truth(true), if_(same, rest, truth(false)))
    }

    /// Below 0 if the first value is smaller, 0 if they are equal, above 0 if it is larger.
    fn compare(&mut self, ty: &Ty, a: &[E], b: &[E]) -> E {
        match ty {
            Ty::Tuple(parts) => {
                let mut at = a.len();
                let mut out = i32_(0);
                for p in parts.iter().rev() {
                    let n = self.b.flatten(p).len();
                    let first = self.compare(p, &a[at - n..at], &b[at - n..at]);
                    out = self.unless_equal(first, out);
                    at -= n;
                }
                out
            }
            Ty::Bytes => self.b.runtime("compare!", vec![a[1].clone(), a[2].clone(), b[1].clone(), b[2].clone()]),
            Ty::List(t) => {
                let args = vec![a[1].clone(), a[2].clone(), b[1].clone(), b[2].clone()];
                let key = Key::CompareEach((**t).clone());
                self.helper(key, "compare_each", vec![ValTy::I32; 4], vec![ValTy::I32], args)
            }
            Ty::Data(..) => {
                let tys = self.b.flatten(ty);
                let params = tys.iter().chain(&tys).copied().collect();
                let args = a.iter().chain(b).cloned().collect();
                self.helper(Key::Compare(ty.clone()), "compare", params, vec![ValTy::I32], args)
            }
            _ => {
                let t = flatten(ty)[0];
                let less = op2(op::binary("<", t), a[0].clone(), b[0].clone());
                if_(less, i32_(-1), op2(op::binary(">", t), a[0].clone(), b[0].clone()))
            }
        }
    }

    fn unless_equal(&mut self, first: E, rest: E) -> E {
        if rest == i32_(0) {
            return first;
        }
        let c = self.func.local(ValTy::I32);
        let_(vec![c], first, if_(op2(0x47, E::Local(c), i32_(0)), E::Local(c), rest))
    }

    fn compare_body(&mut self, ty: &Ty) -> E {
        let (a, b) = self.halves();
        let layout = self.b.layout(ty);
        self.per_case(ty, &a, &mut |l, i, fields| {
            let mut out = i32_(0);
            for (j, (t, v)) in fields.iter().enumerate().rev() {
                let other = l.field(&layout, &b, i, j);
                let tys = l.b.flatten(t);
                let first = l.with_names(&tys, v.clone(), |l, v| l.with_names(&tys, other, |l, w| l.compare(t, v, w)));
                out = l.unless_equal(first, out);
            }
            // Different cases are ordered as they are written in the type.
            let earlier = (0..i).fold(truth(false), |e, n| {
                let is = l.is_case(&layout, &b, n);
                if e == truth(false) { is } else { if_(e, truth(true), is) }
            });
            let here = l.is_case(&layout, &b, i);
            if_(here, out, if_(earlier, i32_(1), i32_(-1)))
        })
    }

    fn compare_each_body(&mut self, item: &Ty) -> E {
        let (a, n, b, m) = (E::Local(0), E::Local(1), E::Local(2), E::Local(3));
        let tys = self.b.flatten(item);
        let (x, y) = (load(&tys, &a, 0), load(&tys, &b, 0));
        let first = self.with_names(&tys, x, |l, x| l.with_names(&tys, y, |l, y| l.compare(item, x, y)));
        let by = sizes(&tys);
        let next = vec![add(a, by), add(n.clone(), -1), add(b, by), add(m.clone(), -1)];
        let rest = self.helper(Key::CompareEach(item.clone()), "", vec![ValTy::I32; 4], vec![ValTy::I32], next);
        let both = self.unless_equal(first, rest);
        let end = if_(op1(op::I32_EQZ, m.clone()), i32_(0), i32_(-1));
        if_(op1(op::I32_EQZ, n), end, if_(op1(op::I32_EQZ, m), i32_(1), both))
    }

    fn extend_body(&mut self, item: &Ty) -> E {
        let (buffer, start, len, more) = (E::Local(0), E::Local(1), E::Local(2), E::Local(3));
        let place = self.func.new_locals(&[ValTy::I32; 2]);
        let (new, to) = (E::Local(place[0]), E::Local(place[1]));
        let room = self.b.runtime("room!", vec![buffer.clone(), start, len.clone(), more.clone()]);
        let end = op2(0x6a, to.clone(), len);
        let count =
            self.helper(Key::DupEach(item.clone()), "dup_each", vec![ValTy::I32; 2], vec![], vec![to.clone(), end]);
        let gone = self.drop(&Ty::List(Box::new(item.clone())), std::slice::from_ref(&buffer));
        let moved = if_(op2(0x47, new.clone(), buffer), let_(vec![], count, gone), nothing());
        let used = op2(0x6a, word(new.clone(), 8), more);
        let used = E::Mem(mem::store(ValTy::I32), 8, vec![new.clone(), used]);
        let_(place, room, seq(vec![moved, used], E::Multi(vec![new, to])))
    }

    fn cases(&mut self, values: &[(Vec<Local>, Ty)], cases: &[Arm<'a>], after: &Set) -> E {
        let mut all = Set::new();
        for c in cases {
            all.extend(self.uses_all(c.guard.into_iter().chain([c.body])));
        }
        let mut arms = Vec::new();
        for (n, case) in cases.iter().enumerate() {
            let mut test = truth(true);
            for (p, (at, ty)) in case.patterns.iter().zip(values) {
                let t = self.test(p, &locals(at), ty);
                test = and(test, t);
            }
            // Every value reaches some case, so whatever reaches the last one matches it.
            if n + 1 == cases.len() {
                test = truth(true);
            }
            for (p, (_, ty)) in case.patterns.iter().zip(values) {
                self.register(p, ty);
            }
            if let Some(g) = case.guard {
                let mut lets = Vec::new();
                for (p, (at, ty)) in case.patterns.iter().zip(values) {
                    self.take(p, at, ty, Mode::Peek, &Set::new(), &mut lets);
                }
                // Nothing is given away yet, because the guard may be false.
                let mut keep: Set = all.union(after).copied().collect();
                keep.extend(self.owned.keys());
                let g = self.expr(g, &keep);
                test = and(test, wrap(lets, g));
            }
            let used = self.uses(case.body);
            let mut lets: Vec<(Vec<Local>, E)> = Vec::new();
            for gone in self.drop_names(&all, &[&used, after]) {
                lets.push((vec![], gone));
            }
            for (p, (at, ty)) in case.patterns.iter().zip(values) {
                self.take(p, at, ty, Mode::Owned, &used, &mut lets);
            }
            let body = self.expr(case.body, after);
            arms.push((test, wrap(lets, body)));
        }
        let (_, mut out) = arms.pop().unwrap();
        while let Some((test, body)) = arms.pop() {
            out = if_(test, body, out);
        }
        out
    }

    /// Notes the names in a pattern whose values hold memory.
    fn register(&mut self, p: &TPat, ty: &Ty) {
        match p {
            TPat::Bind(id) if self.b.managed(ty) => {
                self.owned.insert(*id, ty.clone());
            }
            TPat::Tuple(parts) => {
                let Ty::Tuple(tys) = ty else { return };
                parts.iter().zip(tys).for_each(|(p, t)| self.register(p, t));
            }
            TPat::Case(n, parts) => {
                let l = self.b.layout(ty);
                parts.iter().zip(&l.fields[*n]).for_each(|(p, t)| self.register(p, t));
            }
            TPat::List(items, rest) => {
                if let Some(t) = Builder::item(ty) {
                    items.iter().for_each(|p| self.register(p, &t));
                }
                rest.iter().for_each(|p| self.register(p, ty));
            }
            TPat::Text(_, Some(rest)) => self.register(rest, ty),
            _ => {}
        }
    }

    /// Whether a value matches.
    fn test(&mut self, p: &TPat, v: &[E], ty: &Ty) -> E {
        let length = |n: usize, more: bool| {
            let o = op::binary(if more { ">=" } else { "==" }, ValTy::I32);
            if more && n == 0 { truth(true) } else { op2(o, v[2].clone(), i32_(n as i32)) }
        };
        match p {
            TPat::Any | TPat::Bind(_) => truth(true),
            TPat::Number(n, _) => op2(op::eq(self.b.flatten(ty)[0]), v[0].clone(), number(*n, self.b.flatten(ty)[0])),
            TPat::Bool(true) => v[0].clone(),
            TPat::Bool(false) => op1(op::I32_EQZ, v[0].clone()),
            TPat::Tuple(parts) => {
                let Ty::Tuple(tys) = ty else { unreachable!() };
                let (mut at, mut test) = (0, truth(true));
                for (p, t) in parts.iter().zip(tys) {
                    let n = self.b.flatten(t).len();
                    let part = self.test(p, &v[at..at + n], t);
                    test = and(test, part);
                    at += n;
                }
                test
            }
            TPat::Case(n, parts) => {
                let l = self.b.layout(ty);
                let mut test = self.is_case(&l, v, *n);
                for (j, p) in parts.iter().enumerate() {
                    let field = self.field(&l, v, *n, j);
                    let part = self.test(p, &field, &l.fields[*n][j]);
                    test = and(test, part);
                }
                test
            }
            TPat::Text(text, rest) => {
                let test = length(text.len(), rest.is_some());
                if text.is_empty() {
                    return test;
                }
                let at = self.b.constant(text);
                let same = self.b.runtime("same!", vec![v[1].clone(), i32_(at), i32_(text.len() as i32)]);
                and(test, same)
            }
            TPat::List(items, rest) => {
                let mut test = length(items.len(), rest.is_some());
                let item = Builder::item(ty).unwrap_or(Ty::I32);
                for (n, p) in items.iter().enumerate() {
                    let value = self.b.load_item(ty, &v[1], n as i32);
                    let part = self.test(p, &value, &item);
                    test = and(test, part);
                }
                test
            }
            TPat::Or(options) => options.iter().fold(truth(false), |test, o| {
                let t = self.test(o, v, ty);
                if test == truth(false) { t } else { if_(test, truth(true), t) }
            }),
        }
    }

    /// Gives the pattern's names their places. `used` are the names that are needed afterwards; `lets` is what has to
    /// run first.
    fn take(&mut self, p: &TPat, at: &[Local], ty: &Ty, mode: Mode, used: &Set, lets: &mut Vec<(Vec<Local>, E)>) {
        let managed = self.b.managed(ty);
        match p {
            TPat::Bind(id) => {
                self.names.insert(*id, at.to_vec());
                if managed && mode == Mode::Owned && !used.contains(id) {
                    lets.push((vec![], self.drop(ty, &locals(at))));
                } else if managed && mode == Mode::Borrowed && used.contains(id) {
                    lets.push((vec![], self.dup(ty, &locals(at))));
                }
            }
            TPat::Tuple(parts) => {
                let Ty::Tuple(tys) = ty else { unreachable!() };
                let mut from = 0;
                for (p, t) in parts.iter().zip(tys) {
                    let n = self.b.flatten(t).len();
                    self.take(p, &at[from..from + n], t, mode, used, lets);
                    from += n;
                }
            }
            TPat::Case(n, parts) => {
                let l = self.b.layout(ty);
                if l.boxed {
                    let v = locals(at);
                    for (j, p) in parts.iter().enumerate() {
                        let field = self.field(&l, &v, *n, j);
                        self.take_loaded(p, field, &l.fields[*n][j], mode, used, lets);
                    }
                    if mode == Mode::Owned {
                        lets.push((vec![], self.drop(ty, &v)));
                    }
                    return;
                }
                for (j, p) in parts.iter().enumerate() {
                    let field: Vec<Local> = l.cases[*n][j].iter().map(|s| at[s + l.tagged as usize]).collect();
                    self.take(p, &field, &l.fields[*n][j], mode, used, lets);
                }
            }
            TPat::List(_, rest) | TPat::Text(_, rest) => {
                let v = locals(at);
                let mut count = 0;
                if let TPat::List(items, _) = p {
                    count = items.len();
                    let item = Builder::item(ty).unwrap_or(Ty::I32);
                    for (n, p) in items.iter().enumerate() {
                        let value = self.b.load_item(ty, &v[1], n as i32);
                        self.take_loaded(p, value, &item, mode, used, lets);
                    }
                } else if let TPat::Text(text, _) = p {
                    count = text.len();
                }
                let count = count as i32;
                match rest.as_deref() {
                    // The rest is in the same block, so it takes over the count.
                    Some(TPat::Bind(id)) if mode == Mode::Peek || used.contains(id) => {
                        let new = self.func.new_locals(&[ValTy::I32; 2]);
                        let start = add(v[1].clone(), count * self.b.item_size(ty));
                        lets.push((new.clone(), E::Multi(vec![start, add(v[2].clone(), -count)])));
                        let place = vec![at[0], new[0], new[1]];
                        if mode == Mode::Borrowed {
                            lets.push((vec![], self.dup(ty, &locals(&place))));
                        }
                        self.names.insert(*id, place);
                    }
                    _ if mode == Mode::Owned => lets.push((vec![], self.drop(ty, &v))),
                    _ => {}
                }
            }
            TPat::Any | TPat::Number(..) | TPat::Bool(_) | TPat::Or(_) => {
                if managed && mode == Mode::Owned {
                    lets.push((vec![], self.drop(ty, &locals(at))));
                }
            }
        }
    }

    /// The same, for a part of a value in memory.
    fn take_loaded(&mut self, p: &TPat, v: Vec<E>, ty: &Ty, mode: Mode, used: &Set, lets: &mut Vec<(Vec<Local>, E)>) {
        if !binds(p) {
            return;
        }
        let at = self.func.new_locals(&self.b.flatten(ty));
        lets.push((at.clone(), multi(v)));
        let mode = if mode == Mode::Peek { Mode::Peek } else { Mode::Borrowed };
        self.take(p, &at, ty, mode, used, lets);
    }

    /// Puts a value in new locals, so that it can be used more than once.
    fn name(&mut self, value: &'a TExpr, after: &Set, body: impl FnOnce(&mut Self, &[Local]) -> E) -> E {
        let e = self.expr(value, after);
        let at = self.func.new_locals(&self.b.flatten(&self.ty(&value.ty)));
        let body = body(self, &at);
        let_(at, e, body)
    }

    fn after<'e>(&mut self, after: &Set, later: impl IntoIterator<Item = &'e TExpr>) -> Set {
        let mut all = self.uses_all(later);
        all.extend(after);
        all
    }

    /// Each of the values in order, all owned.
    fn all(&mut self, args: &'a [TExpr], after: &Set) -> Vec<E> {
        (0..args.len())
            .map(|i| {
                let after = self.after(after, &args[i + 1..]);
                self.expr(&args[i], &after)
            })
            .collect()
    }

    /// One way of several to go on. The names that only the others use are dropped.
    fn branch(&mut self, e: &'a TExpr, all: &Set, after: &Set) -> E {
        let used = self.uses(e);
        let gone = self.drop_names(all, &[&used, after]);
        seq(gone, self.expr(e, after))
    }

    /// Gives `f` the parts of some values to look at, and drops them afterwards.
    fn look(&mut self, args: &[&'a TExpr], after: &Set, f: impl FnOnce(&mut Self, &[Vec<E>]) -> E) -> E {
        let mut keep = after.clone();
        let mut mine: Vec<LocalId> = Vec::new();
        for a in args {
            if let TKind::Local(id) = a.kind
                && self.owned.contains_key(&id)
                && !mine.contains(&id)
            {
                mine.push(id);
                keep.insert(id);
            }
        }
        let mut lets: Vec<(Vec<Local>, E)> = Vec::new();
        let mut values = Vec::new();
        let mut gone = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if let TKind::Local(id) = a.kind {
                values.push(locals(&self.names[&id]));
                continue;
            }
            let ty = self.ty(&a.ty);
            let after = self.after(&keep, args[i + 1..].iter().copied());
            let e = self.expr(a, &after);
            let at = self.func.new_locals(&self.b.flatten(&ty));
            values.push(locals(&at));
            if self.b.managed(&ty) {
                gone.push((ty, locals(&at)));
            }
            lets.push((at, e));
        }
        let result = f(self, &values);
        let mut drops: Vec<E> = gone.iter().map(|(t, v)| self.drop(t, v)).collect();
        for id in mine {
            if !after.contains(&id) {
                drops.push(self.drop_name(id));
            }
        }
        if drops.is_empty() {
            return wrap(lets, result);
        }
        let results: Vec<Vec<ValTy>> = self.b.funcs.iter().map(|f| f.results.clone()).collect();
        let at = self.func.new_locals(&result.types(&self.func.locals, &results));
        lets.push((at.clone(), result));
        wrap(lets, seq(drops, multi(locals(&at))))
    }

    fn expr(&mut self, e: &'a TExpr, after: &Set) -> E {
        match &e.kind {
            TKind::Number(n) => number(*n, self.val(&e.ty)),
            TKind::Bool(b) => truth(*b),
            TKind::Text(t) => {
                let at = self.b.constant(t);
                E::Multi(vec![i32_(0), i32_(at), i32_(t.len() as i32)])
            }
            TKind::Local(id) => {
                let v = locals(&self.names[id]);
                match self.owned.get(id).cloned() {
                    Some(ty) if after.contains(id) => {
                        let count = self.dup(&ty, &v);
                        let_(vec![], count, multi(v))
                    }
                    _ => multi(v),
                }
            }
            TKind::Function(..) | TKind::Lambda(_) => unreachable!("only arguments can be functions"),
            TKind::Field(..) => unreachable!("the checker takes records apart"),
            TKind::Call(f, types, args) => {
                let f = FnVal::Def(*f, types.iter().map(|t| self.ty(t)).collect());
                self.call(f, None, args, after, e)
            }
            TKind::CallLocal(id, args) => {
                let f = self.statics[id].clone();
                self.call(f, Some(*id), args, after, e)
            }
            TKind::Builtin(name, args) => self.builtin(name, args, e, after),
            TKind::Negate(a) => {
                let ty = self.val(&a.ty);
                let a = self.expr(a, after);
                match ty {
                    ValTy::F32 => op1(op::F32_NEG, a),
                    ValTy::F64 => op1(op::F64_NEG, a),
                    _ => op2(op::sub(ty), zero(ty), a),
                }
            }
            TKind::Not(a) => op1(op::I32_EQZ, self.expr(a, after)),
            TKind::Binary(o, a, b) => self.binary(o, a, b, after),
            TKind::If(c, a, b) => {
                let all = self.uses_all([&**a, &**b]);
                let before = self.after(after, [&**a, &**b]);
                if_(self.expr(c, &before), self.branch(a, &all, after), self.branch(b, &all, after))
            }
            TKind::Match(value, cases) => {
                let later = cases.iter().flat_map(|c| c.guard.iter().chain([&c.body]));
                let before = self.after(after, later);
                let arms: Vec<Arm> = cases
                    .iter()
                    .map(|c| Arm { patterns: c.patterns.clone(), guard: c.guard.as_ref(), body: &c.body })
                    .collect();
                let ty = self.ty(&value.ty);
                self.name(value, &before, |l, at| l.cases(&[(at.to_vec(), ty)], &arms, after))
            }
            TKind::Block(lines, result) => {
                let mut lets = Vec::new();
                for (i, (p, v)) in lines.iter().enumerate() {
                    let later = || lines[i + 1..].iter().map(|l| &l.1).chain([&**result]);
                    let before = self.after(after, later());
                    let value = self.expr(v, &before);
                    let ty = self.ty(&v.ty);
                    let at = self.func.new_locals(&self.b.flatten(&ty));
                    lets.push((at.clone(), value));
                    self.register(p, &ty);
                    let used = self.uses_all(later());
                    self.take(p, &at, &ty, Mode::Owned, &used, &mut lets);
                }
                let result = self.expr(result, after);
                wrap(lets, result)
            }
            TKind::Tuple(items) => E::Multi(self.all(items, after)),
            TKind::List(items) => self.list(items, &self.ty(&e.ty), after),
            TKind::Index(sequence, index) => {
                let ty = self.ty(&sequence.ty);
                self.look(&[sequence, index], after, |l, v| {
                    let (start, len, i) = (v[0][1].clone(), v[0][2].clone(), v[1][0].clone());
                    let at = op2(0x6a, start, op2(0x6c, i.clone(), i32_(l.b.item_size(&ty))));
                    let item = Builder::item(&ty).unwrap_or(Ty::I32);
                    let tys = l.b.flatten(&item);
                    let a = l.func.local(ValTy::I32);
                    let values = l.b.load_item(&ty, &E::Local(a), 0);
                    let values = if l.b.managed(&item) {
                        l.with_names(&tys, values, |l, v| let_(vec![], l.dup(&item, v), multi(v.to_vec())))
                    } else {
                        multi(values)
                    };
                    let outside =
                        seq(vec![E::Mem(mem::UNREACHABLE, 0, vec![])], multi(tys.iter().map(|t| zero(*t)).collect()));
                    if_(op2(op::LT_U, i, len), let_(vec![a], at, values), outside)
                })
            }
            TKind::Case(n, args) => {
                let ty = self.ty(&e.ty);
                let l = self.b.layout(&ty);
                if l.boxed && args.is_empty() {
                    return i32_(*n as i32);
                }
                let values = self.all(args, after);
                let tys: Vec<ValTy> = l.fields[*n].iter().flat_map(|f| self.b.flatten(f)).collect();
                let at = self.func.new_locals(&tys);
                let mut slots: Vec<E> = l.slots.iter().map(|t| zero(*t)).collect();
                for (place, value) in l.cases[*n].iter().flatten().zip(&at) {
                    slots[*place] = E::Local(*value);
                }
                let body = if l.boxed {
                    let block = self.func.local(ValTy::I32);
                    let p = E::Local(block);
                    let new = self.b.runtime("alloc!", vec![i32_(ITEMS + sizes(&l.slots))]);
                    let mut stores = store(&[ValTy::I32], &p, 8, vec![i32_(*n as i32)]);
                    for s in l.cases[*n].iter().flatten() {
                        let offset = ITEMS + sizes(&l.slots[..*s]);
                        stores.extend(store(&l.slots[*s..s + 1], &p, offset, vec![slots[*s].clone()]));
                    }
                    let_(vec![block], new, seq(stores, p))
                } else {
                    if l.tagged {
                        slots.insert(0, i32_(*n as i32));
                    }
                    multi(slots)
                };
                let_(at, E::Multi(values), body)
            }
        }
    }

    fn list(&mut self, items: &'a [TExpr], ty: &Ty, after: &Set) -> E {
        let mut values = self.all(items, after);
        let len = i32_(items.len() as i32);
        if items.is_empty() {
            return E::Multi(vec![i32_(0), i32_(0), len]);
        }
        if let Some(bytes) = constant_bytes(&values) {
            return E::Multi(vec![i32_(0), i32_(self.b.constant(&bytes)), len]);
        }
        let item = self.b.flatten(&Builder::item(ty).unwrap());
        let size = sizes(&item) * items.len() as i32;
        let mut lets = Vec::new();
        for v in &mut values {
            let at = self.func.new_locals(&item);
            lets.push((at.clone(), std::mem::replace(v, multi(locals(&at)))));
        }
        let block = self.func.local(ValTy::I32);
        let p = E::Local(block);
        lets.push((vec![block], self.b.runtime("alloc!", vec![i32_(ITEMS + size)])));
        let mut stores = store(&[ValTy::I32], &p, 8, vec![i32_(size)]);
        let places: Vec<Vec<Local>> = lets[..items.len()].iter().map(|l| l.0.clone()).collect();
        for (n, at) in places.iter().enumerate() {
            stores.extend(store(&item, &p, ITEMS + n as i32 * sizes(&item), locals(at)));
        }
        wrap(lets, seq(stores, E::Multi(vec![p.clone(), add(p, ITEMS), len])))
    }

    fn binary(&mut self, o: &'static str, a: &'a TExpr, b: &'a TExpr, after: &Set) -> E {
        let ty = self.ty(&a.ty);
        if o == "++" {
            return self.join(a, b, &ty, after);
        }
        if o == "and" || o == "or" {
            let all = self.uses(b);
            let before = self.after(after, [b]);
            let a = self.expr(a, &before);
            let right = self.expr(b, after);
            let skip = seq(self.drop_names(&all, &[after]), truth(o == "or"));
            return if o == "and" { if_(a, right, skip) } else { if_(a, skip, right) };
        }
        if matches!(ty, Ty::Tuple(_) | Ty::Bytes | Ty::List(_) | Ty::Data(..)) {
            return self.look(&[a, b], after, |l, v| match o {
                "==" => l.equal(&ty, &v[0], &v[1]),
                "!=" => op1(op::I32_EQZ, l.equal(&ty, &v[0], &v[1])),
                _ => op2(op::binary(o, ValTy::I32), l.compare(&ty, &v[0], &v[1]), i32_(0)),
            });
        }
        let ty = flatten(&ty)[0];
        let before = self.after(after, [b]);
        match o {
            // WebAssembly has no remainder for floats.
            "%" if matches!(ty, ValTy::F32 | ValTy::F64) => self.name(a, &before, |l, x| {
                let x = E::Local(x[0]);
                l.name(b, after, |_, y| {
                    let y = E::Local(y[0]);
                    let whole = op1(op::trunc(ty), op2(op::div(ty), x.clone(), y.clone()));
                    op2(op::sub(ty), x, op2(op::mul(ty), whole, y))
                })
            }),
            _ => op2(op::binary(o, ty), self.expr(a, &before), self.expr(b, after)),
        }
    }

    /// `a ++ b`, at the end of `a` if nothing else has it and there is place.
    fn join(&mut self, a: &'a TExpr, b: &'a TExpr, ty: &Ty, after: &Set) -> E {
        let item = Builder::item(ty);
        let size = self.b.item_size(ty);
        let managed = item.as_ref().is_some_and(|t| self.b.managed(t));
        let before = self.after(after, [b]);
        let mut lets = Vec::new();
        let x = self.func.new_locals(&[ValTy::I32; 3]);
        lets.push((x.clone(), self.expr(a, &before)));
        let x = locals(&x);
        let bytes = |n: E| if size == 1 { n } else { op2(0x6c, n, i32_(size)) };
        let place = self.func.new_locals(&[ValTy::I32; 2]);
        let (new, to) = (E::Local(place[0]), E::Local(place[1]));
        let extend = |l: &mut Self, more: E| {
            let args = vec![x[0].clone(), x[1].clone(), bytes(x[2].clone()), more];
            match &item {
                Some(t) if managed => {
                    l.helper(Key::Extend(t.clone()), "extend", vec![ValTy::I32; 4], vec![ValTy::I32; 2], args)
                }
                _ => l.b.runtime("extend!", args),
            }
        };
        // Items that are written out go straight to their place.
        let few: Option<&'a [TExpr]> = match &b.kind {
            TKind::List(items) => Some(items),
            TKind::Builtin("byte", args) => Some(args),
            _ => None,
        };
        if let Some(items) = few {
            let tys = item.as_ref().map_or(vec![ValTy::I32], |t| self.b.flatten(t));
            let values = self.all(items, after);
            let mut places = Vec::new();
            for v in values {
                let at = self.func.new_locals(&tys);
                lets.push((at.clone(), v));
                places.push(at);
            }
            let n = items.len() as i32;
            lets.push((place, extend(self, i32_(n * size))));
            let end = self.func.local(ValTy::I32);
            lets.push((vec![end], op2(0x6a, to.clone(), bytes(x[2].clone()))));
            let mut stores = Vec::new();
            for (n, at) in places.iter().enumerate() {
                stores.extend(self.b.store_item(ty, &E::Local(end), n as i32, locals(at)));
            }
            return wrap(lets, seq(stores, E::Multi(vec![new, to, add(x[2].clone(), n)])));
        }
        let y = self.func.new_locals(&[ValTy::I32; 3]);
        lets.push((y.clone(), self.expr(b, after)));
        let y = locals(&y);
        let len = op2(0x6a, x[2].clone(), y[2].clone());
        if !managed {
            let args =
                vec![x[0].clone(), x[1].clone(), bytes(x[2].clone()), y[0].clone(), y[1].clone(), bytes(y[2].clone())];
            lets.push((place, self.b.runtime("join!", args)));
            return wrap(lets, E::Multi(vec![new, to, len]));
        }
        lets.push((place, extend(self, bytes(y[2].clone()))));
        let end = self.func.local(ValTy::I32);
        lets.push((vec![end], op2(0x6a, to.clone(), bytes(x[2].clone()))));
        let more = bytes(y[2].clone());
        lets.push((vec![], E::Mem(mem::COPY, 0, vec![E::Local(end), y[1].clone(), more.clone()])));
        let args = vec![E::Local(end), op2(0x6a, E::Local(end), more)];
        let count = self.helper(Key::DupEach(item.unwrap()), "dup_each", vec![ValTy::I32; 2], vec![], args);
        lets.push((vec![], count));
        lets.push((vec![], self.drop(ty, &y)));
        wrap(lets, E::Multi(vec![new, to, len]))
    }

    /// A function that is passed on, and the names it captures.
    fn function(&mut self, e: &'a TExpr) -> (FnVal, Vec<LocalId>) {
        match &e.kind {
            TKind::Function(id, types) => (FnVal::Def(*id, types.iter().map(|t| self.ty(t)).collect()), vec![]),
            TKind::Local(id) => (self.statics[id].clone(), vec![*id]),
            TKind::Lambda(l) => {
                let mut free: Vec<LocalId> =
                    self.b.mentioned(e).iter().filter(|id| self.names.contains_key(id)).copied().collect();
                free.sort_unstable();
                let captures = free
                    .iter()
                    .map(|id| match self.statics.get(id) {
                        Some(f) => (*id, f.captured(), Some(f.clone())),
                        None => (*id, self.name_type(*id, &l.case), None),
                    })
                    .collect();
                let id = Rc::as_ptr(l) as usize;
                self.b.lambdas.insert(id, (l, self.module));
                (FnVal::Lambda { id, names: self.letters.clone(), types: self.types.clone(), captures }, free)
            }
            _ => unreachable!("the checker allows nothing else"),
        }
    }

    /// The type of a captured name, from where it is used.
    fn name_type(&self, id: LocalId, case: &TCase) -> Ty {
        fn find(e: &TExpr, id: LocalId) -> Option<&Ty> {
            if matches!(e.kind, TKind::Local(x) if x == id) {
                return Some(&e.ty);
            }
            children(e).into_iter().find_map(|c| find(c, id))
        }
        self.ty(case.guard.iter().chain([&case.body]).find_map(|e| find(e, id)).expect("it is mentioned"))
    }

    /// `this` is the name of the function, if it was passed as an argument.
    fn call(&mut self, f: FnVal, this: Option<LocalId>, args: &'a [TExpr], after: &Set, e: &'a TExpr) -> E {
        let span = self.at(e);
        if let FnVal::Def(id, _) = &f
            && let Source::Host { module, field } = &self.b.world.fns[*id].source
        {
            return if module == INTERNAL {
                self.instruction(field, args, after)
            } else {
                self.host(f, args, after, span)
            };
        }
        let mut values = Vec::new();
        if let Some(id) = this {
            let before = self.after(after, args);
            values.push(self.captured(&[id], &before));
        }
        let mut given = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let before = self.after(after, &args[i + 1..]);
            if matches!(a.ty, Ty::Fn(_)) {
                let (f, names) = self.function(a);
                given.push(f);
                values.push(self.captured(&names, &before));
            } else {
                values.push(self.expr(a, &before));
            }
        }
        E::Call(self.b.copy(f, given, span), values)
    }

    /// The values of the names, to pass along with a function.
    fn captured(&mut self, names: &[LocalId], after: &Set) -> E {
        let mut counts = Vec::new();
        let mut values = Vec::new();
        for id in names {
            let v = locals(&self.names[id]);
            if let Some(ty) = self.owned.get(id).cloned()
                && after.contains(id)
            {
                counts.push(self.dup(&ty, &v));
            }
            values.extend(v);
        }
        seq(counts, multi(values))
    }

    fn host(&mut self, f: FnVal, args: &'a [TExpr], after: &Set, span: Span) -> E {
        let FnVal::Def(def, _) = &f else { unreachable!() };
        let declared: Vec<Ty> = self.b.world.fns[*def].ty.params.clone().unwrap_or_default();
        let given = self.b.fn_ty(&f).params.unwrap_or_default();
        let id =
            self.b.copy(f, vec![FnVal::Def(0, vec![]); given.iter().filter(|t| matches!(t, Ty::Fn(_))).count()], span);
        let mut parts = Vec::new();
        let mut lent: Vec<&'a TExpr> = Vec::new();
        for ((a, d), g) in args.iter().zip(&declared).zip(&given) {
            if let Ty::Fn(ty) = g {
                let (f, _) = self.function(a);
                if !self.b.flatten(&f.captured()).is_empty() {
                    self.b.fail(
                        span,
                        "the function given to the host uses values from around it, which the host can't keep".into(),
                        "pass them along as part of the state, or work them out inside the function",
                    );
                    return nothing();
                }
                let mut tys = ty.params.iter().flatten().chain([&ty.result]);
                if !ty.effect
                    && let Some(t) = tys.find(|t| self.b.managed(t))
                {
                    let message = format!("a `{t}` can't go through a pure function that the host calls");
                    self.b.fail(span, message, "use numbers, bools, tuples, and types made of them");
                    return nothing();
                }
                parts.push(Some(E::Slot(self.b.copy(f, vec![], span))));
            } else if *d == Ty::Bytes {
                lent.push(a);
                parts.push(None);
            } else {
                parts.push(Some(nothing()));
            }
        }
        if lent.is_empty() {
            let mut values = Vec::new();
            for (i, (a, p)) in args.iter().zip(parts).enumerate() {
                values.push(match p {
                    Some(e @ E::Slot(_)) => e,
                    _ => {
                        let before = self.after(after, &args[i + 1..]);
                        self.expr(a, &before)
                    }
                });
            }
            return E::Call(id, values);
        }
        // Bytes are lent for the duration of the call. The other values are numbers by then.
        let shown: Vec<&'a TExpr> = args.iter().filter(|a| !matches!(a.ty, Ty::Fn(_))).collect();
        self.look(&shown, after, |_, v| {
            let mut v = v.iter();
            let values = parts
                .into_iter()
                .map(|p| match p {
                    Some(e @ E::Slot(_)) => e,
                    Some(_) => multi(v.next().unwrap().clone()),
                    None => E::Multi(v.next().unwrap()[1..].to_vec()),
                })
                .collect();
            E::Call(id, values)
        })
    }

    fn instruction(&mut self, name: &str, args: &'a [TExpr], after: &Set) -> E {
        match name {
            "address" => return self.look(&[&args[0]], after, |_, v| v[0][1].clone()),
            "keep" => return self.look(&[&args[0]], after, |_, _| nothing()),
            "scratch" => return i32_(SCRATCH),
            "bytes" => return E::Multi(self.all(args, after)),
            _ => {}
        }
        let o = match name {
            "load" => mem::load(ValTy::I32),
            "load64" => mem::load(ValTy::I64),
            "load_byte" => mem::LOAD_BYTE,
            "store" => mem::store(ValTy::I32),
            "store64" => mem::store(ValTy::I64),
            "store_float" => mem::store(ValTy::F32),
            "store_byte" => mem::STORE_BYTE,
            "copy" => mem::COPY,
            "pages" => mem::SIZE,
            "grow" => mem::GROW,
            "top" => mem::GLOBAL_GET,
            "set_top" => mem::GLOBAL_SET,
            "trap" => mem::UNREACHABLE,
            _ => unreachable!("no instruction {name}"),
        };
        E::Mem(o, 0, self.all(args, after))
    }

    fn builtin(&mut self, name: &str, args: &'a [TExpr], e: &TExpr, after: &Set) -> E {
        match name {
            "len" => return self.look(&[&args[0]], after, |_, v| v[0][2].clone()),
            "byte" => {
                let block = self.func.local(ValTy::I32);
                let value = self.func.local(ValTy::I32);
                let p = E::Local(block);
                let n = self.expr(&args[0], after);
                if let E::Const(Const::I32(n)) = n {
                    let at = self.b.constant(&[n as u8]);
                    return E::Multi(vec![i32_(0), i32_(at), i32_(1)]);
                }
                let lets = vec![
                    (vec![value], n),
                    (vec![block], self.b.runtime("alloc!", vec![i32_(ITEMS + 1)])),
                    (vec![], E::Mem(mem::store(ValTy::I32), 8, vec![p.clone(), i32_(1)])),
                    (vec![], E::Mem(mem::STORE_BYTE, ITEMS as u32, vec![p.clone(), E::Local(value)])),
                ];
                return wrap(lets, E::Multi(vec![p.clone(), add(p, ITEMS), i32_(1)]));
            }
            "slice" => {
                let ty = self.ty(&args[0].ty);
                let x = self.func.new_locals(&[ValTy::I32; 3]);
                let before = self.after(after, &args[1..]);
                let value = self.expr(&args[0], &before);
                let mut clip = vec![E::Local(x[2])];
                clip.extend(self.all(&args[1..], after));
                let at = self.func.new_locals(&[ValTy::I32; 2]);
                let size = self.b.item_size(&ty);
                let from = E::Local(at[0]);
                let from = if size == 1 { from } else { op2(0x6c, from, i32_(size)) };
                let lets = vec![(x.clone(), value), (at.clone(), self.b.runtime("clip", clip))];
                let start = op2(0x6a, E::Local(x[1]), from);
                return wrap(lets, E::Multi(vec![E::Local(x[0]), start, E::Local(at[1])]));
            }
            _ => {}
        }
        let ty = self.val(&args[0].ty);
        let float = matches!(ty, ValTy::F32 | ValTy::F64);
        match name {
            "i32" | "i64" | "f32" | "f64" => {
                let a = self.expr(&args[0], after);
                match op::convert(ty, self.val(&e.ty)) {
                    Some(o) => op1(o, a),
                    None => a,
                }
            }
            "abs" if !float => self.name(&args[0], after, |_, x| {
                let x = E::Local(x[0]);
                let negative = op2(op::binary("<", ty), x.clone(), zero(ty));
                if_(negative, op2(op::sub(ty), zero(ty), x.clone()), x)
            }),
            "min" | "max" if !float => {
                let before = self.after(after, &args[1..]);
                self.name(&args[0], &before, |l, x| {
                    let x = E::Local(x[0]);
                    l.name(&args[1], after, |_, y| {
                        let y = E::Local(y[0]);
                        let first = op2(op::binary(if name == "min" { "<" } else { ">" }, ty), x.clone(), y.clone());
                        if_(first, x, y)
                    })
                })
            }
            _ => {
                let o = op::builtin(name, ty);
                let mut v = self.all(args, after);
                match v.len() {
                    2 => {
                        let b = v.pop().unwrap();
                        op2(o, v.remove(0), b)
                    }
                    _ => op1(o, v.remove(0)),
                }
            }
        }
    }
}

fn wrap(lets: Vec<(Vec<Local>, E)>, body: E) -> E {
    lets.into_iter().rev().fold(body, |body, (at, value)| let_(at, value, body))
}

/// Whether the pattern names anything.
fn binds(p: &TPat) -> bool {
    match p {
        TPat::Bind(_) => true,
        TPat::Any | TPat::Number(..) | TPat::Bool(_) | TPat::Or(_) => false,
        TPat::Tuple(parts) | TPat::Case(_, parts) => parts.iter().any(binds),
        TPat::Text(_, rest) => rest.as_deref().is_some_and(binds),
        TPat::List(items, rest) => items.iter().any(binds) || rest.as_deref().is_some_and(binds),
    }
}

/// The values as they are stored, if all are known.
fn constant_bytes(values: &[E]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for v in values {
        match v {
            E::Const(Const::I32(v)) => out.extend(v.to_le_bytes()),
            E::Const(Const::I64(v)) => out.extend(v.to_le_bytes()),
            E::Const(Const::F32(v)) => out.extend(v.to_le_bytes()),
            E::Const(Const::F64(v)) => out.extend(v.to_le_bytes()),
            E::Multi(parts) => out.extend(constant_bytes(parts)?),
            _ => return None,
        }
    }
    Some(out)
}

/// Types that are always the same values, wherever they are used.
pub fn flatten(ty: &Ty) -> Vec<ValTy> {
    match ty {
        Ty::I32 | Ty::Bool => vec![ValTy::I32],
        Ty::I64 => vec![ValTy::I64],
        Ty::F32 => vec![ValTy::F32],
        Ty::F64 => vec![ValTy::F64],
        Ty::Tuple(parts) => parts.iter().flat_map(flatten).collect(),
        _ => unreachable!("not a plain type"),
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
