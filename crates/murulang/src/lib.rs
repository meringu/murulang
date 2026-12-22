//! The Murulang compiler: source text in, a WebAssembly module out.

pub mod analysis;
pub mod ast;
mod cases;
mod check;
mod codegen;
pub mod diag;
pub mod highlight;
pub mod ir;
pub mod lexer;
mod link;
mod load;
mod lower;
mod opt;
pub mod parser;
pub mod parts;
pub mod shape;
pub mod std_modules;
pub mod tape;
pub mod types;
pub mod wasm;

use diag::Diag;
use load::Loader;
use types::FnTy;

pub use check::BUILTINS;

pub struct Output {
    pub wasm: Vec<u8>,
    module: wasm::Module,
    pub exports: Vec<(String, FnTy)>,
    /// What the program asks its host for: the module, the function and its type in WebAssembly.
    pub needs: Vec<Need>,
    pub warnings: Vec<Diag>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Need {
    pub module: String,
    pub field: String,
}

/// Compiles one source file. `files` finds the ones it imports, by their path from the folder of this one. The
/// libraries that come with Murulang are found without it.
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
    let mut loader = Loader::new(files);
    loader.trim(source);
    let (imports, errors) = loader.imports(&program, "");
    if !errors.is_empty() {
        return Err(errors);
    }
    if program.equations.iter().any(|e| e.name == "main!") {
        // What starts a program with arguments.
        loader.module("std/process", "").unwrap_or_else(|e| panic!("{e}"));
    }
    let mut world = loader.world;
    let (root, warnings) = check::check(&program, "", &mut world, &imports, false).0?;
    let lowered = lower::lower(&world, root).map_err(|e| vec![e])?;
    let mut funcs = lowered.funcs;
    if optimise {
        opt::optimise(&mut funcs);
    }
    let exports: Vec<(String, FnTy)> =
        world.fns.iter().filter(|f| f.module == root && f.exported).map(|f| (f.name.clone(), f.ty.clone())).collect();
    // Another module can link in what is pure and works on plain numbers.
    let interface = exports
        .iter()
        .filter(|(_, t)| !t.effect && t.params.iter().flatten().chain([&t.result]).all(load::plain))
        .map(|(n, t)| format!("{n} : {t}\n"))
        .collect();
    let module = codegen::generate(&funcs, lowered.data, lowered.data_start, interface);
    let mut needs: Vec<Need> = Vec::new();
    for i in &module.imports {
        let need = Need { module: i.module.clone(), field: i.field.clone() };
        if !needs.contains(&need) {
            needs.push(need);
        }
    }
    Ok(Output { wasm: module.encode(), module, exports, needs, warnings })
}

impl Output {
    /// The compiled module as text.
    pub fn wat(&self) -> String {
        self.module.wat()
    }
}

/// The exports of a compiled module, with their types.
pub fn exports(wasm: &[u8]) -> Result<Vec<(String, FnTy)>, String> {
    load::interface(&wasm::Module::decode(wasm)?)
}
