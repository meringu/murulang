//! The compiler as a WebAssembly module with a plain interface:
//!
//! - `alloc(n)` gives room for `n` bytes of source text.
//! - `library(ptr, n)` adds a file that programs can import: its name, a zero byte, and its text.
//! - `compile(ptr, n)`, `highlight(ptr, n)` and `names(ptr, n)` take that text and free it. They return the address of a result: its
//!   length in 4 bytes, then the bytes.
//! - `release(ptr)` frees a result.
//!
//! The result of `compile` is the length of a JSON text in 4 bytes, that text, then the compiled module if there is one.

use murulang::diag::Diag;
use murulang::types::{FnTy, Ty};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static FILES: RefCell<HashMap<String, Vec<u8>>> = RefCell::default();
}

fn file(name: &str) -> Option<Vec<u8>> {
    FILES.with_borrow(|files| files.get(name).cloned())
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(n: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; n].into_boxed_slice()) as *mut u8
}

/// # Safety
/// `ptr` comes from `alloc(n)` and isn't used again.
unsafe fn take(ptr: *mut u8, n: usize) -> Vec<u8> {
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, n)) }.into_vec()
}

fn give(bytes: &[u8]) -> *mut u8 {
    let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(bytes);
    Box::into_raw(out.into_boxed_slice()) as *mut u8
}

/// # Safety
/// `ptr` comes from `compile` or `highlight` and isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn release(ptr: *mut u8) {
    unsafe {
        let n = u32::from_le_bytes(std::ptr::read(ptr as *const [u8; 4])) as usize;
        drop(take(ptr, n + 4));
    }
}

/// # Safety
/// `ptr` comes from `alloc(n)` and isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn library(ptr: *mut u8, n: usize) {
    let bytes = unsafe { take(ptr, n) };
    if let Some(end) = bytes.iter().position(|b| *b == 0) {
        let name = String::from_utf8_lossy(&bytes[..end]).into_owned();
        FILES.with_borrow_mut(|files| files.insert(name, bytes[end + 1..].to_vec()));
    }
}

/// # Safety
/// `ptr` comes from `alloc(n)` and isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn highlight(ptr: *mut u8, n: usize) -> *mut u8 {
    let source = String::from_utf8_lossy(&unsafe { take(ptr, n) }).into_owned();
    give(murulang::highlight::html(&source).as_bytes())
}

/// # Safety
/// `ptr` comes from `alloc(n)` and isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn compile(ptr: *mut u8, n: usize) -> *mut u8 {
    let source = String::from_utf8_lossy(&unsafe { take(ptr, n) }).into_owned();
    let (json, wasm) = match murulang::compile(&source, &file) {
        Ok(o) => {
            let exports: Vec<String> = o.exports.iter().map(|(n, t)| export(n, t)).collect();
            let needs: Vec<String> =
                o.needs.iter().map(|n| format!("[{},{}]", quote(&n.module), quote(&n.field))).collect();
            let json = format!(
                "{{\"ok\":true,\"diagnostics\":{},\"exports\":[{}],\"needs\":[{}],\"wat\":{}}}",
                diagnostics(&source, &o.warnings),
                exports.join(","),
                needs.join(","),
                quote(&o.wat()),
            );
            (json, o.wasm)
        }
        Err(e) => (format!("{{\"ok\":false,\"diagnostics\":{}}}", diagnostics(&source, &e)), vec![]),
    };
    let mut out = (json.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(json.as_bytes());
    out.extend_from_slice(&wasm);
    give(&out)
}

/// Every name in the program as JSON: where it is, its type, and its description.
///
/// # Safety
/// `ptr` comes from `alloc(n)` and isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn names(ptr: *mut u8, n: usize) -> *mut u8 {
    let source = String::from_utf8_lossy(&unsafe { take(ptr, n) }).into_owned();
    let analysis = murulang::analysis::analyse(&source, &file);
    let at = |byte: usize| source[..byte].encode_utf16().count();
    let items: Vec<String> = analysis
        .names
        .iter()
        .map(|n| {
            let doc = analysis.doc(&source, n).map_or("null".into(), |d| quote(&d));
            let text = quote(&format!("{} : {}", n.name, n.ty));
            format!("[{},{},{text},{doc}]", at(n.span.start), at(n.span.end))
        })
        .collect();
    give(format!("[{}]", items.join(",")).as_bytes())
}

/// Positions are given the way JavaScript counts them, in UTF-16 units.
fn diagnostics(source: &str, ds: &[Diag]) -> String {
    let at = |byte: usize| source[..byte.min(source.len())].encode_utf16().count();
    let items: Vec<String> = ds
        .iter()
        .map(|d| {
            let line = source[..d.span.start.min(source.len())].matches('\n').count() + 1;
            format!(
                "{{\"message\":{},\"help\":{},\"warning\":{},\"start\":{},\"end\":{},\"line\":{line}}}",
                quote(&d.message),
                d.help.as_ref().map_or("null".into(), |h| quote(h)),
                d.warning,
                at(d.span.start),
                at(d.span.end),
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn export(name: &str, ty: &FnTy) -> String {
    let params = match &ty.params {
        None => "null".to_string(),
        Some(p) => format!("[{}]", p.iter().map(type_json).collect::<Vec<_>>().join(",")),
    };
    let text = quote(&ty.to_string());
    format!("{{\"name\":{},\"type\":{text},\"params\":{params},\"result\":{}}}", quote(name), type_json(&ty.result))
}

fn type_json(t: &Ty) -> String {
    match t {
        Ty::Tuple(ts) => format!("[{}]", ts.iter().map(type_json).collect::<Vec<_>>().join(",")),
        t => quote(&t.to_string()),
    }
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 32 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
