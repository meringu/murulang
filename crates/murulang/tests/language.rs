//! What programs mean. Every program runs with and without the optimiser.

mod common;
use common::{Runner, compile};
use wasmtime::Val;

/// The value of `main`.
fn main_is(source: &str, want: &str) {
    let r = Runner::new();
    for optimise in [false, true] {
        let got = r.call(&compile(source, optimise).wasm, "main", &[]);
        let got = got.map_or_else(|e| e, |v| v.join(" "));
        assert_eq!(got, want, "optimise: {optimise}\n{source}");
    }
}

fn error(source: &str) -> String {
    match murulang::compile(source, &|_| None) {
        Ok(_) => panic!("this should not compile:\n{source}"),
        Err(e) => e.iter().map(|d| format!("{} | {}\n", d.message, d.help.clone().unwrap_or_default())).collect(),
    }
}

#[track_caller]
fn fails(source: &str, want: &str) {
    let got = error(source);
    assert!(got.contains(want), "wanted: {want}\ngot: {got}\n{source}");
}

#[test]
fn the_host_can_keep_values_of_any_type() {
    for state in ["\"text\"", "[1, 2]", "(\"a\", 1)", "()", "2.5"] {
        let source = format!(
            "host keep! : (s, (s, i32) ->! s, bytes) -> () from \"test\"\nmain! = keep!({state}, next!, \"lent\")\nnext!(s, _) = s"
        );
        Runner::new().check(&common::compile(&source, true), &source);
    }
}

#[test]
fn brackets_over_several_lines() {
    main_is("main = f(\n  1,\n  2,\n)\n\nf(a, b) = a + b", "3");
    main_is("list = [\n  1,\n  2\n]\nmain = (len(list), len([\n]))", "2 0");
    main_is("main =\n  a = [\n    1,\n  ]\n  len(a)", "1");
}

#[test]
fn arithmetic() {
    main_is("main = 1 + 2 + 3", "6");
    main_is("main = 2 + 3 * 4 - 1", "13");
    main_is("main = 10 / 4", "2");
    main_is("main = -7 / 2", "-3");
    main_is("main = -7 % 3", "-1");
    main_is("main = 1 - 5", "-4");
    main_is("main = 10 - 3 - 2", "5");
    main_is("main = 2147483647 + 1", "-2147483648");
    main_is("main = 1.5 + 2", "3.5");
    main_is("main = 7.5 % 2", "1.5");
    main_is("main = -7.5 % 2", "-1.5");
    main_is("main = 1 / 0.0", "inf");
    main_is("main = 1 / 0", "wasm trap: integer divide by zero");
    main_is("main = 2.5e-3 * 1e3", "2.5");
    main_is("main = 0xffffffff", "-1");
    main_is("main = 0b1010 + 1_000", "1010");
    main_is("main = i64(1) << 40", "1099511627776");
    main_is("main = f32(0.1)", "0.1");
    main_is("main = - 3 * -2", "6");
}

#[test]
fn operators_bind_as_documented() {
    main_is("main = 1 | 6 & 3 ^ 1", "3");
    main_is("main = if 6 & 3 == 2 then 1 else 0", "1");
    main_is("main = 1 + 2 << 3", "24");
    main_is("main = -16 >> 2", "-4");
    main_is("main = -16 >>> 28", "15");
    main_is("main = not 1 == 2", "1");
    main_is("main = true or false and false", "1");
    main_is("main = not true or true", "1");
    main_is("add(a, b) = a + b\nmain = 1 + 1 |> add(3) |> add(4)", "9");
    main_is("half(x) = x / 2\nmain = 10.0 |> half()", "5.0");
}

#[test]
fn and_or_skip_their_right_side() {
    main_is("main = false and 1 / 0 == 1", "0");
    main_is("main = true or 1 / 0 == 1", "1");
}

#[test]
fn conditions() {
    main_is("main = if 1 < 2 then 10 else 20", "10");
    main_is("main =\n  if 2 < 1 then 10\n  else if 1 == 1 then 20\n  else 30", "20");
    main_is("main =\n  if true\n    then 1\n    else 2", "1");
    main_is(
        "f(x) =\n  if x > 1 then\n    y = x * 2\n    y + 1\n  else\n    z = x\n    z - 1\nmain = f(5) * 100 + f(1)",
        "1100",
    );
}

