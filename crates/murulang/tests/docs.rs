//! Every program in the documentation and the examples does what the text says.

mod common;
use common::Runner;
use std::fs;
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(name)
}

/// The files that programs in the playground can import
fn library(name: &str) -> Option<Vec<u8>> {
    fs::read(folder("examples").join(name)).ok()
}

/// Runs a program that has a `main!`, and gives what it prints.
fn printed(runner: &Runner, out: &murulang::Output) -> String {
    let ran = runner.command(out, &[], b"", &std::env::temp_dir());
    assert_eq!((ran.code, ran.err.as_str()), (0, ""));
    ran.out
}

#[test]
fn documented_programs_work() {
    let runner = Runner::new();
    let mut checked = 0;
    for file in fs::read_dir(folder("docs")).unwrap() {
        let path = file.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        let mut rest = text.as_str();
        while let Some(i) = rest.find("```muru") {
            let (info, after) = rest[i + 7..].split_once('\n').unwrap();
            let (code, after) = after.split_once("\n```").expect("a closed code block");
            rest = after;
            let place = format!("{}:\n{code}", path.display());
            let result = murulang::compile(code, &library);
            match info.trim() {
                "part" => continue,
                "error" => assert!(result.is_err(), "this should not compile: {place}"),
                mark => {
                    let out = result.unwrap_or_else(|e| panic!("{place}\n{}", e[0].render("", code)));
                    runner.check(&out, &place);
                    assert!(out.warnings.is_empty(), "{place}\n{}", out.warnings[0].render("", code));
                    if let Some(want) = mark.strip_prefix("prints = ") {
                        assert_eq!(printed(&runner, &out).trim_end().replace('\n', "\\n"), want, "{place}");
                    } else if let Some(want) = mark.strip_prefix("= ") {
                        let got = runner.main(&out);
                        let same = got == want;
                        assert!(same, "main is {got}, not {want}: {place}");
                    }
                }
            }
            checked += 1;
        }
    }
    assert!(checked > 20, "only {checked} programs found");
}

#[test]
fn examples_compile_small() {
    let index = fs::read_to_string(folder("examples/index.txt")).unwrap();
    let runner = Runner::new();
    let mut total = 0;
    for file in fs::read_dir(folder("examples")).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|e| e != "muru") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        let name = path.file_stem().unwrap().to_str().unwrap();
        assert!(index.contains(&format!(" | {name} | ")), "{name} isn't in the index");
        let out = murulang::compile(&source, &library)
            .unwrap_or_else(|e| panic!("{}", e.iter().map(|d| d.render(name, &source)).collect::<String>()));
        assert!(out.warnings.is_empty(), "{name}: {}", out.warnings[0].render(name, &source));
        runner.check(&out, name);
        total += out.wasm.len();
    }
    // A change that makes programs larger should be noticed.
    assert!(total < 92_000, "the examples now take {total} bytes");
}

#[test]
fn numeric_examples_are_right() {
    let runner = Runner::new();
    let cases = [
        ("fibonacci", "832040"),
        ("gcd", "21"),
        ("primes", "9592"),
        ("queens", "92"),
        ("collatz", "77031 351"),
        ("easter", "3 28"),
        ("root", "1.414213562373095"),
    ];
    for (name, want) in cases {
        let source = fs::read_to_string(folder("examples").join(format!("{name}.muru"))).unwrap();
        let out = murulang::compile(&source, &library).ok().unwrap();
        let got = runner.call(&out.wasm, "main", &[]).unwrap().join(" ");
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn text_examples_are_right() {
    let runner = Runner::new();
    let run = |name: &str| {
        let source = fs::read_to_string(folder("examples").join(format!("{name}.muru"))).unwrap();
        printed(&runner, &murulang::compile(&source, &library).ok().unwrap())
    };
    assert!(run("words").starts_with("a       ### 3\nyou     ### 3\nand     ## 2\n"));
    let sums = run("calculator");
    assert!(sums.contains("(2 + 3) * 4 = 20.00\n") && sums.contains("2 + = that isn't a sum\n"), "{sums}");
}
