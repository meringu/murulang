//! The libraries that come with Murulang. They are written in Murulang, and compiled into the programs that import them.

/// Each library's name, after `std/`.
pub const ALL: &[(&str, &str)] = &[
    ("browser", include_str!("../std/browser.muru")),
    ("bytes", include_str!("../std/bytes.muru")),
    ("file", include_str!("../std/file.muru")),
    ("io", include_str!("../std/io.muru")),
    ("list", include_str!("../std/list.muru")),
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
