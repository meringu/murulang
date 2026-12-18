//! What an editor wants to know about a program, also while it has errors.

use crate::check;
pub use crate::check::{Name, Origin};
use crate::diag::{Diag, Span};
use crate::types::FnTy;
use crate::{load_imports, parser, std_modules};

/// An imported module: its name, its file, and its exports.
pub type Module = (String, String, Vec<(String, FnTy)>);

pub struct Analysis {
    pub diagnostics: Vec<Diag>,
    /// Every place that names a value or function, in order.
    pub names: Vec<Name>,
    pub modules: Vec<Module>,
}

/// Built-in functions: name, parameters, and what they do.
pub const BUILTIN_DOCS: &[(&str, &str, &str)] = &[
    (
        "i32",
        "x",
        "Converts a number or bool to `i32`. Fractions are dropped, and floats that don't fit become the nearest value that does.",
    ),
    (
        "i64",
        "x",
        "Converts a number or bool to `i64`. Fractions are dropped, and floats that don't fit become the nearest value that does.",
    ),
    ("f32", "x", "Converts a number or bool to `f32`."),
    ("f64", "x", "Converts a number or bool to `f64`."),
    ("abs", "x", "The number without its sign."),
    ("min", "a, b", "The smaller of two numbers."),
    ("max", "a, b", "The larger of two numbers."),
    ("sqrt", "x", "The square root."),
    ("floor", "x", "The nearest whole number that isn't larger."),
    ("ceil", "x", "The nearest whole number that isn't smaller."),
    ("trunc", "x", "The number without its fraction."),
    ("round", "x", "The nearest whole number; halves go to the even neighbour."),
    ("copysign", "x, s", "`x` with the sign of `s`."),
    ("popcount", "x", "How many bits are 1."),
    ("leading_zeros", "x", "How many 0 bits come before the first 1, from the highest bit."),
    ("trailing_zeros", "x", "How many 0 bits come after the last 1."),
    ("rotate_left", "x, n", "Moves the bits of `x` left by `n`; those that fall off come back on the right."),
    ("rotate_right", "x, n", "Moves the bits of `x` right by `n`; those that fall off come back on the left."),
    ("to_bits", "x", "The bits of an `f64`, as an `i64`."),
    ("from_bits", "n", "The `f64` whose bits are `n`."),
];

pub fn analyse(source: &str, files: &dyn Fn(&str) -> Option<Vec<u8>>) -> Analysis {
    let (program, mut diagnostics) = parser::parse_partly(source);
    let broken = !diagnostics.is_empty();
    let (_, types, errors) = load_imports(&program, files);
    let missing_module = !errors.is_empty();
    diagnostics.extend(errors);
    let (result, names) = check::check_with_names(&program, &types);
    // With a declaration or module missing, further errors would mostly be about that.
    if !broken && !missing_module {
        match result {
            Ok(c) => diagnostics.extend(c.warnings),
            Err(e) => diagnostics.extend(e),
        }
    }
    let modules = types
        .into_iter()
        .map(|m| {
            let file = program.imports.iter().find(|i| i.name == m.name).map_or(String::new(), |i| i.file.clone());
            let mut exports: Vec<_> = m.exports.into_iter().collect();
            exports.sort_by(|a, b| a.0.cmp(&b.0));
            (m.name, file, exports)
        })
        .collect();
    Analysis { diagnostics, names, modules }
}

impl Analysis {
    /// The name at a byte position.
    pub fn at(&self, byte: usize) -> Option<&Name> {
        self.names.iter().find(|n| n.span.start <= byte && byte <= n.span.end)
    }

    /// Every place that means the same thing as `name`, its definition included.
    pub fn same<'a>(&'a self, name: &'a Name) -> impl Iterator<Item = &'a Name> {
        self.names.iter().filter(move |n| n.of == name.of && n.name == name.name)
    }

    /// The comment that explains a name.
    pub fn doc(&self, source: &str, name: &Name) -> Option<String> {
        match &name.of {
            Origin::Local(_) => None,
            Origin::Function(start) => comment_above(source, *start),
            Origin::Module(m) => {
                let file = &self.modules.iter().find(|x| x.0 == *m)?.1;
                library_doc(file, &name.name)
            }
            Origin::Builtin => BUILTIN_DOCS.iter().find(|b| b.0 == name.name).map(|b| b.2.to_string()),
        }
    }
}

/// The comment above an export of a library that comes with Murulang.
pub fn library_doc(file: &str, export: &str) -> Option<String> {
    let source = std_modules::source(file)?;
    let at = source.find(&format!("\nexport {export} :"))? + 1;
    comment_above(source, Span::new(at, at))
}

/// The comment lines directly above the line that holds `span`.
fn comment_above(source: &str, span: Span) -> Option<String> {
    let line = source[..span.start].rfind('\n')?;
    let mut lines: Vec<&str> =
        source[..line].lines().rev().take_while(|l| l.starts_with('#')).map(|l| l[1..].trim()).collect();
    lines.reverse();
    (!lines.is_empty()).then(|| lines.join("\n"))
}
