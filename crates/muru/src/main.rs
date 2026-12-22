//! The command line: `muru run`, `build`, `check`, `wat`, `types` and `lsp`.

mod lsp;

use murulang::types::{FnTy, Ty};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use wasmtime::{Config, Engine, Linker, Module, Store, Val};
use wasmtime_wasi::p1::{self, WasiP1Ctx};
use wasmtime_wasi::{FsPerms, I32Exit, WasiCtxBuilder};

const USAGE: &str = "\
muru: compile and run Murulang programs

  muru run FILE.muru [ARGS...]            run a program that has `main!`, as a command
  muru run FILE.muru [FUNCTION ARGS...]   work out `main`, or another exported function
  muru build FILE.muru [-o OUT.wasm]      compile to WebAssembly
  muru check FILE.muru                    look for errors only
  muru wat FILE.muru                      show the WebAssembly as text
  muru types FILE.wasm                    show what a compiled module exports
  muru lsp                                language server for editors, over stdin and stdout";

fn main() -> ExitCode {
    // Deeply nested programs need more stack than the main thread has.
    let work = std::thread::Builder::new().stack_size(256 << 20).spawn(start);
    work.expect("a thread").join().unwrap_or(ExitCode::FAILURE)
}

fn start() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["run", file, ref rest @ ..] => match run(file, rest) {
            Ok(code) => return code,
            Err(e) => Err(e),
        },
        ["build", file] => build(file, &Path::new(file).with_extension("wasm")),
        ["build", file, "-o", out] | ["build", "-o", out, file] => build(file, Path::new(out)),
        ["check", file] => compile(file).map(|_| ()),
        ["wat", file] => compile(file).map(|o| print!("{}", o.wat())),
        ["types", file] => types(file),
        ["lsp"] | ["lsp", "--stdio"] => lsp::serve().map_err(|e| e.to_string()),
        ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        ["--version" | "-V"] => {
            println!("muru {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        // A file that starts with `#!/usr/bin/env muru`
        [file, ref rest @ ..] if Path::new(file).is_file() => match run(file, rest) {
            Ok(code) => return code,
            Err(e) => Err(e),
        },
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn compile(file: &str) -> Result<murulang::Output, String> {
    let source = std::fs::read_to_string(file).map_err(|e| format!("can't read {file}: {e}"))?;
    let folder = Path::new(file).parent().map(PathBuf::from).unwrap_or_default();
    let show =
        |ds: &[murulang::diag::Diag]| ds.iter().map(|d| d.render(file, &source)).collect::<Vec<_>>().join("\n\n");
    let out = murulang::compile(&source, &|name| std::fs::read(folder.join(name)).ok()).map_err(|e| show(&e))?;
    if !out.warnings.is_empty() {
        eprintln!("{}\n", show(&out.warnings));
    }
    Ok(out)
}

fn build(file: &str, out: &Path) -> Result<(), String> {
    let wasm = compile(file)?.wasm;
    if out == Path::new(file) {
        return Err(format!("{file} would overwrite itself"));
    }
    std::fs::write(out, &wasm).map_err(|e| format!("can't write {}: {e}", out.display()))?;
    println!("{}: {} bytes", out.display(), wasm.len());
    Ok(())
}

fn types(file: &str) -> Result<(), String> {
    let bytes = std::fs::read(file).map_err(|e| format!("can't read {file}: {e}"))?;
    for (name, ty) in murulang::exports(&bytes)? {
        println!("{name} : {ty}");
    }
    Ok(())
}

fn run(file: &str, args: &[&str]) -> Result<ExitCode, String> {
    let out = compile(file)?;
    if let Some(need) = out.needs.iter().find(|n| n.module != WASI) {
        return Err(format!("{file} uses `{}` from `{}`, which only its host has", need.field, need.module));
    }
    let mut config = Config::new();
    config.wasm_tail_call(true);
    let engine = Engine::new(&config).map_err(|e| e.to_string())?;
    let module = Module::new(&engine, &out.wasm).map_err(|e| e.to_string())?;
    let mut linker = Linker::new(&engine);
    p1::add_to_linker_sync(&mut linker, |s| s).map_err(|e| e.to_string())?;
    let command = out.exports.iter().any(|(n, _)| n == "main!");
    let host = host(file, if command { args } else { &[] }).map_err(|e| e.to_string())?;
    let mut store = Store::new(&engine, host);
    let instance = linker.instantiate(&mut store, &module).map_err(|e| e.to_string())?;
    if command {
        let start = instance.get_typed_func::<(), ()>(&mut store, "_start").map_err(|e| e.to_string())?;
        return match start.call(&mut store, ()) {
            Ok(()) => Ok(ExitCode::SUCCESS),
            Err(e) => match e.downcast_ref::<I32Exit>() {
                Some(exit) => Ok(ExitCode::from(exit.0 as u8)),
                None => Err(stopped(e)),
            },
        };
    }
    let (function, values) = args.split_first().map_or(("main", args), |(f, rest)| (*f, rest));
    let (_, ty) = out.exports.iter().find(|(n, _)| n == function).ok_or_else(|| {
        let names: Vec<&str> = out.exports.iter().map(|(n, _)| n.as_str()).collect();
        format!("{file} doesn't export `{function}`; it exports {}", names.join(", "))
    })?;
    if !ty.params.iter().flatten().all(numbers) || !shown(&ty.result) {
        return Err(format!(
            "`{function} : {ty}` can't be run from here: numbers and bools can go in, and also text out"
        ));
    }
    let args = arguments(function, ty, values)?;
    let f = instance.get_func(&mut store, function).unwrap();
    let mut results = vec![Val::I32(0); f.ty(&store).results().len()];
    f.call(&mut store, &args, &mut results).map_err(stopped)?;
    let memory = instance.get_memory(&mut store, "memory").map_or(&[][..], |m| m.data(&store));
    println!("{}", show(&ty.result, &mut results.iter(), memory));
    Ok(ExitCode::SUCCESS)
}

const WASI: &str = "wasi_snapshot_preview1";

/// What a command sees: this program's own input, output and environment, and every file.
fn host(file: &str, args: &[&str]) -> wasmtime::Result<WasiP1Ctx> {
    let mut host = WasiCtxBuilder::new();
    host.inherit_stdio().inherit_env().arg(file).args(args);
    if let Ok(folder) = std::env::current_dir() {
        host.env("PWD", folder.to_string_lossy());
    }
    host.preopened_dir("/", "/", FsPerms::ReadWrite)?;
    Ok(host.build_p1())
}

fn stopped(e: wasmtime::Error) -> String {
    match e.downcast_ref::<wasmtime::Trap>() {
        Some(wasmtime::Trap::StackOverflow) => "the recursion went too deep and ran out of stack".to_string(),
        Some(t) => format!("the program stopped: {t}"),
        // The cause, without the places in the compiled program that come before it
        None => e.root_cause().to_string(),
    }
}

fn numbers(t: &Ty) -> bool {
    match t {
        Ty::Tuple(ts) => ts.iter().all(numbers),
        t => matches!(t, Ty::I32 | Ty::I64 | Ty::F32 | Ty::F64 | Ty::Bool),
    }
}

/// What `show` can write
fn shown(t: &Ty) -> bool {
    match t {
        Ty::Tuple(ts) => ts.iter().all(shown),
        t => *t == Ty::Bytes || numbers(t),
    }
}

/// Arguments are given flat: a pair takes two.
fn arguments(function: &str, ty: &FnTy, values: &[&str]) -> Result<Vec<Val>, String> {
    let mut wanted = Vec::new();
    for p in ty.params.iter().flatten() {
        parts(p, &mut wanted);
    }
    if wanted.len() != values.len() {
        return Err(format!("`{function} : {ty}` needs {} values, but {} were given", wanted.len(), values.len()));
    }
    wanted
        .iter()
        .zip(values)
        .map(|(t, v)| {
            let value = match t {
                Ty::I32 => v.parse().ok().map(Val::I32),
                Ty::I64 => v.parse().ok().map(Val::I64),
                Ty::F32 => v.parse::<f32>().ok().map(|v| Val::F32(v.to_bits())),
                Ty::F64 => v.parse::<f64>().ok().map(|v| Val::F64(v.to_bits())),
                _ => v.parse::<bool>().ok().map(|v| Val::I32(v as i32)),
            };
            value.ok_or_else(|| format!("`{v}` isn't a valid {t}"))
        })
        .collect()
}

fn parts<'a>(t: &'a Ty, out: &mut Vec<&'a Ty>) {
    match t {
        Ty::Tuple(ts) => ts.iter().for_each(|t| parts(t, out)),
        t => out.push(t),
    }
}

fn show(ty: &Ty, values: &mut std::slice::Iter<Val>, memory: &[u8]) -> String {
    match ty {
        Ty::Tuple(ts) => {
            format!("({})", ts.iter().map(|t| show(t, values, memory)).collect::<Vec<_>>().join(", "))
        }
        Ty::Bytes => {
            // The block that holds it, then where it is and how long
            values.next();
            let mut number = || values.next().and_then(Val::i32).unwrap() as u32 as usize;
            let (at, length) = (number(), number());
            format!("{:?}", String::from_utf8_lossy(&memory[at..at + length]))
        }
        _ => match values.next().unwrap() {
            Val::I32(v) if *ty == Ty::Bool => (*v != 0).to_string(),
            Val::I32(v) => v.to_string(),
            Val::I64(v) => v.to_string(),
            Val::F32(v) => f32::from_bits(*v).to_string(),
            Val::F64(v) => f64::from_bits(*v).to_string(),
            _ => unreachable!("Murulang only returns numbers"),
        },
    }
}
