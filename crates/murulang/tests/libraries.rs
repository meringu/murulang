//! The libraries against Rust's own mathematics.

mod common;
use common::{Runner, compile};

#[test]
fn math_is_accurate() {
    let r = Runner::new();
    type Case = (&'static str, fn(f64) -> f64, &'static [f64]);
    let angles: &[f64] =
        &[0.0, 0.1, -0.5, 0.785, 0.786, 1.0, 1.57, -2.0, 3.0, 3.2, 4.7, -6.0, 10.0, 100.5, -1234.5, 99999.0];
    let cases: &[Case] = &[
        ("sin", f64::sin, angles),
        ("cos", f64::cos, angles),
        ("tan", f64::tan, angles),
        ("atan", f64::atan, &[0.0, 0.1, 0.4, 0.5, -0.7, 1.0, 2.4, 2.5, -10.0, 1e6, 1e300]),
        ("exp", f64::exp, &[0.0, 1.0, -1.0, 0.5, 10.0, -20.0, 300.0, 709.6, -700.0, -740.0, 800.0, -800.0]),
        ("log", f64::ln, &[1.0, 2.0, 0.5, 0.1, 10.0, 1e-9, 1e300, 1.41, 0.7072, 5e-324, 0.0, f64::INFINITY]),
    ];
    for (name, real, inputs) in cases {
        for x in *inputs {
            // The compiler works out some of this at compile time, so both ways are tried.
            for optimise in [false, true] {
                let x_text = if x.is_infinite() { "1 / 0.0".into() } else { format!("{x:?}") };
                let source = format!("import std/math\nmain = math.{name}({x_text})");
                let got: f64 = r.call(&compile(&source, optimise).wasm, "main", &[]).unwrap()[0].parse().unwrap();
                let want = real(*x);
                let ok = got == want
                    || (got - want).abs() <= 1e-14 * want.abs().max(1e-3)
                    || want.abs() < 1e-300 && (got - want).abs() < 1e-310;
                assert!(ok, "{name}({x}) = {got}, not {want}");
            }
        }
    }
    let pairs = [(2.0, 10.0), (2.0, 0.5), (-2.0, 3.0), (-2.0, 2.0), (0.0, 2.0), (9.5, 0.0), (1.1, -7.3)];
    for (x, y) in pairs {
        let source = format!("import std/math\nmain = math.pow({x:?}, {y:?})");
        let got: f64 = r.call(&compile(&source, true).wasm, "main", &[]).unwrap()[0].parse().unwrap();
        let want = f64::powf(x, y);
        assert!((got - want).abs() <= 1e-13 * want.abs(), "pow({x}, {y}) = {got}, not {want}");
    }
    for (y, x) in [(1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 0.0), (0.0, -1.0)]
    {
        let source = format!("import std/math\nmain = math.atan2({y:?}, {x:?})");
        let got: f64 = r.call(&compile(&source, true).wasm, "main", &[]).unwrap()[0].parse().unwrap();
        assert!((got - f64::atan2(y, x)).abs() < 1e-15, "atan2({y}, {x}) = {got}");
    }
}

/// Every library is checked as a program of its own, apart from what only libraries may import.
#[test]
fn every_library_compiles_without_warnings() {
    for (name, source) in murulang::std_modules::ALL {
        let looked = murulang::analysis::analyse(&format!("import std/{name}"), &|_| None);
        assert!(!looked.modules[0].2.is_empty(), "{name} exports nothing");
        for (export, _) in &looked.modules[0].2 {
            let documented = murulang::analysis::export_doc(source, export).is_some();
            assert!(documented, "{name}.{export} has no description");
        }
        if !source.contains("import std/") && !source.contains("from \"murulang\"") {
            let out = compile(source, true);
            assert!(out.warnings.is_empty(), "{name}: {:?}", out.warnings);
        }
    }
}

/// `browser.js` has every function that `std/browser` asks for.
#[test]
fn the_browser_has_what_its_library_needs() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../site/static/browser.js");
    let host = std::fs::read_to_string(path).unwrap();
    let start = host.find("\nconst browser = {").unwrap();
    let functions = &host[start..start + host[start..].find("\n};").unwrap()];
    let source = murulang::std_modules::source("std/browser").unwrap();
    let mut checked = 0;
    for line in source.lines().filter(|l| l.starts_with("host ") && l.ends_with("from \"browser\"")) {
        let name = line["host ".len()..].split('!').next().unwrap();
        let there = functions.contains(&format!("\n  {name}(")) || functions.contains(&format!("\n  {name}: "));
        assert!(there, "browser.js has no {name}");
        checked += 1;
    }
    assert!(checked > 25, "only {checked} functions found");
}

/// Sets and removes many keys, and looks at the tree itself.
#[test]
fn tables_stay_balanced() {
    let source = r#"
import std/map

main = (map.size(table), sound(table), depth(table) < 20, map.get(table, 1) == None, map.get(table, 2) == Some(1))

table = thin(1, fill(1, 0, map.empty))

fill(_, 6000, t) = t
fill(x, n, t) = fill((x * 5 + 1) & 8191, n + 1, map.set(map.set(t, n, n / 2), n + 10000, x))

thin(n, t) = if n >= 6000 then t else thin(n + 2, map.remove(t, n))

sound(map.Empty) = true
sound(map.Node(l, _, _, r, n)) =
  (a, b) = (map.size(l), map.size(r))
  n == a + b + 1 and (n < 3 or a <= 3 * b and b <= 3 * a) and sound(l) and sound(r)

depth(map.Empty) = 0
depth(map.Node(l, _, _, r, _)) = 1 + max(depth(l), depth(r))
"#;
    for optimise in [false, true] {
        let got = Runner::new().call(&compile(source, optimise).wasm, "main", &[]).unwrap();
        assert_eq!(got.join(" "), "9000 1 1 1 1");
    }
}
