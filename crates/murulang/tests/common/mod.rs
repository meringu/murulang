//! Runs compiled programs in Wasmtime.

use wasmtime::{Config, Engine, Instance, Module, Store, Val};

pub type Outcome = Result<Vec<String>, String>;

pub struct Runner(Engine);

impl Runner {
    pub fn new() -> Self {
        let mut config = Config::new();
        config.wasm_tail_call(true);
        Runner(Engine::new(&config).unwrap())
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

pub fn compile(source: &str, optimise: bool) -> murulang::Output {
    murulang::compile_with(source, &|_| None, optimise)
        .unwrap_or_else(|e| panic!("{}", e.iter().map(|d| d.render("test", source) + "\n").collect::<String>()))
}
