//! The part of WebAssembly that Murulang uses: encoding, decoding and printing.

use crate::ir::Const;
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValTy {
    I32,
    I64,
    F32,
    F64,
}

impl ValTy {
    fn byte(self) -> u8 {
        match self {
            ValTy::I32 => 0x7f,
            ValTy::I64 => 0x7e,
            ValTy::F32 => 0x7d,
            ValTy::F64 => 0x7c,
        }
    }

    fn from_byte(b: u8) -> Option<ValTy> {
        Some(match b {
            0x7f => ValTy::I32,
            0x7e => ValTy::I64,
            0x7d => ValTy::F32,
            0x7c => ValTy::F64,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            ValTy::I32 => "i32",
            ValTy::I64 => "i64",
            ValTy::F32 => "f32",
            ValTy::F64 => "f64",
        }
    }
}

/// Numeric instructions. Those with the 0xfc prefix are written 0xfc00 + n.
pub mod op {
    use super::ValTy::{self, *};

    pub struct Info {
        pub code: u16,
        pub name: &'static str,
        pub operand: ValTy,
        pub operands: usize,
        pub result: ValTy,
    }

    macro_rules! ops {
        ($($code:literal $name:literal $operand:ident $count:literal $result:ident;)*) => {
            pub const ALL: &[Info] =
                &[$(Info { code: $code, name: $name, operand: $operand, operands: $count, result: $result }),*];
        };
    }

