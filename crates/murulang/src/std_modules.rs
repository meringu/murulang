//! The libraries that come with Murulang. They are written in Murulang, and compiled when a program imports them.

pub const ALL: &[(&str, &str)] = &[
    ("color", include_str!("../std/color.muru")),
    ("math", include_str!("../std/math.muru")),
    ("noise", include_str!("../std/noise.muru")),
    ("vec", include_str!("../std/vec.muru")),
];

pub fn compiled(file: &str) -> Option<Vec<u8>> {
    let name = file.strip_suffix(".wasm")?;
    let (_, source) = ALL.iter().find(|m| m.0 == name)?;
    match crate::compile(source, &|_| None) {
        Ok(out) => Some(out.wasm),
        Err(e) => panic!("{}", e.iter().map(|d| d.render(file, source)).collect::<String>()),
    }
}
