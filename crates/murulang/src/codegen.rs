//! Expressions to stack code. Self-recursion in tail position becomes a loop.

use crate::ir::{Body, Const, E, FnId, Func, Local};
use crate::opt::{self, Facts};
use crate::wasm::{Code, Import, Instr, Memory, Module, ValTy, mem, op};
use std::collections::HashMap;

/// Generates code for everything the exports need.
pub fn generate(funcs: &[Func], data: Vec<u8>, data_start: i32, interface: String) -> Module {
    let mut order: Vec<FnId> = (0..funcs.len()).filter(|&i| funcs[i].export.is_some()).collect();
    let mut at = 0;
    while at < order.len() {
        for c in opt::calls(&funcs[order[at]]) {
            if !order.contains(&c) {
                order.push(c);
            }
        }
        at += 1;
    }
    order.sort_by_key(|&f| !matches!(funcs[f].body, Body::Host { .. }));
    let mut table: Vec<FnId> = Vec::new();
    for &f in &order {
        if let Body::Ir(e) = &funcs[f].body {
            e.visit(&mut |e| {
                if let E::Slot(f) = e
                    && !table.contains(f)
                {
                    table.push(*f);
                }
            });
        }
    }
    let mut place = vec![usize::MAX; funcs.len()];
    order.iter().enumerate().for_each(|(new, &old)| place[old] = new);
    let mut group = vec![0; funcs.len()];
    let mut shared = vec![false; funcs.len()];
    for (n, g) in opt::groups(funcs).into_iter().enumerate() {
        for &f in &g {
            group[f] = n;
            shared[f] = g.len() > 1;
        }
    }
    let facts = Facts::new(funcs);
    let mut imports = Vec::new();
    let mut memory = !data.is_empty();
    let mut codes = Vec::new();
    for &id in &order {
        let f = &funcs[id];
        let (locals, mut body) = match &f.body {
            Body::Host { module, field, .. } => {
                imports.push(Import {
                    module: module.clone(),
                    field: field.clone(),
                    name: f.name.clone(),
                    params: f.locals.clone(),
                    results: f.results.clone(),
                });
                // The host looks there for what it is given the address of.
                memory = true;
                continue;
            }
            Body::Raw(code) => (f.locals[f.params..].to_vec(), code.clone()),
            Body::Ir(e) => {
                let mut g = Gen {
                    id,
                    func: f,
                    facts: &facts,
                    table: &table,
                    group: &group,
                    mutual: shared[id],
                    out: Vec::new(),
                    place: (0..f.params).map(|p| (p, p as u32)).collect(),
                    slots: Vec::new(),
                    free: Vec::new(),
                    depth: 0,
                    total: None,
                };
                g.function(e);
                (g.slots, g.out)
            }
        };
        for i in &mut body {
            match i {
                Instr::Call(f) | Instr::ReturnCall(f) => *f = place[*f],
                Instr::Mem(o, _) => memory |= mem::uses_memory(*o),
                _ => {}
            }
        }
        codes.push(Code {
            name: f.name.clone(),
            params: f.locals[..f.params].to_vec(),
            results: f.results.clone(),
            locals,
            body,
            export: f.export.clone(),
        });
    }
    let table = table.into_iter().map(|f| place[f]).collect();
    let memory = memory.then_some(Memory { start: data_start, data });
    Module { imports, funcs: codes, memory, table, interface }
}

struct Gen<'a> {
    id: FnId,
    func: &'a Func,
    facts: &'a Facts,
    /// The functions that the host calls by their place here.
    table: &'a [FnId],
    group: &'a [usize],
    /// Whether other functions are part of this one's recursion.
    mutual: bool,
    out: Vec<Instr>,
    place: HashMap<Local, u32>,
    /// The types of the locals after the parameters.
    slots: Vec<ValTy>,
    free: Vec<(ValTy, u32)>,
    /// How many `if`s the loop's start is away.
    depth: u32,
    /// For `n * f(n - 1)`: the operation, and the local that collects the running result.
    total: Option<(u16, u32)>,
}

/// Whole-number `+` and `*` give the same result in any order.
const COLLECTS: [u16; 4] = [0x6a, 0x6c, 0x7c, 0x7e];

