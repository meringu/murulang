//! The command line: `muru run`, `build`, `check`, `wat`, `types` and `lsp`.

mod lsp;

use murulang::types::{FnTy, Ty};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use wasmtime::{Config, Engine, Instance, Module, Store, Val};

const USAGE: &str = "\
muru: compile and run Murulang programs

  muru run FILE.muru [FUNCTION ARGS...]   run `main`, or another exported function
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
        ["run", file] => run(file, "main", &[]),
        ["run", file, function, ref values @ ..] => run(file, function, values),
        ["build", file] => build(file, &Path::new(file).with_extension("wasm")),
        ["build", file, "-o", out] | ["build", "-o", out, file] => build(file, Path::new(out)),
        ["check", file] => compile(file).map(|_| ()),
        ["wat", file] => compile(file).map(|o| print!("{}", o.wat)),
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
    let show = |ds: &[murulang::diag::Diag]| {
        ds.iter().map(|d| d.render(file, &source)).collect::<Vec<_>>().join("\n\n")
    };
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

fn run(file: &str, function: &str, values: &[&str]) -> Result<(), String> {
    let out = compile(file)?;
    let (_, ty) = out.exports.iter().find(|(n, _)| n == function).ok_or_else(|| {
        let names: Vec<&str> = out.exports.iter().map(|(n, _)| n.as_str()).collect();
        format!("{file} doesn't export `{function}`; it exports {}", names.join(", "))
    })?;
    let args = arguments(function, ty, values)?;
    let mut config = Config::new();
    config.wasm_tail_call(true);
    let engine = Engine::new(&config).map_err(|e| e.to_string())?;
    let module = Module::new(&engine, &out.wasm).map_err(|e| e.to_string())?;
    let mut store = Store::new(&engine, ());
    let instance = Instance::new(&mut store, &module, &[]).map_err(|e| e.to_string())?;
    let f = instance.get_func(&mut store, function).unwrap();
    let mut results = vec![Val::I32(0); f.ty(&store).results().len()];
    f.call(&mut store, &args, &mut results).map_err(|e| match e.downcast_ref::<wasmtime::Trap>() {
        Some(wasmtime::Trap::StackOverflow) => "the recursion went too deep and ran out of stack".to_string(),
        Some(t) => format!("the program stopped: {t}"),
        None => e.to_string(),
    })?;
    println!("{}", show(&ty.result, &mut results.iter()));
    Ok(())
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

fn show(ty: &Ty, values: &mut std::slice::Iter<Val>) -> String {
    match ty {
        Ty::Tuple(ts) => format!("({})", ts.iter().map(|t| show(t, values)).collect::<Vec<_>>().join(", ")),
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
