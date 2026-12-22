//! The libraries that come with Murulang. They are written in Murulang, and compiled into the programs that import them.

use std::collections::{HashMap, HashSet};

/// Each library's name, after `std/`.
pub const ALL: &[(&str, &str)] = &[
    ("browser", include_str!("../std/browser.muru")),
    ("bytes", include_str!("../std/bytes.muru")),
    ("file", include_str!("../std/file.muru")),
    ("io", include_str!("../std/io.muru")),
    ("list", include_str!("../std/list.muru")),
    ("map", include_str!("../std/map.muru")),
    ("math", include_str!("../std/math.muru")),
    ("process", include_str!("../std/process.muru")),
    ("random", include_str!("../std/random.muru")),
    ("time", include_str!("../std/time.muru")),
];

/// What needs no import.
pub const PRELUDE: &str = include_str!("../std/prelude.muru");

/// Shared by the libraries, and not for programs.
const INTERNAL: &[(&str, &str)] = &[("wasi", include_str!("../std/wasi.muru"))];

pub fn source(file: &str) -> Option<&'static str> {
    let name = file.strip_prefix("std/")?;
    ALL.iter().find(|m| m.0 == name).map(|m| m.1)
}

/// The same, for a library that imports another.
pub fn internal(file: &str) -> Option<&'static str> {
    let name = file.strip_prefix("std/")?;
    source(file).or_else(|| INTERNAL.iter().find(|m| m.0 == name).map(|m| m.1))
}

/// The source without comments, and without functions whose name isn't wanted.
pub fn only(source: &str, wanted: &HashSet<&str>) -> String {
    let mut out = String::new();
    for (name, text) in parts(source) {
        if name.is_none_or(|n| wanted.contains(n)) {
            out.push_str(text);
        }
    }
    out
}

/// The names in the libraries' functions that some program files mention, and in those that these mention in turn. A
/// function is only told by its name here, so this is more than what the program uses.
pub fn wanted(programs: &[&str]) -> HashSet<&'static str> {
    let mut functions: HashMap<&str, Vec<&'static str>> = HashMap::new();
    let mut found = HashSet::new();
    let mut left: Vec<&'static str> = Vec::new();
    let libraries = ALL.iter().chain(INTERNAL).flat_map(|m| parts(m.1));
    for (name, text) in libraries {
        match name {
            Some(name) => functions.entry(name).or_default().push(text),
            None => left.push(text),
        }
    }
    // Every program with a `main!` starts and ends with these two.
    for word in programs.iter().flat_map(|p| words(p)).chain(["args!", "exit!"]) {
        if let Some((name, texts)) = functions.remove_entry(word) {
            found.insert(name);
            left.extend(texts);
        }
    }
    while let Some(text) = left.pop() {
        for word in words(text) {
            if found.insert(word) {
                left.extend(functions.remove(word).unwrap_or_default());
            }
        }
    }
    found
}

/// The declarations, with the name of the function that each is about. Imports and types have none.
fn parts(source: &str) -> impl Iterator<Item = (Option<&str>, &str)> {
    let mut rest = source;
    std::iter::from_fn(move || {
        // Up to the next line that isn't indented
        while !rest.is_empty() {
            let mut end = 0;
            for line in rest.split_inclusive('\n') {
                if end > 0 && !line.starts_with([' ', '\n']) {
                    break;
                }
                end += line.len();
            }
            let (part, after) = rest.split_at(end);
            rest = after;
            if part.starts_with(['#', '\n']) {
                continue;
            }
            let mut words = words(part);
            let name = match words.next() {
                Some("import" | "type") => None,
                Some("export" | "host") => words.next(),
                name => name,
            };
            return Some((name, part));
        }
        None
    })
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    let part = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = text.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < bytes.len() && !part(bytes[at]) {
            at += 1;
        }
        let start = at;
        while at < bytes.len() && part(bytes[at]) {
            at += 1;
        }
        at += usize::from(at > start && bytes.get(at) == Some(&b'!') && bytes.get(at + 1) != Some(&b'='));
        (at > start).then(|| &text[start..at])
    })
}