impl Gen<'_> {
    fn function(&mut self, e: &E) {
        let collect = if self.mutual { None } else { COLLECTS.into_iter().find(|&o| self.collects(e, o)) };
        if !self.loops(e, collect) {
            return self.tail(e);
        }
        if let Some(o) = collect {
            let ty = op::info(o).result;
            let l = self.slot(ty);
            if o == 0x6c || o == 0x7e {
                self.out.push(Instr::Const(if ty == ValTy::I64 { Const::I64(1) } else { Const::I32(1) }));
                self.out.push(Instr::Set(l));
            }
            self.total = Some((o, l));
        }
        self.out.push(Instr::Loop(self.func.results.clone()));
        self.tail(e);
        self.out.push(Instr::End);
    }

    /// Whether `e`, in tail position, calls this function again.
    fn loops(&self, e: &E, collect: Option<u16>) -> bool {
        match e {
            E::Call(f, _) => *f == self.id,
            E::If(_, a, b) => self.loops(a, collect) || self.loops(b, collect),
            E::Let(_, _, b) => self.loops(b, collect),
            // Collecting works out the side without the call first.
            E::Op2(o, a, b) if Some(*o) == collect => {
                self.loops(b, collect) || self.loops(a, collect) && !self.facts.ordered(b)
            }
            _ => false,
        }
    }

    /// Whether collecting with `o` removes a recursive call.
    fn collects(&self, e: &E, o: u16) -> bool {
        match e {
            E::If(_, a, b) => self.collects(a, o) || self.collects(b, o),
            E::Let(_, _, b) => self.collects(b, o),
            E::Op2(..) => self.loops(e, Some(o)),
            _ => false,
        }
    }

    fn slot(&mut self, ty: ValTy) -> u32 {
        if let Some(i) = self.free.iter().position(|(t, _)| *t == ty) {
            return self.free.swap_remove(i).1;
        }
        self.slots.push(ty);
        (self.func.params + self.slots.len() - 1) as u32
    }

    fn get(&mut self, l: u32) {
        if self.out.last() == Some(&Instr::Set(l)) {
            self.out.pop();
            self.out.push(Instr::Tee(l));
        } else {
            self.out.push(Instr::Get(l));
        }
    }

    fn name(&mut self, ls: &[Local], value: &E, body: &E, then: impl FnOnce(&mut Self)) {
        self.value(value);
        let mut used = Vec::new();
        body.visit(&mut |e| {
            if let E::Local(l) = e {
                used.push(*l);
            }
        });
        let mut taken = Vec::new();
        for l in ls.iter().rev() {
            if !used.contains(l) {
                self.out.push(Instr::Drop);
                continue;
            }
            let ty = self.func.locals[*l];
            let s = self.slot(ty);
            self.place.insert(*l, s);
            self.out.push(Instr::Set(s));
            taken.push((ty, s));
        }
        then(self);
        self.free.extend(taken);
    }

    /// Code for an expression whose value is the function's result.
    fn tail(&mut self, e: &E) {
        match e {
            E::Let(ls, v, b) => self.name(ls, v, b, |g| g.tail(b)),
            E::If(c, a, b) if !self.simple_if(a, b) => {
                self.condition(c);
                self.out.push(Instr::If(self.func.results.clone()));
                self.depth += 1;
                self.tail(a);
                self.out.push(Instr::Else);
                self.tail(b);
                self.depth -= 1;
                self.out.push(Instr::End);
            }
            E::Call(f, args) if *f == self.id => self.again(args),
            E::Call(f, args) if self.group[*f] == self.group[self.id] && self.total.is_none() => {
                args.iter().for_each(|a| self.value(a));
                self.out.push(Instr::ReturnCall(*f));
            }
            E::Op2(o, a, b) if self.total.is_some_and(|t| t.0 == *o && self.loops(e, Some(*o))) => {
                let (first, last) = if self.loops(b, Some(*o)) { (a, b) } else { (b, a) };
                let total = self.total.unwrap().1;
                self.get(total);
                self.value(first);
                self.out.push(Instr::Op(*o));
                self.out.push(Instr::Set(total));
                self.tail(last);
            }
            _ => match self.total {
                None => self.value(e),
                Some((o, l)) => {
                    let identity = i64::from(o == 0x6c || o == 0x7e);
                    self.get(l);
                    if !matches!(e, E::Const(Const::I32(v)) if *v as i64 == identity)
                        && !matches!(e, E::Const(Const::I64(v)) if *v == identity)
                    {
                        self.value(e);
                        self.out.push(Instr::Op(o));
                    }
                }
            },
        }
    }

    /// Starts this function again with new arguments.
    fn again(&mut self, args: &[E]) {
        // All arguments are worked out before any parameter changes.
        let single = |a: &E| a.types(&self.func.locals, &self.facts.results).len() == 1;
        let aligned = args.len() == self.func.params && args.iter().all(single);
        let mut set = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if aligned && *a == E::Local(i) {
                continue;
            }
            self.value(a);
            set.push(i as u32);
        }
        if !aligned {
            set = (0..self.func.params as u32).collect();
        }
        self.out.extend(set.into_iter().rev().map(Instr::Set));
        self.out.push(Instr::Br(self.depth));
    }

    fn condition(&mut self, c: &E) {
        match c {
            // `if` takes any number, so there is no need to compare with zero.
            E::Op2(0x47, a, b) if **b == E::Const(Const::I32(0)) => self.value(a),
            _ => self.value(c),
        }
    }

    /// Whether both sides are so cheap that choosing between them beats jumping.
    fn simple_if(&self, a: &E, b: &E) -> bool {
        let atom = |e: &E| matches!(e, E::Const(_) | E::Local(_));
        (atom(a) && atom(b)) || self.logic(a, b).is_some()
    }

    /// `and` and `or` whose right side is cheap: work out both sides, and combine them.
    fn logic<'e>(&self, a: &'e E, b: &'e E) -> Option<(&'e E, u16)> {
        let cheap = |e: &E| {
            let mut ok = e.size() <= 5 && opt::is_bool(e);
            e.visit(&mut |e| match e {
                E::Op1(o, _) | E::Op2(o, ..) => ok &= !op::can_trap(*o),
                E::Const(_) | E::Local(_) => {}
                _ => ok = false,
            });
            ok
        };
        match (a, b) {
            (a, E::Const(Const::I32(0))) if cheap(a) => Some((a, 0x71)),
            (E::Const(Const::I32(1)), b) if cheap(b) => Some((b, 0x72)),
            _ => None,
        }
    }

    fn value(&mut self, e: &E) {
        match e {
            E::Const(c) => self.out.push(Instr::Const(*c)),
            E::Local(l) => {
                let l = self.place[l];
                self.get(l);
            }
            E::Op1(o, a) => {
                self.value(a);
                self.out.push(Instr::Op(*o));
            }
            E::Op2(o, a, b) => {
                self.value(a);
                self.value(b);
                self.out.push(Instr::Op(*o));
            }
            E::If(c, a, b) => {
                if let Some((side, o)) = self.logic(a, b) {
                    // The condition is 0 or 1, as is the other side.
                    self.value(c);
                    self.value(side);
                    self.out.push(Instr::Op(o));
                } else if self.simple_if(a, b) {
                    self.value(a);
                    self.value(b);
                    self.condition(c);
                    self.out.push(Instr::Select);
                } else {
                    self.condition(c);
                    self.out.push(Instr::If(e.types(&self.func.locals, &self.facts.results)));
                    self.value(a);
                    self.out.push(Instr::Else);
                    self.value(b);
                    self.out.push(Instr::End);
                }
            }
            E::Let(ls, v, b) => self.name(ls, v, b, |g| g.value(b)),
            E::Call(f, args) => {
                args.iter().for_each(|a| self.value(a));
                self.out.push(Instr::Call(*f));
            }
            E::Multi(items) => items.iter().for_each(|i| self.value(i)),
            E::Mem(o, offset, args) => {
                args.iter().for_each(|a| self.value(a));
                self.out.push(Instr::Mem(*o, *offset));
            }
            E::Slot(f) => {
                let place = self.table.iter().position(|t| t == f).expect("every function given to the host is listed");
                self.out.push(Instr::Const(Const::I32(place as i32)));
            }
        }
    }
}
