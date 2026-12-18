//! Random programs must give the same result with and without the optimiser.

mod common;
use common::{Runner, compile};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

struct Writer {
    r: Random,
    names: Vec<(String, &'static str)>,
    next: usize,
    /// How many of the functions `f0`, `f1`, ... may be called here.
    callable: usize,
}

impl Writer {
    fn literal(&mut self, ty: &str) -> String {
        let s = match ty {
            "bool" => self.r.pick(&["true", "false"]),
            "f64" => self.r.pick(&["0.0", "1.0", "2.0", "0.5", "-3.25", "1e10", "0.1", "-0.0"]),
            _ => self.r.pick(&["0", "1", "2", "-1", "7", "31", "100", "0x7fffffff", "-5"]),
        };
        s.to_string()
    }

    fn expr(&mut self, ty: &'static str, depth: usize) -> String {
        if depth == 0 || self.r.below(8) == 0 {
            let fit: Vec<String> = self.names.iter().filter(|n| n.1 == ty).map(|n| n.0.clone()).collect();
            if !fit.is_empty() && self.r.below(4) > 0 {
                return fit[self.r.below(fit.len())].clone();
            }
            return self.literal(ty);
        }
        let d = depth - 1;
        match self.r.below(10) {
            0 | 1 => {
                let (c, a, b) = (self.expr("bool", d), self.expr(ty, d), self.expr(ty, d));
                return format!("(if {c} then {a} else {b})");
            }
            2 if self.callable > 0 => {
                let f = self.r.below(self.callable);
                let call = format!("f{f}({}, {}, {})", self.expr("i32", d), self.expr("i64", d), self.expr("f64", d));
                let name = match ty {
                    "i32" => "first",
                    "i64" => "second",
                    "f64" => "third",
                    _ => return format!("(first({call}) > 0)"),
                };
                return format!("{name}({call})");
            }
            _ => {}
        }
        match ty {
            "bool" => match self.r.below(4) {
                0 => format!("(not {})", self.expr("bool", d)),
                1 => {
                    let op = self.r.pick(&["and", "or", "==", "!="]);
                    format!("(({}) {op} ({}))", self.expr("bool", d), self.expr("bool", d))
                }
                _ => {
                    let t = ["i32", "i64", "f64"][self.r.below(3)];
                    let op = self.r.pick(&["==", "!=", "<", "<=", ">", ">="]);
                    let a = self.expr(t, d);
                    // Naming the type keeps two literals from both being i32.
                    format!("({t}({a}) {op} {})", self.expr(t, d))
                }
            },
            "f64" => match self.r.below(4) {
                0 => {
                    let f = self.r.pick(&["abs", "floor", "ceil", "trunc", "round", "-"]);
                    format!("({f}({}))", self.expr("f64", d))
                }
                1 => {
                    let t = ["i32", "i64", "bool"][self.r.below(3)];
                    let inner = self.expr(t, d);
                    if t == "bool" { format!("f64({inner})") } else { format!("f64({t}({inner}))") }
                }
                _ => {
                    let op = self.r.pick(&["+", "-", "*", "/", "%"]);
                    format!("({} {op} {})", self.expr("f64", d), self.expr("f64", d))
                }
            },
            _ => match self.r.below(6) {
                0 => {
                    let f = self.r.pick(&["abs", "popcount", "leading_zeros", "trailing_zeros", "-"]);
                    format!("({f}({}))", self.expr(ty, d))
                }
                1 => format!("{ty}({})", self.expr("f64", d)),
                2 => format!(
                    "{}({}, {})",
                    self.r.pick(&["min", "max", "rotate_left", "rotate_right"]),
                    self.expr(ty, d),
                    self.expr(ty, d)
                ),
                _ => {
                    let op = self.r.pick(&["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", ">>>"]);
                    let (a, b) = (self.expr(ty, d), self.expr(ty, d));
                    // Keep most divisors away from zero, or nearly every program would stop.
                    if matches!(op, "/" | "%") && self.r.below(40) > 0 {
                        format!("({a} {op} ({b} | 1))")
                    } else {
                        format!("({a} {op} {b})")
                    }
                }
            },
        }
    }

    fn function(&mut self, n: usize) -> String {
        self.callable = n;
        self.names = vec![("a".into(), "i32"), ("b".into(), "i64"), ("c".into(), "f64")];
        let mut out = format!("f{n} : (i32, i64, f64) -> (i32, i64, f64)\nf{n}(a, b, c) =\n");
        for _ in 0..self.r.below(5) {
            let ty = ["i32", "i64", "f64", "bool"][self.r.below(4)];
            let value = self.expr(ty, 3);
            let name = format!("x{}", self.next);
            self.next += 1;
            // Conversions fix the type of literals; a bool needs none.
            let value = if ty == "bool" { value } else { format!("{ty}({value})") };
            out += &format!("  {name} = {value}\n");
            self.names.push((name, ty));
        }
        out += &format!("  ({}, {}, {})\n", self.expr("i32", 4), self.expr("i64", 4), self.expr("f64", 4));
        out
    }
}

#[test]
fn random_programs_are_unchanged() {
    let threads: Vec<_> = (0..4).map(|t| std::thread::spawn(move || check((1..=600).skip(t).step_by(4)))).collect();
    let finished: usize = threads.into_iter().map(|t| t.join().unwrap()).sum();
    assert!(finished > 300, "only {finished} programs finished; the rest divided by zero");
}

/// Returns how many programs ran to the end.
fn check(seeds: impl Iterator<Item = u64>) -> usize {
    let runner = Runner::new();
    let mut finished = 0;
    for seed in seeds {
        let mut w =
            Writer { r: Random(seed.wrapping_mul(0x9e3779b97f4a7c15) | 1), names: vec![], next: 0, callable: 0 };
        let mut source = String::from(
            "type R = (i32, i64, f64)\nfirst : (R) -> i32\nfirst((x, _, _)) = x\nsecond : (R) -> i64\nsecond((_, x, _)) = x\nthird : (R) -> f64\nthird((_, _, x)) = x\n",
        );
        for n in 0..4 {
            source += &w.function(n);
        }
        // Counting down while adding is what becomes a loop.
        source += "loop : (i32, i32) -> i32\nloop(n, a) if n <= 0 = a\nloop(n, a) if a & 1 == 0 = a * 3 + loop(n - 1, a + n)\nloop(n, a) = loop(n - 1, a - 3)\n";
        source += "main = (f3(5, -7, 2.5), f3(0, 1, -0.0), f2(-100, 1234567, 1e-3), loop(50, 12))\n";
        let plain = runner.call(&compile(&source, false).wasm, "main", &[]);
        let fast = runner.call(&compile(&source, true).wasm, "main", &[]);
        // The optimiser may drop a division by zero whose result isn't used, so only finished runs are compared.
        if plain.is_ok() {
            finished += 1;
            assert_eq!(plain, fast, "seed {seed}\n{source}");
        }
    }
    finished
}