#[test]
fn equations() {
    main_is("main = fib(20)\nfib(n) if n < 2 = n\nfib(n) = fib(n - 1) + fib(n - 2)", "6765");
    main_is("main = f(1) + f(2) * 10 + f(7) * 100\nf(1 | 2) = 5\nf(_) = 1", "155");
    main_is("main = f(true, false)\nf(true, true) = 1\nf(true, false) = 2\nf(false, _) = 3", "2");
    main_is("main = f(2.5)\nf(2.5) = 1\nf(-1) = 2\nf(_) = 3", "1");
    main_is("main = dec(5)\ndec(n) = n-1", "4");
    main_is("a = 1\nb = a + 1\nmain = a + b", "3");
}

#[test]
fn blocks() {
    main_is("main =\n  a = 1\n  b =\n    c = a + 1\n    c * 10\n  a + b", "21");
    main_is("main =\n  x = 1 +\n    2\n  y = x\n    * 5\n  y\n  + 1", "16");
    main_is("main =\n  x = (1,\n  2,\n    3)\n  (a, b, c) = x\n  a * 100 + b * 10 + c", "123");
    main_is("main = # comment\n\n  # another\n  a = 1 # more\n\n  a", "1");
    main_is("main =\n  a = 5\n  -a", "-5");
    main_is("f(x) = x + 1\r\nmain = f(1)\r\n", "2");
}

#[test]
fn tuples() {
    main_is("main = swap((1, 2.5))\nswap((a, b)) = (b, a)", "2.5 1");
    main_is("main =\n  ((a, b), c) = f(1)\n  a + b * c\nf(x) = ((x, x + 1), x + 2)", "7");
    main_is(
        "type P = (i32, i32)\nadd : (P, P) -> P\nadd((a, b), (c, d)) = (a + c, b + d)\nmain = add((1, 2), (3, 4))",
        "4 6",
    );
    main_is("main = if 1 < 2 then (1, 2) else (3, 4)", "1 2");
    main_is("f(n) if n > 3 = (n, n)\nf(n) = (0, n)\nmain = f(4)", "4 4");
    main_is("main = f((1, (2, 3)))\nf((0, _)) = 1\nf((_, (2, x))) = x\nf(_) = 9", "3");
    main_is("f(p) = p\nmain =\n  p = f((1, 2))\n  (a, _) = p\n  a", "1");
}

#[test]
fn matches() {
    main_is("main = f(3) * 10 + f(0)\nf(x) =\n  match x\n    0 -> 7\n    n if n > 2 -> n\n    _ -> 1", "37");
    main_is("main =\n  match (1, 2)\n    (0, _) -> 0\n    (a, b) ->\n      c = a + b\n      c * 2", "6");
    main_is("f(x) = 1 + (match x\n  0 -> 1\n  _ -> 2)\nmain = f(0)", "2");
    main_is("g(a, b) = a * 10 + b\nmain = g(if true then\n    x = 1\n    x + 1\n  else 3, 4)", "24");
    main_is("main =\n  match 1 == 1\n    true -> 1\n    false -> 2", "1");
    main_is(
        "f(a, b) =\n  match a\n    0 ->\n      match b\n        0 -> 1\n        _ -> 2\n    _ -> 3\nmain = f(0, 0) * 100 + f(0, 1) * 10 + f(1, 0)",
        "123",
    );
}

#[test]
fn builtins() {
    main_is("main = (abs(-3), abs(-3.5), min(1, 2), max(1.5, 2))", "3 3.5 1 2.0");
    main_is("main = (sqrt(9.0), floor(-1.5), ceil(1.2), trunc(-1.7), round(2.5))", "3.0 -2.0 2.0 -1.0 2.0");
    main_is("main = (i32(3.99), i32(-3.99), i32(1e20), i32(0 / 0.0), i32(true))", "3 -3 2147483647 0 1");
    main_is("main = (popcount(255), leading_zeros(1), trailing_zeros(8), rotate_left(1, 33))", "8 31 3 2");
    main_is("main = from_bits(to_bits(1.5) + 1) > 1.5", "1");
    main_is("main = copysign(3.0, -0.0)", "-3.0");
    main_is("abs(x) = x + 100\nmain = abs(-1)", "99");
}