    ops! {
        0x45 "i32.eqz" I32 1 I32; 0x46 "i32.eq" I32 2 I32; 0x47 "i32.ne" I32 2 I32; 0x48 "i32.lt_s" I32 2 I32;
        0x49 "i32.lt_u" I32 2 I32; 0x4a "i32.gt_s" I32 2 I32; 0x4b "i32.gt_u" I32 2 I32; 0x4c "i32.le_s" I32 2 I32;
        0x4d "i32.le_u" I32 2 I32; 0x4e "i32.ge_s" I32 2 I32; 0x4f "i32.ge_u" I32 2 I32;
        0x50 "i64.eqz" I64 1 I32; 0x51 "i64.eq" I64 2 I32; 0x52 "i64.ne" I64 2 I32; 0x53 "i64.lt_s" I64 2 I32;
        0x54 "i64.lt_u" I64 2 I32; 0x55 "i64.gt_s" I64 2 I32; 0x56 "i64.gt_u" I64 2 I32; 0x57 "i64.le_s" I64 2 I32;
        0x58 "i64.le_u" I64 2 I32; 0x59 "i64.ge_s" I64 2 I32; 0x5a "i64.ge_u" I64 2 I32;
        0x5b "f32.eq" F32 2 I32; 0x5c "f32.ne" F32 2 I32; 0x5d "f32.lt" F32 2 I32; 0x5e "f32.gt" F32 2 I32;
        0x5f "f32.le" F32 2 I32; 0x60 "f32.ge" F32 2 I32;
        0x61 "f64.eq" F64 2 I32; 0x62 "f64.ne" F64 2 I32; 0x63 "f64.lt" F64 2 I32; 0x64 "f64.gt" F64 2 I32;
        0x65 "f64.le" F64 2 I32; 0x66 "f64.ge" F64 2 I32;
        0x67 "i32.clz" I32 1 I32; 0x68 "i32.ctz" I32 1 I32; 0x69 "i32.popcnt" I32 1 I32; 0x6a "i32.add" I32 2 I32;
        0x6b "i32.sub" I32 2 I32; 0x6c "i32.mul" I32 2 I32; 0x6d "i32.div_s" I32 2 I32; 0x6e "i32.div_u" I32 2 I32;
        0x6f "i32.rem_s" I32 2 I32; 0x70 "i32.rem_u" I32 2 I32; 0x71 "i32.and" I32 2 I32; 0x72 "i32.or" I32 2 I32;
        0x73 "i32.xor" I32 2 I32; 0x74 "i32.shl" I32 2 I32; 0x75 "i32.shr_s" I32 2 I32; 0x76 "i32.shr_u" I32 2 I32;
        0x77 "i32.rotl" I32 2 I32; 0x78 "i32.rotr" I32 2 I32;
        0x79 "i64.clz" I64 1 I64; 0x7a "i64.ctz" I64 1 I64; 0x7b "i64.popcnt" I64 1 I64; 0x7c "i64.add" I64 2 I64;
        0x7d "i64.sub" I64 2 I64; 0x7e "i64.mul" I64 2 I64; 0x7f "i64.div_s" I64 2 I64; 0x80 "i64.div_u" I64 2 I64;
        0x81 "i64.rem_s" I64 2 I64; 0x82 "i64.rem_u" I64 2 I64; 0x83 "i64.and" I64 2 I64; 0x84 "i64.or" I64 2 I64;
        0x85 "i64.xor" I64 2 I64; 0x86 "i64.shl" I64 2 I64; 0x87 "i64.shr_s" I64 2 I64; 0x88 "i64.shr_u" I64 2 I64;
        0x89 "i64.rotl" I64 2 I64; 0x8a "i64.rotr" I64 2 I64;
        0x8b "f32.abs" F32 1 F32; 0x8c "f32.neg" F32 1 F32; 0x8d "f32.ceil" F32 1 F32; 0x8e "f32.floor" F32 1 F32;
        0x8f "f32.trunc" F32 1 F32; 0x90 "f32.nearest" F32 1 F32; 0x91 "f32.sqrt" F32 1 F32; 0x92 "f32.add" F32 2 F32;
        0x93 "f32.sub" F32 2 F32; 0x94 "f32.mul" F32 2 F32; 0x95 "f32.div" F32 2 F32; 0x96 "f32.min" F32 2 F32;
        0x97 "f32.max" F32 2 F32; 0x98 "f32.copysign" F32 2 F32;
        0x99 "f64.abs" F64 1 F64; 0x9a "f64.neg" F64 1 F64; 0x9b "f64.ceil" F64 1 F64; 0x9c "f64.floor" F64 1 F64;
        0x9d "f64.trunc" F64 1 F64; 0x9e "f64.nearest" F64 1 F64; 0x9f "f64.sqrt" F64 1 F64; 0xa0 "f64.add" F64 2 F64;
        0xa1 "f64.sub" F64 2 F64; 0xa2 "f64.mul" F64 2 F64; 0xa3 "f64.div" F64 2 F64; 0xa4 "f64.min" F64 2 F64;
        0xa5 "f64.max" F64 2 F64; 0xa6 "f64.copysign" F64 2 F64;
        0xa7 "i32.wrap_i64" I64 1 I32; 0xac "i64.extend_i32_s" I32 1 I64; 0xad "i64.extend_i32_u" I32 1 I64;
        0xb2 "f32.convert_i32_s" I32 1 F32; 0xb4 "f32.convert_i64_s" I64 1 F32; 0xb6 "f32.demote_f64" F64 1 F32;
        0xb7 "f64.convert_i32_s" I32 1 F64; 0xb9 "f64.convert_i64_s" I64 1 F64; 0xbb "f64.promote_f32" F32 1 F64;
        0xbd "i64.reinterpret_f64" F64 1 I64; 0xbf "f64.reinterpret_i64" I64 1 F64;
        0xfc00 "i32.trunc_sat_f32_s" F32 1 I32; 0xfc02 "i32.trunc_sat_f64_s" F64 1 I32;
        0xfc04 "i64.trunc_sat_f32_s" F32 1 I64; 0xfc06 "i64.trunc_sat_f64_s" F64 1 I64;
    }

    pub const I32_EQZ: u16 = 0x45;
    pub const I64_EQZ: u16 = 0x50;
    pub const LT_U: u16 = 0x49;
    pub const F32_NEG: u16 = 0x8c;
    pub const F64_NEG: u16 = 0x9a;

    pub fn find(code: u16) -> Option<&'static Info> {
        ALL.binary_search_by_key(&code, |i| i.code).ok().map(|i| &ALL[i])
    }

