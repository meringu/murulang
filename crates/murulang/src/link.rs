//! Brings functions from other compiled modules into this one.

use crate::ir::{Body, E, FnId, Func, if_, let_, op1, op2};
use crate::wasm::{Code, Instr, Module, ValTy, op};

/// Adds `name` and everything it calls to `funcs`. `placed` remembers where this module's functions already are.
pub fn link(
    module: &Module,
    prefix: &str,
    name: &str,
    placed: &mut [Option<FnId>],
    funcs: &mut Vec<Func>,
) -> Option<FnId> {
    let start = module.funcs.iter().position(|f| f.export.as_deref() == Some(name))?;
    let mut queue = vec![start];
    let mut added = Vec::new();
    while let Some(i) = queue.pop() {
        if placed[i].is_some() {
            continue;
        }
        let code = &module.funcs[i];
        placed[i] = Some(funcs.len());
        added.push(i);
        let mut locals = code.params.clone();
        locals.extend(&code.locals);
        funcs.push(Func {
            name: format!("{prefix}.{}", code.export.clone().unwrap_or(format!("f{i}"))),
            params: code.params.len(),
            locals,
            results: code.results.clone(),
            body: Body::Raw(vec![]),
            export: None,
        });
        queue.extend(code.body.iter().filter_map(|i| match i {
            Instr::Call(f) | Instr::ReturnCall(f) => Some(*f),
            _ => None,
        }));
    }
    for i in added {
        let code = &module.funcs[i];
        let mut body = code.body.clone();
        for instr in &mut body {
            if let Instr::Call(f) | Instr::ReturnCall(f) = instr {
                *f = placed[*f].unwrap();
            }
        }
        let func = &mut funcs[placed[i].unwrap()];
        // Read back as an expression, a function can be inlined and optimised like one written here.
        func.body = match lift(module, code, &body, &mut func.locals) {
            Some(e) => Body::Ir(e),
            None => Body::Raw(body),
        };
    }
    placed[start]
}

/// Turns stack code back into an expression. None for loops, and anything else the compiler doesn't write that way.
fn lift(module: &Module, code: &Code, body: &[Instr], locals: &mut Vec<ValTy>) -> Option<E> {
    let mut l = Lift { module, original: &code.body, body, at: 0, locals };
    let map: Vec<usize> = (0..l.locals.len()).collect();
    let e = l.block(map, code.results.len())?;
    (l.at == body.len()).then_some(e)
}

struct Lift<'a> {
    module: &'a Module,
    /// The same code, with the module's own function numbers.
    original: &'a [Instr],
    body: &'a [Instr],
    at: usize,
    locals: &'a mut Vec<ValTy>,
}

impl Lift<'_> {
    /// Reads up to the `else` or `end` that closes this block. `map` says which new local each old one is now: an old
    /// local may be set many times, a new one is named once.
    fn block(&mut self, mut map: Vec<usize>, results: usize) -> Option<E> {
        let mut stack: Vec<E> = Vec::new();
        let mut lets: Vec<(Vec<usize>, E)> = Vec::new();
        while let Some(i) = self.body.get(self.at) {
            if matches!(i, Instr::Else | Instr::End) {
                break;
            }
            self.at += 1;
            match i {
                Instr::Const(c) => stack.push(E::Const(*c)),
                Instr::Get(l) => stack.push(E::Local(map[*l as usize])),
                Instr::Set(l) | Instr::Tee(l) => {
                    let value = stack.pop()?;
                    let l = *l as usize;
                    let new = self.fresh(self.locals[l]);
                    map[l] = new;
                    lets.push((vec![new], value));
                    if matches!(i, Instr::Tee(_)) {
                        stack.push(E::Local(new));
                    }
                }
                Instr::Op(o) => {
                    let b = stack.pop()?;
                    let e = if op::info(*o).operands == 1 { op1(*o, b) } else { op2(*o, stack.pop()?, b) };
                    stack.push(e);
                }
                Instr::Select => {
                    let c = test(stack.pop()?);
                    let b = stack.pop()?;
                    let a = stack.pop()?;
                    stack.push(if_(c, a, b));
                }
                Instr::Call(f) => {
                    let Instr::Call(original) = self.original[self.at - 1] else { return None };
                    let callee = &self.module.funcs[original];
                    let args = stack.split_off(stack.len().checked_sub(callee.params.len())?);
                    self.push(E::Call(*f, args), &callee.results, &mut stack, &mut lets);
                }
                Instr::If(tys) => {
                    let c = test(stack.pop()?);
                    let yes = self.block(map.clone(), tys.len())?;
                    if self.body.get(self.at) != Some(&Instr::Else) {
                        return None;
                    }
                    self.at += 1;
                    let no = self.block(map.clone(), tys.len())?;
                    if self.body.get(self.at) != Some(&Instr::End) {
                        return None;
                    }
                    self.at += 1;
                    self.push(if_(c, yes, no), tys, &mut stack, &mut lets);
                }
                _ => return None,
            }
        }
        if stack.len() != results {
            return None;
        }
        let out = if results == 1 { stack.pop()? } else { E::Multi(stack) };
        Some(lets.into_iter().rev().fold(out, |body, (locals, value)| let_(locals, value, body)))
    }

    fn push(&mut self, e: E, results: &[ValTy], stack: &mut Vec<E>, lets: &mut Vec<(Vec<usize>, E)>) {
        if results.len() == 1 {
            stack.push(e);
            return;
        }
        let new: Vec<usize> = results.iter().map(|t| self.fresh(*t)).collect();
        stack.extend(new.iter().map(|l| E::Local(*l)));
        lets.push((new, e));
    }

    fn fresh(&mut self, ty: ValTy) -> usize {
        self.locals.push(ty);
        self.locals.len() - 1
    }
}

/// `if` in WebAssembly takes any number; here a condition is 0 or 1.
fn test(e: E) -> E {
    if crate::opt::is_bool(&e) { e } else { op2(0x47, e, E::Const(crate::ir::Const::I32(0))) }
}