#[test]
fn tail_calls_do_not_use_the_stack() {
    main_is("main = count(10000000, 0)\ncount(0, a) = a\ncount(n, a) = count(n - 1, a + 1)", "10000000");
    main_is(
        "main = if even(3000001) then 1 else 0\neven(0) = true\neven(n) = odd(n - 1)\nodd(0) = false\nodd(n) = even(n - 1)",
        "0",
    );
    main_is("main = sum(10000000)\nsum : i32 -> i64\nsum(0) = 0\nsum(n) = i64(n) + sum(n - 1)", "50000005000000");
    main_is("main = pow3(1000000)\npow3(0) = 1\npow3(n) = 3 * pow3(n - 1)", "-431905535");
    main_is("main = f(3000000)\nf(n) if n % 2 == 0 and n > 0 = 1 + f(n - 1)\nf(0) = 5\nf(n) = f(n - 1)", "1500005");
    main_is(
        "main = f(1000000, 1)\nf((0 | -1), a) = a\nf(n, a) =\n  b = a + n\n  if b > 100 then f(n - 2, b - 100) else f(n - 1, b)",
        "1931741279",
    );
    // Arguments swap places, so they can't be stored one by one.
    main_is("main = gcd(1071, 462)\ngcd(a, 0) = a\ngcd(a, b) = gcd(b, a % b)", "21");
    main_is("main = turn(3, 1, 2)\nturn(0, a, b) = a * 10 + b\nturn(n, a, b) = turn(n - 1, b, a)", "21");
    main_is(
        "step((a, b)) = (b, a + b)\nrun(0, s) = s\nrun(n, s) = run(n - 1, step(s))\nmain = run(1000000, (0, 1))",
        "1884755131 48392605",
    );
}

#[test]
fn modules() {
    main_is("import std/math\nmain = math.sin(math.pi / 6) |> near()\nnear(x) = abs(x - 0.5) < 1e-15", "1");
    let cube = "import \"lib/shape.muru\" as shape\nmain = shape.volume((1, 2, 3))";
    let files = |name: &str| match name {
        "lib/shape.muru" => {
            Some(b"import \"area.muru\"\nexport volume : (i32, i32, i32) -> i32\nvolume(p) = p".to_vec())
        }
        _ => None,
    };
    assert!(
        murulang::compile(cube, &files).err().unwrap()[0].message.contains("`lib/shape.muru` has an error in line 1")
    );
    let files = |name: &str| match name {
        "lib/shape.muru" => Some(
            b"import \"area.muru\"\nexport volume : ((i32, i32, i32)) -> i32\nvolume((a, b, c)) = area.of(a, b) * c"
                .to_vec(),
        ),
        "lib/area.muru" => Some(b"export of : (i32, i32) -> i32\nof(a, b) = a * b".to_vec()),
        _ => None,
    };
    let out = murulang::compile(cube, &files);
    assert_eq!(Runner::new().call(&out.ok().unwrap().wasm, "main", &[]), Ok(vec!["6".into()]));
    let circle = |name: &str| (name == "a.muru").then(|| b"import \"a.muru\" as b\nexport x : i32\nx = 1".to_vec());
    let out = murulang::compile("import \"a.muru\"\nmain = a.x", &circle);
    assert!(out.err().unwrap()[0].message.contains("imports this file again"));
    let library = compile(
        "export twice : i32 -> i32\ntwice(x) = x * 2\nexport slow : i32 -> i32\nslow(0) = 0\nslow(n) = slow(n - 1)",
        true,
    );
    let files = |name: &str| (name == "my.wasm").then(|| library.wasm.clone());
    let out = murulang::compile("import \"my.wasm\"\nmain = my.twice(my.slow(3) + 21)", &files);
    assert_eq!(Runner::new().call(&out.ok().unwrap().wasm, "main", &[]), Ok(vec!["42".into()]));
    let out = murulang::compile("import \"my.wasm\"\nmain = my.twice(1.5)", &files);
    assert!(out.err().unwrap()[0].message.contains("should be `i32`"));
    let out = murulang::compile("import \"my.wasm\"\nmain = my.text", &files);
    assert!(out.err().unwrap()[0].help.as_ref().unwrap().contains("import the `.muru` file"));
    let foreign = |_: &str| Some(b"\0asm\x01\0\0\0".to_vec());
    let out = murulang::compile("import \"c.wasm\"\nmain = 1", &foreign);
    assert!(out.err().unwrap()[0].message.contains("wasn't compiled by Murulang"));
}

#[test]
fn exports_keep_their_types() {
    let source =
        "export f : ((f64, f64), bool) -> (i32, i64)\nf((a, _), b) = (i32(a) + i32(b), 1)\nmain = 2.5\nhidden = 1";
    let out = compile(source, true);
    let types: Vec<String> = murulang::exports(&out.wasm).unwrap().iter().map(|(n, t)| format!("{n} : {t}")).collect();
    assert_eq!(types, ["f : ((f64, f64), bool) -> (i32, i64)", "main : f64"]);
    let args = [Val::F64(3f64.to_bits()), Val::F64(0), Val::I32(1)];
    assert_eq!(Runner::new().call(&out.wasm, "f", &args), Ok(vec!["4".into(), "1".into()]));
}