    pub fn info(code: u16) -> &'static Info {
        find(code).expect("a known instruction")
    }

    fn named(ty: ValTy, name: &str) -> u16 {
        let full = format!("{}.{name}", ty.name());
        ALL.iter().find(|i| i.name == full).unwrap_or_else(|| panic!("no instruction {full}")).code
    }

    pub fn eq(ty: ValTy) -> u16 {
        binary("==", ty)
    }
    pub fn sub(ty: ValTy) -> u16 {
        binary("-", ty)
    }
    pub fn mul(ty: ValTy) -> u16 {
        binary("*", ty)
    }
    pub fn div(ty: ValTy) -> u16 {
        binary("/", ty)
    }
    pub fn trunc(ty: ValTy) -> u16 {
        named(ty, "trunc")
    }

    /// The instruction for a Murulang operator.
    pub fn binary(op: &str, ty: ValTy) -> u16 {
        let float = matches!(ty, F32 | F64);
        let name = match (op, float) {
            ("+", _) => "add",
            ("-", _) => "sub",
            ("*", _) => "mul",
            ("/", true) => "div",
            ("/", false) => "div_s",
            ("%", _) => "rem_s",
            ("==", _) => "eq",
            ("!=", _) => "ne",
            ("<", true) => "lt",
            ("<", false) => "lt_s",
            ("<=", true) => "le",
            ("<=", false) => "le_s",
            (">", true) => "gt",
            (">", false) => "gt_s",
            (">=", true) => "ge",
            (">=", false) => "ge_s",
            ("&", _) => "and",
            ("|", _) => "or",
            ("^", _) => "xor",
            ("<<", _) => "shl",
            (">>", _) => "shr_s",
            (">>>", _) => "shr_u",
            _ => unreachable!("operator {op}"),
        };
        named(ty, name)
    }

    pub fn builtin(name: &str, ty: ValTy) -> u16 {
        match name {
            "round" => named(ty, "nearest"),
            "popcount" => named(ty, "popcnt"),
            "leading_zeros" => named(ty, "clz"),
            "trailing_zeros" => named(ty, "ctz"),
            "rotate_left" => named(ty, "rotl"),
            "rotate_right" => named(ty, "rotr"),
            "to_bits" => 0xbd,
            "from_bits" => 0xbf,
            _ => named(ty, name),
        }
    }

    /// None if the types are the same.
    pub fn convert(from: ValTy, to: ValTy) -> Option<u16> {
        Some(match (from, to) {
            (I64, I32) => 0xa7,
            (F32, I32) => 0xfc00,
            (F64, I32) => 0xfc02,
            (I32, I64) => 0xac,
            (F32, I64) => 0xfc04,
            (F64, I64) => 0xfc06,
            (I32, F32) => 0xb2,
            (I64, F32) => 0xb4,
            (F64, F32) => 0xb6,
            (I32, F64) => 0xb7,
            (I64, F64) => 0xb9,
            (F32, F64) => 0xbb,
            _ => return None,
        })
    }

    /// Whole-number division stops the program when dividing by zero.
    pub fn can_trap(code: u16) -> bool {
        matches!(code, 0x6d..=0x70 | 0x7f..=0x82)
    }

    /// Comparisons give 0 or 1.
    pub fn is_test(code: u16) -> bool {
        (0x45..=0x66).contains(&code)
    }

    pub fn commutes(code: u16) -> bool {
        matches!(
            code,
            0x46 | 0x47 | 0x51 | 0x52 | 0x5b | 0x5c | 0x61 | 0x62 | 0x6a | 0x6c | 0x71..=0x73 | 0x7c | 0x7e
                | 0x83..=0x85 | 0x92 | 0x94 | 0xa0 | 0xa2
        )
    }
}

/// Instructions that use memory, or have to stay in order with those that do.
pub mod mem {
    use super::ValTy::{self, *};

    pub const LOAD_BYTE: u16 = 0x2d;
    pub const STORE_BYTE: u16 = 0x3a;
    pub const SIZE: u16 = 0x3f;
    pub const GROW: u16 = 0x40;
    pub const COPY: u16 = 0xfc0a;
    /// The one global: where unused memory starts.
    pub const GLOBAL_GET: u16 = 0x23;
    pub const GLOBAL_SET: u16 = 0x24;
    pub const UNREACHABLE: u16 = 0x00;

    pub fn load(ty: ValTy) -> u16 {
        match ty {
            I32 => 0x28,
            I64 => 0x29,
            F32 => 0x2a,
            F64 => 0x2b,
        }
    }

    pub fn store(ty: ValTy) -> u16 {
        load(ty) + 14
    }

