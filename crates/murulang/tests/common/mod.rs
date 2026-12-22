//! Runs compiled programs in Wasmtime.

// Each test uses a part of this.
#![allow(dead_code)]

use wasmtime::{Config, Engine, Instance, Module, Store, Val};

pub type Outcome = Result<Vec<String>, String>;

pub struct Runner(Engine);

impl Runner {
    pub fn new() -> Self {
        let mut config = Config::new();
        config.wasm_tail_call(true);
        Runner(Engine::new(&config).unwrap())
    }

    /// Whether a host would load it
    pub fn check(&self, out: &murulang::Output, name: &str) {
        Module::validate(&self.0, &out.wasm).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    }

    /// Calls an export and returns its results as text. NaN is always `NaN`, whatever its bits.
    pub fn call(&self, wasm: &[u8], name: &str, args: &[Val]) -> Outcome {
        let module = Module::new(&self.0, wasm).unwrap_or_else(|e| panic!("invalid module: {e:?}"));
        let mut store = Store::new(&self.0, ());
        let instance = Instance::new(&mut store, &module, &[]).unwrap();
        let f = instance.get_func(&mut store, name).unwrap_or_else(|| panic!("no export {name}"));
        let mut out = vec![Val::I32(0); f.ty(&store).results().len()];
        f.call(&mut store, args, &mut out)
            .map_err(|e| e.downcast_ref::<wasmtime::Trap>().map_or(e.to_string(), |t| t.to_string()))?;
        Ok(out
            .iter()
            .map(|v| match v {
                Val::I32(v) => v.to_string(),
                Val::I64(v) => v.to_string(),
                Val::F32(v) => format!("{:?}", f32::from_bits(*v)),
                Val::F64(v) => format!("{:?}", f64::from_bits(*v)),
                _ => unreachable!(),
            })
            .collect())
    }
}

impl Runner {
    /// What `main` is, written the way a program would write it.
    pub fn main(&self, out: &murulang::Output) -> String {
        use murulang::types::Ty;
        fn show(ty: &Ty, values: &mut std::vec::IntoIter<Val>, memory: &[u8]) -> String {
            if let Ty::Tuple(ts) = ty {
                let parts: Vec<String> = ts.iter().map(|t| show(t, values, memory)).collect();
                return format!("({})", parts.join(", "));
            }
            match values.next().unwrap() {
                Val::I32(_) if *ty == Ty::Bytes => {
                    let mut number = || values.next().unwrap().unwrap_i32() as usize;
                    let (at, length) = (number(), number());
                    format!("{:?}", String::from_utf8_lossy(&memory[at..at + length]))
                }
                Val::I32(v) if *ty == Ty::Bool => (v != 0).to_string(),
                Val::I32(v) => v.to_string(),
                Val::I64(v) => v.to_string(),
                Val::F32(v) => f32::from_bits(v).to_string(),
                Val::F64(v) => f64::from_bits(v).to_string(),
                _ => unreachable!(),
            }
        }
        let module = Module::new(&self.0, &out.wasm).unwrap();
        let mut store = Store::new(&self.0, ());
        let instance = Instance::new(&mut store, &module, &[]).unwrap();
        let f = instance.get_func(&mut store, "main").unwrap();
        let mut values = vec![Val::I32(0); f.ty(&store).results().len()];
        f.call(&mut store, &[], &mut values).unwrap();
        let memory = instance.get_memory(&mut store, "memory").map_or(&[][..], |m| m.data(&store));
        let ty = &out.exports.iter().find(|e| e.0 == "main").unwrap().1.result;
        show(ty, &mut values.into_iter(), memory)
    }
}

pub fn compile(source: &str, optimise: bool) -> murulang::Output {
    murulang::compile_with(source, &|_| None, optimise)
        .unwrap_or_else(|e| panic!("{}", e.iter().map(|d| d.render("test", source) + "\n").collect::<String>()))
}

/// What a command left behind.
#[derive(Debug, PartialEq)]
pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Runner {
    /// Runs a command to its end. `folder` is what it sees as `/`. Every block of memory has to be free by then, unless
    /// the command left early.
    pub fn command(&self, out: &murulang::Output, args: &[&str], input: &[u8], folder: &std::path::Path) -> Ran {
        use wasmtime_wasi::p2::pipe::{MemoryInputPipe, MemoryOutputPipe};
        let (stdout, stderr) = (MemoryOutputPipe::new(1 << 24), MemoryOutputPipe::new(1 << 20));
        let mut wasi = wasmtime_wasi::WasiCtxBuilder::new();
        wasi.args(&[&["test"], args].concat())
            .env("PWD", "/")
            .stdin(MemoryInputPipe::new(input.to_vec()))
            .stdout(stdout.clone())
            .stderr(stderr.clone())
            .preopened_dir(folder, "/", wasmtime_wasi::FsPerms::ReadWrite)
            .unwrap();
        // A second folder that is open at the start, inside of the first
        if folder.join("open").is_dir() {
            wasi.preopened_dir(folder.join("open"), "/open", wasmtime_wasi::FsPerms::ReadWrite).unwrap();
        }
        let wasi = wasi.build_p1();
        let module = Module::new(&self.0, &out.wasm).unwrap_or_else(|e| panic!("invalid module: {e:?}\n{}", out.wat()));
        let mut linker = wasmtime::Linker::new(&self.0);
        wasmtime_wasi::p1::add_to_linker_sync(&mut linker, |s| s).unwrap();
        let mut store = Store::new(&self.0, wasi);
        let instance = linker.instantiate(&mut store, &module).unwrap();
        let start = instance.get_typed_func::<(), ()>(&mut store, "_start").unwrap();
        let mut err = String::new();
        let code = match start.call(&mut store, ()) {
            Ok(()) => {
                if let Some(memory) = instance.get_memory(&mut store, "memory") {
                    check_memory(memory.data(&store), &out.wat());
                }
                0
            }
            Err(e) => match e.downcast_ref::<wasmtime_wasi::I32Exit>() {
                Some(e) => e.0,
                None => {
                    err = e.downcast_ref::<wasmtime::Trap>().map_or(format!("{e:?}"), |t| t.to_string());
                    134
                }
            },
        };
        let text = |p: MemoryOutputPipe| String::from_utf8_lossy(&p.contents()).into_owned();
        Ran { code, out: text(stdout), err: text(stderr) + &err }
    }
}

/// Every block that was made has to be in a list of free ones, once.
fn check_memory(memory: &[u8], wat: &str) {
    let word = |at: usize| u32::from_le_bytes(memory[at..at + 4].try_into().unwrap()) as usize;
    let Some((_, rest)) = wat.split_once("(global (mut i32) (i32.const ") else { return };
    let start: usize = rest.split(')').next().unwrap().parse().unwrap();
    let mut blocks = Vec::new();
    for class in 4..31 {
        let mut at = word(class * 4);
        while at != 0 {
            assert_eq!(word(at + 4), class, "a damaged block");
            assert!(!blocks.contains(&(at, 1 << class)), "a block was let go twice");
            blocks.push((at, 1usize << class));
            at = word(at);
        }
    }
    blocks.sort();
    let mut end = start;
    for (at, size) in blocks {
        assert_eq!(at, end, "a block was never let go: its first bytes are {:?}", &memory[end..end + 32]);
        end = at + size;
    }
    if end + 8 <= memory.len() {
        assert_eq!(word(end + 4), 0, "the last block was never let go: {:?}", &memory[end..end + 32]);
    }
}
