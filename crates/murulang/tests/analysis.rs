//! What editors are told about a program.

use murulang::analysis::{Analysis, analyse};

fn look(source: &str) -> Analysis {
    analyse(source, &|_| None)
}

/// The type shown for the last place that says `name`.
fn type_of(source: &str, name: &str) -> String {
    let a = look(source);
    let n = a.names.iter().rev().find(|n| n.name == name).unwrap_or_else(|| panic!("no {name}"));
    n.ty.to_string()
}

#[test]
fn names_have_types() {
    let source = "import math from \"math.wasm\"\nmain = half(math.sin(1.5))\nhalf(x) =\n  y = x / 2\n  min(y, x)";
    assert_eq!(type_of(source, "half"), "f64 -> f64");
    assert_eq!(type_of(source, "y"), "f64");
    assert_eq!(type_of(source, "sin"), "f64 -> f64");
    assert_eq!(type_of(source, "min"), "(f64, f64) -> f64");
}

#[test]
fn names_lead_to_their_definitions() {
    let source = "# Doubles a number.\n# Twice!\ntwice(x) = x + x\nmain = twice(twice(2))";
    let a = look(source);
    let last = a.at(source.rfind("twice").unwrap()).unwrap();
    assert_eq!(a.same(last).count(), 3);
    assert_eq!(a.doc(source, last).unwrap(), "Doubles a number.\nTwice!");
    let x = a.at(source.find("x +").unwrap()).unwrap();
    assert_eq!(a.same(x).count(), 3);
}

#[test]
fn libraries_are_documented() {
    let source = "import math from \"math.wasm\"\nmain = math.atan2(1, 2)";
    let a = look(source);
    let n = a.at(source.find("atan2").unwrap()).unwrap();
    assert!(a.doc(source, n).unwrap().contains("The angle of the point"));
    for (name, ..) in murulang::BUILTINS {
        assert!(murulang::analysis::BUILTIN_DOCS.iter().any(|b| b.0 == *name), "{name} has no description");
    }
}

#[test]
fn broken_programs_still_have_names() {
    let a = look("f(x) = x * 2\ng( = 3\nmain = f(1");
    assert_eq!(a.diagnostics.len(), 2);
    assert!(a.names.iter().any(|n| n.name == "x" && n.ty.to_string() == "i32"));
}