#[test]
fn damaged_modules_are_refused() {
    let good = compile("export f : i32 -> i32\nf(x) = if x > 3 then f(x - 1) * 5 - 2 else x\nmain = 1.5", true).wasm;
    for n in 0..good.len() {
        let _ = murulang::exports(&good[..n]);
        for value in [0, 0x7f, 0xff] {
            let mut bad = good.clone();
            bad[n] = value;
            // Either refused or compiled, but never a panic.
            let _ = murulang::compile("import \"m\"\nmain = m.f(1)", &|_| Some(bad.clone()));
        }
    }
}

#[test]
fn type_errors() {
    fails("main = 1 + 1.5 + f(2)\nf : i32 -> i32\nf(x) = x", "the two sides of `+` differ");
    fails("main = f(1.5)\nf : i32 -> i32\nf(x) = x", "this should be `i32`");
    fails("f : i32 -> i32\nf(n) = true\nmain = f(1)", "this should be `i32`, but it is `bool`");
    fails("f : i32 -> i32\nf(n) = nosuch(n)\nmain = f(1)", "there is nothing called `nosuch`");
    fails("main = if 1 then 2 else 3", "this should be `bool`");
    fails("main = if true then 2 else false", "but it is `bool`");
    fails("export f : (i32, f64) -> f64\nf(a, b) = a * b", "convert one side");
    fails("f(x) = f(x)\nmain = f(1)", "can't work out what type `f` returns");
    fails("main = 3000000000", "doesn't fit in `i32`");
    fails("main = add(1)\nadd(a, b) = a + b", "`add` takes 2 arguments, but this call has 1");
    fails("main = lenght(1)\nlength(x) = x", "did you mean `length`?");
    fails("main = five()\nfive = 5", "use it without parentheses");
    fails("main = f\nf(x) = x", "needs its arguments");
    fails("f(x) = (x, f(x))\nmain = 1\nexport g : i32 -> i32\ng(x) = x", "");
    fails("export f : int -> int\nf(x) = x", "whole numbers are `i32` or `i64`");
    fails("import \"nope.wasm\"\nmain = 1", "can't find the module");
    fails("main = math.sin(1)", "import std/math");
}

#[test]
fn missing_cases() {
    fails("main = f(1)\nf(0) = 1\nf(1) = 2", "nothing matches `2`");
    fails("main = f(1)\nf(x) if x > 0 = 1\nf(x) if x <= 0 = 2", "nothing matches");
    fails("main = f(true, 1)\nf(true, _) = 1\nf(false, 0) = 2", "nothing matches `false, 1`");
    fails("main = f((1, true))\nf((_, true)) = 1\nf((0 | 1, false)) = 2", "nothing matches `(2, false)`");
    fails("main =\n  match 3\n    0 -> 1", "nothing matches `1`");
    let out = compile("main = f(1)\nf(_) = 1\nf(2) = 2", true);
    assert!(out.warnings[0].message.contains("never be reached"));
}

#[test]
fn syntax_errors() {
    fails("main = 1 +", "expected an expression, found the end of the file");
    fails("main = (1 + 2", "this parenthesis is never closed");
    fails("main = f 1\nf(x) = x", "calls need parentheses");
    fails("f x = x", "parameters go in parentheses");
    fails("main = 1 = 2", "use `==`");
    fails("main = 1 < 2 < 3", "comparisons don't chain");
    fails("main = if true then 1", "always has an `else`");
    fails("main =\n  1\n  2", "this value isn't used");
    fails("main =\n  a = 1", "this block has no result");
    fails("main =\n  a = 1\n  a = 2\n  a", "`a` already has a value");
    fails("export f(x) = x", "needs a type");
    fails("main =\n\t1", "indent with spaces");
    fails("main = 2x", "isn't a valid number");
    fails("main = !true", "write `not x`");
    fails("f() = 1", "a function without parameters is a constant");
    fails("f(1) = 1\ng = 2\nf(_) = 3\nmain = 1", "already defined above");
    fails("f(x) = x + 1", "nothing in this file is exported");
    fails("", "this file has no functions");
    fails("main = 1 |> 2", "`|>` needs a call");
    fails(&format!("main = {}1{}", "(".repeat(5000), ")".repeat(5000)), "nested too deeply");
    fails(&format!("main = 1{}", " + 1".repeat(5000)), "too long");
    // One mistake doesn't hide the next.
    assert_eq!(error("f(x = x\ng y = y\nmain = 1").lines().count(), 2);
}

