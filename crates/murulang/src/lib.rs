//! The Murulang compiler: source text in, a WebAssembly module out.

pub mod analysis;
pub mod ast;
mod cases;
mod check;
mod codegen;
pub mod diag;
pub mod highlight;
mod ir;
pub mod lexer;
mod link;
mod opt;
pub mod parser;
pub mod shape;
pub mod std_modules;
pub mod tape;
pub mod types;
pub mod wasm;

use check::{FnRef, ModuleTypes};
use diag::Diag;
use std::collections::HashMap;
use types::{FnTy, Ty};

pub use check::BUILTINS;

pub struct Output {
    pub wasm: Vec<u8>,
    /// The same module as text.
    pub wat: String,
    pub exports: Vec<(String, FnTy)>,
    pub warnings: Vec<Diag>,
}

/// Compiles one source file. `files` finds imported modules by the name in the `import` line; the libraries that come
/// with Murulang are found without it.
pub fn compile(source: &str, files: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Output, Vec<Diag>> {
    compile_with(source, files, true)
}

/// `optimise: false` is for checking that the optimiser doesn't change results.
pub fn compile_with(
    source: &str,
    files: &dyn Fn(&str) -> Option<Vec<u8>>,
    optimise: bool,
) -> Result<Output, Vec<Diag>> {
    let program = parser::parse(source)?;
    let (modules, types, errors) = load_imports(&program, files);
    if !errors.is_empty() {
        return Err(errors);
    }
    let checked = check::check(&program, &types)?;

    let mut funcs = lower(&checked, &modules, &types);
    if optimise {
        opt::optimise(&mut funcs);
    }
    let exports: Vec<(String, FnTy)> =
        checked.fns.iter().filter(|f| f.exported).map(|f| (f.name.clone(), f.ty.clone())).collect();
    let interface = exports.iter().map(|(n, t)| format!("{n} : {t}\n")).collect();
    let module = codegen::generate(&funcs, interface);
    Ok(Output { wasm: module.encode(), wat: module.wat(), exports, warnings: checked.warnings })
}

/// The program's functions as expressions, in the checker's order, then the imported ones they use.
fn lower(checked: &check::Checked, modules: &[wasm::Module], types: &[ModuleTypes]) -> Vec<ir::Func> {
    // This file's functions come first, then the imported ones they use.
    let mut wanted = Vec::new();
    for f in &checked.fns {
        for case in &f.cases {
            case.guard.iter().chain([&case.body]).for_each(|e| imports(e, &mut wanted));
        }
    }
    let mut linked = Vec::new();
    let mut placed: Vec<Vec<Option<usize>>> = modules.iter().map(|m| vec![None; m.funcs.len()]).collect();
    // `link` numbers functions by their place in the list, so it starts with blanks for this file's own.
    let blank = ir::Func {
        name: String::new(),
        params: 0,
        locals: vec![],
        results: vec![],
        body: ir::Body::Raw(vec![]),
        export: None,
    };
    linked.resize(checked.fns.len(), blank);
    let mut ids = HashMap::new();
    for r in wanted {
        if let FnRef::Import(m, name) = &r {
            let id = link::link(&modules[*m], &types[*m].name, name, &mut placed[*m], &mut linked);
            ids.insert(r, id.expect("the checker found this export"));
        }
    }
    let mut funcs: Vec<ir::Func> = checked.fns.iter().map(|f| ir::lower(f, &ids)).collect();
    funcs.extend(linked.drain(checked.fns.len()..));
    funcs
}

/// Reads the modules a program imports. Those that fail are left out.
fn load_imports(
    program: &ast::Program,
    files: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> (Vec<wasm::Module>, Vec<ModuleTypes>, Vec<Diag>) {
    let mut errors = Vec::new();
    let mut modules = Vec::new();
    let mut types: Vec<ModuleTypes> = Vec::new();
    for i in &program.imports {
        let fail = |message: String| Diag::error(i.span, message);
        if types.iter().any(|m| m.name == i.name) {
            errors.push(fail(format!("another import is already called `{}`", i.name)));
            continue;
        }
        let Some(bytes) = files(&i.file).or_else(|| std_modules::compiled(&i.file)) else {
            let names: Vec<String> = std_modules::ALL.iter().map(|m| format!("`{}.wasm`", m.0)).collect();
            errors.push(
                fail(format!("can't find the module `{}`", i.file))
                    .help(format!("the libraries that come with Murulang are {}", names.join(", "))),
            );
            continue;
        };
        match wasm::Module::decode(&bytes).and_then(|m| Ok((interface(&m)?, m))) {
            Ok((exports, module)) => {
                types.push(ModuleTypes { name: i.name.clone(), exports: exports.into_iter().collect() });
                modules.push(module);
            }
            Err(e) => errors.push(fail(format!("can't import `{}`: {e}", i.file))),
        }
    }
    (modules, types, errors)
}

/// The exports of a compiled module, with their types.
pub fn exports(wasm: &[u8]) -> Result<Vec<(String, FnTy)>, String> {
    interface(&wasm::Module::decode(wasm)?)
}

fn interface(module: &wasm::Module) -> Result<Vec<(String, FnTy)>, String> {
    let bad = || "its list of types is damaged".to_string();
    module
        .interface
        .lines()
        .map(|line| {
            let (name, sig) = line.split_once(" : ").ok_or_else(bad)?;
            let sig = parser::parse_signature(sig).ok_or_else(bad)?;
            let params = match &sig.params {
                Some(p) => Some(p.iter().map(plain_type).collect::<Option<Vec<_>>>().ok_or_else(bad)?),
                None => None,
            };
            let ty = FnTy { params, result: plain_type(&sig.result).ok_or_else(bad)? };
            let func = module.funcs.iter().find(|f| f.export.as_deref() == Some(name)).ok_or_else(bad)?;
            let params: Vec<_> = ty.params.iter().flatten().flat_map(ir::flatten).collect();
            if func.params != params || func.results != ir::flatten(&ty.result) {
                return Err(bad());
            }
            Ok((name.to_string(), ty))
        })
        .collect()
}

fn plain_type(t: &ast::TypeExpr) -> Option<Ty> {
    match t {
        ast::TypeExpr::Name(n, _) => Ty::from_name(n),
        ast::TypeExpr::Tuple(parts) if parts.len() == 1 => plain_type(&parts[0]),
        ast::TypeExpr::Tuple(parts) => Some(Ty::Tuple(parts.iter().map(plain_type).collect::<Option<_>>()?)),
    }
}

fn imports(e: &check::TExpr, out: &mut Vec<FnRef>) {
    use check::TKind::*;
    let mut each = |v: &[check::TExpr]| v.iter().for_each(|e| imports(e, out));
    match &e.kind {
        Number(_) | Bool(_) | Local(_) => {}
        Call(f, args) => {
            each(args);
            if matches!(f, FnRef::Import(..)) && !out.contains(f) {
                out.push(f.clone());
            }
        }
        Builtin(_, args) | Tuple(args) => each(args),
        Negate(a) | Not(a) => imports(a, out),
        Binary(_, a, b) => {
            imports(a, out);
            imports(b, out);
        }
        If(a, b, c) => [a, b, c].into_iter().for_each(|e| imports(e, out)),
        Match(values, cases) => {
            each(values);
            for c in cases {
                c.guard.iter().chain([&c.body]).for_each(|e| imports(e, out));
            }
        }
        Block(bindings, result) => {
            bindings.iter().for_each(|(_, v)| imports(v, out));
            imports(result, out);
        }
    }
}
