//! The libraries that come with Murulang. They are written in Murulang, and compiled when a program imports them.

pub const ALL: &[(&str, &str)] = &[
    ("color", include_str!("../std/color.muru")),
    ("math", include_str!("../std/math.muru")),
    ("noise", include_str!("../std/noise.muru")),
    ("solid", include_str!("../std/solid.muru")),
    ("vec", include_str!("../std/vec.muru")),
];

pub fn source(file: &str) -> Option<&'static str> {
    let name = file.strip_suffix(".wasm")?;
    ALL.iter().find(|m| m.0 == name).map(|m| m.1)
}

pub fn compiled(file: &str) -> Option<Vec<u8>> {
    let source = source(file)?;
    match crate::compile(source, &|_| None) {
        Ok(out) => Some(out.wasm),
        Err(e) => panic!("{}", e.iter().map(|d| d.render(file, source)).collect::<String>()),
    }
}
