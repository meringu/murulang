//! A program before it becomes WebAssembly, for tools that make something else of it. Circuits
//! (github.com/meringu/circuits) turns it into hardware.

use crate::check::{self, World};
use crate::diag::Diag;
use crate::ir::Func;
use crate::load::{Files, Loader};
use crate::types::Ty;
use crate::wasm::ValTy;
use crate::{lower, opt, parser};

/// One plain value of a parameter or a result.
#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    /// The fields that lead to it, with dots between them, such as `last.value`. The parts of a tuple are numbers, and
    /// the number of a case is `case`. Empty for a parameter or a result that is one plain value.
    pub name: String,
    pub ty: ValTy,
    /// Only 0 and 1 occur.
    pub bool: bool,
    /// For the number of a case, how many cases there are.
    pub cases: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct Export {
    pub name: String,
    /// Its place in `Parts::funcs`.
    pub func: usize,
    pub params: Vec<Vec<Port>>,
    pub result: Vec<Port>,
}

pub struct Parts {
    pub funcs: Vec<Func>,
    /// Constant text and lists, from the address `data_start`.
    pub data: Vec<u8>,
    pub data_start: i32,
    pub exports: Vec<Export>,
}

/// The optimised functions of a program. `files` finds the other files, as it does for `murulang::compile`.
pub fn parts(source: &str, files: Files) -> Result<Parts, Vec<Diag>> {
    let program = parser::parse(source)?;
    let mut loader = Loader::new(files);
    loader.trim(source);
    let (imports, errors) = loader.imports(&program, "");
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut world = loader.world;
    let (root, _) = check::check(&program, "", &mut world, &imports, false).0?;
    let mut lowered = lower::lower(&world, root).map_err(|e| vec![e])?;
    opt::optimise(&mut lowered.funcs);
    let exports = world.fns.iter().filter(|f| f.module == root && f.exported).filter_map(|f| {
        let func = lowered.funcs.iter().position(|g| g.export.as_deref() == Some(&f.name))?;
        let params = f.ty.params.iter().flatten().map(|t| ports(&world, t)).collect();
        Some(Export { name: f.name.clone(), func, params, result: ports(&world, &f.ty.result) })
    });
    let exports = exports.collect();
    Ok(Parts { funcs: lowered.funcs, data: lowered.data, data_start: lowered.data_start, exports })
}

/// The values that carry a type, in the order of `lower`.
fn ports(world: &World, ty: &Ty) -> Vec<Port> {
    let mut out = Vec::new();
    walk(world, ty, "", &mut out);
    out
}

fn walk(world: &World, ty: &Ty, name: &str, out: &mut Vec<Port>) {
    let inner = |part: &str| if name.is_empty() { part.to_string() } else { format!("{name}.{part}") };
    let mut plain = |name: String, ty, bool, cases| out.push(Port { name, ty, bool, cases });
    match ty {
        Ty::Tuple(parts) => parts.iter().enumerate().for_each(|(i, t)| walk(world, t, &inner(&i.to_string()), out)),
        Ty::Data(id, _, args) if !world.datas[*id].recursive => {
            let data = &world.datas[*id];
            if let [(_, fields)] = &data.cases[..] {
                for (i, t) in fields.iter().enumerate() {
                    let field = data.names.get(i).cloned().unwrap_or_else(|| i.to_string());
                    let field =
                        if fields.len() == 1 && data.names.is_empty() { name.to_string() } else { inner(&field) };
                    walk(world, &t.with(&data.params, args), &field, out);
                }
                return;
            }
            // Cases share their values, so those have only numbers.
            plain(inner("case"), ValTy::I32, false, Some(data.cases.len()));
            for (i, t) in lower::slots(world, ty).into_iter().enumerate() {
                plain(inner(&i.to_string()), t, false, None);
            }
        }
        Ty::Bool => plain(name.to_string(), ValTy::I32, true, None),
        ty => lower::slots(world, ty).into_iter().for_each(|t| plain(name.to_string(), t, false, None)),
    }
}