    pub fn result(code: u16) -> Option<ValTy> {
        match code {
            0x28 | LOAD_BYTE | SIZE | GROW | GLOBAL_GET => Some(I32),
            0x29 => Some(I64),
            0x2a => Some(F32),
            0x2b => Some(F64),
            _ => None,
        }
    }

    /// Whether it needs the program to have memory.
    pub fn uses_memory(code: u16) -> bool {
        code != UNREACHABLE
    }

    pub fn has_offset(code: u16) -> bool {
        (0x28..=0x3a).contains(&code)
    }

    pub fn name(code: u16) -> &'static str {
        match code {
            0x28 => "i32.load",
            0x29 => "i64.load",
            0x2a => "f32.load",
            0x2b => "f64.load",
            LOAD_BYTE => "i32.load8_u",
            0x36 => "i32.store",
            0x37 => "i64.store",
            0x38 => "f32.store",
            0x39 => "f64.store",
            STORE_BYTE => "i32.store8",
            SIZE => "memory.size",
            GROW => "memory.grow",
            COPY => "memory.copy",
            GLOBAL_GET => "global.get 0",
            GLOBAL_SET => "global.set 0",
            _ => "unreachable",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Instr {
    Const(Const),
    Op(u16),
    /// From `mem`, with its offset.
    Mem(u16, u32),
    Get(u32),
    Set(u32),
    Tee(u32),
    Call(usize),
    ReturnCall(usize),
    Select,
    Drop,
    /// The types are the block's results.
    If(Vec<ValTy>),
    Else,
    Loop(Vec<ValTy>),
    End,
    Br(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub name: String,
    pub params: Vec<ValTy>,
    pub results: Vec<ValTy>,
    /// Locals after the parameters.
    pub locals: Vec<ValTy>,
    pub body: Vec<Instr>,
    pub export: Option<String>,
}

/// A function that the host provides.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub module: String,
    pub field: String,
    pub name: String,
    pub params: Vec<ValTy>,
    pub results: Vec<ValTy>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    /// Where `data` goes.
    pub start: i32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Module {
    /// Functions are numbered from here on; those of the module follow.
    pub imports: Vec<Import>,
    pub funcs: Vec<Code>,
    pub memory: Option<Memory>,
    /// The functions that the host may call by their number.
    pub table: Vec<usize>,
    /// The text of the `murulang` section: the type of each export.
    pub interface: String,
}

pub const SECTION: &str = "murulang";

type FuncTy = (Vec<ValTy>, Vec<ValTy>);

fn uint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn sint(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if (v == 0 && b & 0x40 == 0) || (v == -1 && b & 0x40 != 0) {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn text(out: &mut Vec<u8>, s: &str) {
    uint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn section(out: &mut Vec<u8>, id: u8, body: &[u8]) {
    out.push(id);
    uint(out, body.len() as u64);
    out.extend_from_slice(body);
}

fn val_tys(out: &mut Vec<u8>, tys: &[ValTy]) {
    uint(out, tys.len() as u64);
    out.extend(tys.iter().map(|t| t.byte()));
}

impl Memory {
    /// The first address that nothing uses yet.
    fn top(&self) -> usize {
        (self.start as usize + self.data.len()).next_multiple_of(8)
    }

    fn pages(&self) -> u64 {
        self.top().div_ceil(1 << 16) as u64
    }
}

impl Module {
    pub fn encode(&self) -> Vec<u8> {
        let mut types: Vec<FuncTy> = Vec::new();
        let mut intern = |t: FuncTy| {
            types.iter().position(|x| *x == t).unwrap_or_else(|| {
                types.push(t);
                types.len() - 1
            }) as u64
        };
        let (mut funcs, mut exports, mut code) = (Vec::new(), Vec::new(), Vec::new());
        uint(&mut funcs, self.funcs.len() as u64);
        uint(&mut code, self.funcs.len() as u64);
        let named = self.funcs.iter().filter(|f| f.export.is_some()).count();
        let extra = self.memory.is_some() as usize + !self.table.is_empty() as usize;
        uint(&mut exports, (named + extra) as u64);
        let mut imports = Vec::new();
        uint(&mut imports, self.imports.len() as u64);
        for i in &self.imports {
            text(&mut imports, &i.module);
            text(&mut imports, &i.field);
            imports.push(0);
            uint(&mut imports, intern((i.params.clone(), i.results.clone())));
        }
        for (i, f) in self.funcs.iter().enumerate() {
            uint(&mut funcs, intern((f.params.clone(), f.results.clone())));
            if let Some(name) = &f.export {
                text(&mut exports, name);
                exports.push(0);
                uint(&mut exports, (self.imports.len() + i) as u64);
            }
            let mut b = Vec::new();
            let runs: Vec<&[ValTy]> = f.locals.chunk_by(|a, b| a == b).collect();
            uint(&mut b, runs.len() as u64);
            for run in runs {
                uint(&mut b, run.len() as u64);
                b.push(run[0].byte());
            }
            for instr in &f.body {
                encode_instr(&mut b, instr, &mut intern);
            }
            b.push(0x0b);
            uint(&mut code, b.len() as u64);
            code.extend(b);
        }
        let mut tys = Vec::new();
        uint(&mut tys, types.len() as u64);
        for (params, results) in &types {
            tys.push(0x60);
            val_tys(&mut tys, params);
            val_tys(&mut tys, results);
        }
        let mut out = b"\0asm\x01\0\0\0".to_vec();
        section(&mut out, 1, &tys);
        if !self.imports.is_empty() {
            section(&mut out, 2, &imports);
        }
        section(&mut out, 3, &funcs);
        if !self.table.is_empty() {
            let mut table = vec![1, 0x70, 0];
            uint(&mut table, self.table.len() as u64);
            section(&mut out, 4, &table);
            text(&mut exports, "table");
            exports.extend([1, 0]);
        }
        if let Some(m) = &self.memory {
            let mut memory = vec![1, 0];
            uint(&mut memory, m.pages());
            section(&mut out, 5, &memory);
            let mut global = vec![1, 0x7f, 1, 0x41];
            sint(&mut global, m.top() as i64);
            global.push(0x0b);
            section(&mut out, 6, &global);
            text(&mut exports, "memory");
            exports.extend([2, 0]);
        }
        section(&mut out, 7, &exports);
        if !self.table.is_empty() {
            let mut elements = vec![1, 0, 0x41, 0, 0x0b];
            uint(&mut elements, self.table.len() as u64);
            self.table.iter().for_each(|f| uint(&mut elements, *f as u64));
            section(&mut out, 9, &elements);
        }
        section(&mut out, 10, &code);
        if let Some(m) = self.memory.as_ref().filter(|m| !m.data.is_empty()) {
            let mut data = vec![1, 0, 0x41];
            sint(&mut data, m.start as i64);
            data.push(0x0b);
            uint(&mut data, m.data.len() as u64);
            data.extend_from_slice(&m.data);
            section(&mut out, 11, &data);
        }
        let mut custom = Vec::new();
        text(&mut custom, SECTION);
        custom.extend_from_slice(self.interface.as_bytes());
        section(&mut out, 0, &custom);
        out
    }

    /// Reads a module that Murulang compiled. Anything else is refused.
    pub fn decode(bytes: &[u8]) -> Result<Module, String> {
        let body = bytes.strip_prefix(b"\0asm\x01\0\0\0").ok_or("this isn't a WebAssembly module")?;
        let mut r = Reader { bytes: body, at: 0 };
        let mut types: Vec<FuncTy> = Vec::new();
        let mut func_types = Vec::new();
        let mut module = Module::default();
        let mut codes: Vec<&[u8]> = Vec::new();
        let mut exports = Vec::new();
        let mut found = false;
        let mut uses_host = false;
        while r.at < r.bytes.len() {
            let id = r.byte()?;
            let len = r.uint()? as usize;
            let mut s = Reader { bytes: r.take(len)?, at: 0 };
            match id {
                0 => {
                    if s.text()? == SECTION {
                        found = true;
                        module.interface = String::from_utf8(s.bytes[s.at..].to_vec()).map_err(|_| DAMAGED)?;
                    }
                }
                1 => {
                    for _ in 0..s.uint()? {
                        if s.byte()? != 0x60 {
                            return Err(FOREIGN.into());
                        }
                        types.push((s.val_tys()?, s.val_tys()?));
                    }
                }
                3 => {
                    for _ in 0..s.uint()? {
                        func_types.push(s.uint()? as usize);
                    }
                }
                7 => {
                    for _ in 0..s.uint()? {
                        let name = s.text()?;
                        let kind = s.byte()?;
                        let index = s.uint()? as usize;
                        match kind {
                            0 => exports.push((name, index)),
                            _ => uses_host = true,
                        }
                    }
                }
                10 => {
                    for _ in 0..s.uint()? {
                        let len = s.uint()? as usize;
                        codes.push(s.take(len)?);
                    }
                }
                2 | 4 | 5 | 6 | 9 | 11 => uses_host = true,
                _ => return Err(FOREIGN.into()),
            }
        }
        if found && uses_host {
            return Err("it uses memory or its host, so import its source file instead".into());
        }
        if !found {
            return Err(FOREIGN.into());
        }
        if codes.len() != func_types.len() {
            return Err(DAMAGED.into());
        }
        for (ty, code) in func_types.iter().zip(codes) {
            let (params, results) = types.get(*ty).ok_or(DAMAGED)?.clone();
            let mut r = Reader { bytes: code, at: 0 };
            let mut locals = Vec::new();
            for _ in 0..r.uint()? {
                let n = r.uint()? as usize;
                let ty = r.val_ty()?;
                if locals.len() + n > 50_000 {
                    return Err(DAMAGED.into());
                }
                locals.extend(std::iter::repeat_n(ty, n));
            }
            let mut body = Vec::new();
            while r.at < r.bytes.len() {
                let i = r.instr(&types)?;
                match i {
                    Instr::Call(f) | Instr::ReturnCall(f) if f >= func_types.len() => return Err(DAMAGED.into()),
                    Instr::Get(l) | Instr::Set(l) | Instr::Tee(l) if l as usize >= params.len() + locals.len() => {
                        return Err(DAMAGED.into());
                    }
                    _ => {}
                }
                body.push(i);
            }
            if body.pop() != Some(Instr::End) {
                return Err(DAMAGED.into());
            }
            module.funcs.push(Code { name: String::new(), params, results, locals, body, export: None });
        }
        for (name, i) in exports {
            module.funcs.get_mut(i).ok_or(DAMAGED)?.export = Some(name);
        }
        Ok(module)
    }

    /// The module in WebAssembly's text format.
    pub fn wat(&self) -> String {
        let names = self.names();
        let list = |word: &str, tys: &[ValTy]| match tys {
            [] => String::new(),
            _ => format!(" ({word} {})", tys.iter().map(|t| t.name()).collect::<Vec<_>>().join(" ")),
        };
        let mut out = String::from("(module\n");
        for (i, name) in self.imports.iter().zip(&names) {
            let (params, results) = (list("param", &i.params), list("result", &i.results));
            writeln!(out, "  (import \"{}\" \"{}\" (func ${name}{params}{results}))", i.module, i.field).unwrap();
        }
        if let Some(m) = &self.memory {
            writeln!(out, "  (memory (export \"memory\") {})", m.pages()).unwrap();
            writeln!(out, "  (global (mut i32) (i32.const {}))", m.top()).unwrap();
            if !m.data.is_empty() {
                let mut text = String::new();
                for b in &m.data {
                    match b {
                        b'"' | b'\\' => text.push_str(&format!("\\{}", *b as char)),
                        0x20..0x7f => text.push(*b as char),
                        _ => text.push_str(&format!("\\{b:02x}")),
                    }
                }
                writeln!(out, "  (data (i32.const {}) \"{text}\")", m.start).unwrap();
            }
        }
        if !self.table.is_empty() {
            let items: Vec<String> = self.table.iter().map(|f| format!("${}", names[*f])).collect();
            writeln!(out, "  (table (export \"table\") funcref (elem {}))", items.join(" ")).unwrap();
        }
        for (f, name) in self.funcs.iter().zip(&names[self.imports.len()..]) {
            let export = f.export.as_ref().map_or(String::new(), |e| format!(" (export \"{e}\")"));
            let (params, results) = (list("param", &f.params), list("result", &f.results));
            writeln!(out, "  (func ${name}{export}{params}{results}").unwrap();
            if !f.locals.is_empty() {
                writeln!(out, "   {}", list("local", &f.locals)).unwrap();
            }
            let mut depth = 2;
            for i in &f.body {
                if matches!(i, Instr::End | Instr::Else) {
                    depth -= 1;
                }
                let line = match i {
                    Instr::Const(Const::I32(v)) => format!("i32.const {v}"),
                    Instr::Const(Const::I64(v)) => format!("i64.const {v}"),
                    Instr::Const(Const::F32(v)) => {
                        format!("f32.const {}", float(f32::from_bits(*v) as f64, f32::from_bits(*v).to_string()))
                    }
                    Instr::Const(Const::F64(v)) => {
                        format!("f64.const {}", float(f64::from_bits(*v), f64::from_bits(*v).to_string()))
                    }
                    Instr::Op(o) => op::info(*o).name.to_string(),
                    Instr::Mem(o, 0) => mem::name(*o).to_string(),
                    Instr::Mem(o, offset) => format!("{} offset={offset}", mem::name(*o)),
                    Instr::Get(l) => format!("local.get {l}"),
                    Instr::Set(l) => format!("local.set {l}"),
                    Instr::Tee(l) => format!("local.tee {l}"),
                    Instr::Call(f) => format!("call ${}", names[*f]),
                    Instr::ReturnCall(f) => format!("return_call ${}", names[*f]),
                    Instr::Select => "select".into(),
                    Instr::Drop => "drop".into(),
                    Instr::If(tys) => format!("if{}", list("result", tys)),
                    Instr::Else => "else".into(),
                    Instr::Loop(tys) => format!("loop{}", list("result", tys)),
                    Instr::End => "end".into(),
                    Instr::Br(n) => format!("br {n}"),
                };
                writeln!(out, "{}{line}", "  ".repeat(depth)).unwrap();
                if matches!(i, Instr::If(_) | Instr::Else | Instr::Loop(_)) {
                    depth += 1;
                }
            }
            out.push_str("  )\n");
        }
        out.push_str(")\n");
        out
    }

    /// Every function's name, made unique.
    fn names(&self) -> Vec<String> {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let imports = self.imports.iter().map(|i| i.name.as_str());
        imports
            .chain(self.funcs.iter().map(|f| f.name.as_str()))
            .enumerate()
            .map(|(i, name)| {
                if name.is_empty() {
                    return format!("f{i}");
                }
                let n = seen.entry(name).and_modify(|n| *n += 1).or_insert(0);
                if *n == 0 { name.to_string() } else { format!("{name}.{n}") }
            })
            .collect()
    }
}

fn float(v: f64, plain: String) -> String {
    if v.is_nan() {
        "nan".into()
    } else if v.is_infinite() {
        if v > 0.0 { "inf".into() } else { "-inf".into() }
    } else if plain.len() > 24 {
        format!("{v:e}")
    } else {
        plain
    }
}

fn encode_instr(out: &mut Vec<u8>, i: &Instr, intern: &mut dyn FnMut(FuncTy) -> u64) {
    let mut block = |out: &mut Vec<u8>, code: u8, tys: &[ValTy]| {
        out.push(code);
        match tys {
            [] => out.push(0x40),
            [t] => out.push(t.byte()),
            _ => sint(out, intern((vec![], tys.to_vec())) as i64),
        }
    };
    let mut index = |code: u8, n: u64| {
        out.push(code);
        uint(out, n);
    };
    match i {
        Instr::Get(l) => index(0x20, *l as u64),
        Instr::Set(l) => index(0x21, *l as u64),
        Instr::Tee(l) => index(0x22, *l as u64),
        Instr::Call(f) => index(0x10, *f as u64),
        Instr::ReturnCall(f) => index(0x12, *f as u64),
        Instr::Br(n) => index(0x0c, *n as u64),
        Instr::Mem(mem::COPY, _) => out.extend([0xfc, 0x0a, 0, 0]),
        Instr::Mem(o @ (mem::SIZE | mem::GROW | mem::GLOBAL_GET | mem::GLOBAL_SET), _) => out.extend([*o as u8, 0]),
        Instr::Mem(o, offset) if mem::has_offset(*o) => {
            // Blocks start at multiples of 4.
            out.extend([*o as u8, if matches!(*o, mem::LOAD_BYTE | mem::STORE_BYTE) { 0 } else { 2 }]);
            uint(out, *offset as u64);
        }
        Instr::Mem(o, _) => out.push(*o as u8),
        Instr::Op(o) if *o >= 0xfc00 => index(0xfc, (*o & 0xff) as u64),
        Instr::Op(o) => out.push(*o as u8),
        Instr::Const(Const::I32(v)) => {
            out.push(0x41);
            sint(out, *v as i64);
        }
        Instr::Const(Const::I64(v)) => {
            out.push(0x42);
            sint(out, *v);
        }
        Instr::Const(Const::F32(v)) => {
            out.push(0x43);
            out.extend(v.to_le_bytes());
        }
        Instr::Const(Const::F64(v)) => {
            out.push(0x44);
            out.extend(v.to_le_bytes());
        }
        Instr::Select => out.push(0x1b),
        Instr::Drop => out.push(0x1a),
        Instr::If(tys) => block(out, 0x04, tys),
        Instr::Loop(tys) => block(out, 0x03, tys),
        Instr::Else => out.push(0x05),
        Instr::End => out.push(0x0b),
    }
}

const FOREIGN: &str = "this module wasn't compiled by Murulang";
const DAMAGED: &str = "this module is damaged";

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        let b = *self.bytes.get(self.at).ok_or(DAMAGED)?;
        self.at += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).ok_or(DAMAGED)?;
        let s = self.bytes.get(self.at..end).ok_or(DAMAGED)?;
        self.at = end;
        Ok(s)
    }

    fn uint(&mut self) -> Result<u64, String> {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let b = self.byte()?;
            if shift >= 35 {
                return Err(DAMAGED.into());
            }
            v |= ((b & 0x7f) as u64) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
    }

    fn sint(&mut self) -> Result<i64, String> {
        let (mut v, mut shift) = (0i64, 0);
        loop {
            let b = self.byte()?;
            if shift >= 70 {
                return Err(DAMAGED.into());
            }
            v |= ((b & 0x7f) as i64) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                if shift < 64 && b & 0x40 != 0 {
                    v |= -1i64 << shift;
                }
                return Ok(v);
            }
        }
    }

    fn text(&mut self) -> Result<String, String> {
        let n = self.uint()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| DAMAGED.into())
    }

    fn val_ty(&mut self) -> Result<ValTy, String> {
        ValTy::from_byte(self.byte()?).ok_or_else(|| FOREIGN.into())
    }

    fn val_tys(&mut self) -> Result<Vec<ValTy>, String> {
        (0..self.uint()?).map(|_| self.val_ty()).collect()
    }

    fn block(&mut self, types: &[FuncTy]) -> Result<Vec<ValTy>, String> {
        let b = *self.bytes.get(self.at).ok_or(DAMAGED)?;
        if b == 0x40 {
            self.at += 1;
            return Ok(vec![]);
        }
        if let Some(t) = ValTy::from_byte(b) {
            self.at += 1;
            return Ok(vec![t]);
        }
        let i = self.sint()?;
        usize::try_from(i).ok().and_then(|i| types.get(i)).map(|t| t.1.clone()).ok_or_else(|| DAMAGED.into())
    }

    fn instr(&mut self, types: &[FuncTy]) -> Result<Instr, String> {
        let b = self.byte()?;
        Ok(match b {
            0x20 => Instr::Get(self.uint()? as u32),
            0x21 => Instr::Set(self.uint()? as u32),
            0x22 => Instr::Tee(self.uint()? as u32),
            0x10 => Instr::Call(self.uint()? as usize),
            0x12 => Instr::ReturnCall(self.uint()? as usize),
            0x0c => Instr::Br(self.uint()? as u32),
            0x41 => Instr::Const(Const::I32(self.sint()? as i32)),
            0x42 => Instr::Const(Const::I64(self.sint()?)),
            0x43 => Instr::Const(Const::F32(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))),
            0x44 => Instr::Const(Const::F64(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))),
            0x1a => Instr::Drop,
            0x1b => Instr::Select,
            0x04 => Instr::If(self.block(types)?),
            0x03 => Instr::Loop(self.block(types)?),
            0x05 => Instr::Else,
            0x0b => Instr::End,
            _ => {
                let code = if b == 0xfc { 0xfc00 + self.uint()? as u16 } else { b as u16 };
                Instr::Op(op::find(code).ok_or(FOREIGN)?.code)
            }
        })
    }
}