#[test]
fn nothing_panics_on_broken_source() {
    let source = include_str!("../std/math.muru");
    let chars: Vec<char> = source.chars().collect();
    for n in (0..chars.len()).step_by(7) {
        let cut: String = chars[..n].iter().collect();
        let _ = murulang::compile(&cut, &|_| None);
        let gap: String = chars[..n].iter().chain(chars.get(n + 3..).unwrap_or(&[])).collect();
        let _ = murulang::compile(&gap, &|_| None);
        let _ = murulang::highlight::html(&gap);
    }
}

#[test]
fn warnings() {
    let out = compile("main =\n  a = 1\n  _b = 2\n  3\nunused = 4", true);
    let messages: Vec<&str> = out.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(messages, ["`a` is never used", "`unused` is never used, so it is left out"]);
}

#[test]
fn output_is_small_and_stable() {
    let source = "export fib : i32 -> i32\nfib(n) if n < 2 = n\nfib(n) = fib(n - 1) + fib(n - 2)";
    let out = compile(source, true);
    assert_eq!(out.wasm, compile(source, true).wasm);
    assert!(out.wasm.len() <= 105, "{} bytes\n{}", out.wasm.len(), out.wat());
    // Repeated work is named once, and unused work is gone.
    let out = compile("export f : f64 -> f64\nf(x) =\n  unused = sqrt(x)\n  x * x + x * x + 0.0 * 0.0", true);
    assert_eq!(out.wat().matches("f64.mul").count(), 1, "{}", out.wat());
    assert!(!out.wat().contains("sqrt"));
}

#[test]
fn records() {
    let ball = "type Point = Point(x : f64, y : f64)\ntype Ball = Ball(at : Point, speed : f64)\n\
        b = Ball(speed = 3, at = Point(1, 2))\n";
    let with = |rest: &str| format!("{ball}{rest}");
    main_is(&with("main = (b.at.x, b.at.y, b.speed)"), "1.0 2.0 3.0");
    main_is(&with("main = Point(x = 9, ..b.at).y"), "2.0");
    main_is(&with("main = Ball(at = Point(y = 5, ..b.at), ..b).at == Point(1, 5)"), "1");
    main_is(&with("main = f(b)\nf(Ball(speed = s, ..)) = s"), "3.0");
    main_is(&with("main = f(b)\nf(Ball(at = Point(x = 1, ..), ..)) = 10\nf(_) = 20"), "10");
    // The type of `ball` follows from the field.
    main_is(&with("main = f(b)\nf(ball) = ball.at.x + ball.speed"), "4.0");
    main_is(&with("main = [b][0].speed"), "3.0");
    main_is(&with("main = f(1).at.y\nf(n) = Ball(speed = n, ..b)"), "2.0");
    main_is(&with("main =\n  Ball(at = p, speed = s) = b\n  p.x + s"), "4.0");
    main_is(
        "type P(a, b) = P(one : a, two : b)\nmain = swap(P(1, 2.5)).one\n\
        swap : P(a, b) -> P(b, a)\nswap(p) = P(one = p.two, two = p.one)",
        "2.5",
    );
    main_is(
        "type N = N(v : i32, next : Option(N))\nmain = total(N(1, Some(N(v = 2, next = None))))\n\
        total(n) =\n  match n.next\n    None -> n.v\n    Some(m) -> n.v + total(m)",
        "3",
    );

    fails(&with("main = b.size"), "`Ball` has no field `size` | it has at, speed");
    fails(&with("main = b.sped"), "did you mean `speed`?");
    fails(&with("main = Point(x = 1).x"), "the field `y` is missing");
    fails(&with("main = Point(x = 1, x = 2, y = 3).x"), "`x` is here twice");
    fails(&with("main = Point(x = 1, 2).x"), "expected a field");
    fails(&with("main = f(b)\nf(Ball(speed = s)) = s"), "the field `at` is missing");
    fails(&with("main =\n  p = b.at\n  p.x = 3\n  p.x"), "a value never changes");
    fails(&with("main =\n  p = b.at\n  p.move(3)"), "values don't have functions");
    fails("main = f(3)\nf(n) = n.size", "no type here has a field `size`");
    fails("main = f(3)\nf : i32 -> i32\nf(n) = n.size", "which has no fields");
    fails("type T = A(x : i32) | B\nmain = 1", "only a type with one case can name its fields");
    fails("type T = T(x : i32, i32)\nmain = 1", "either all of the fields have a name, or none");
}

/// The case that decides comes after a value whose type holds itself.
#[test]
fn cases_after_a_recursive_type() {
    main_is(
        "type T = Leaf | Node(T, i32, T)\nmain = f(Leaf, Node(Leaf, 7, Leaf))\n\
         f : (T, T) -> i32\nf(_, Node(_, n, _)) = n\nf(_, Leaf) = 0",
        "7",
    );
}
