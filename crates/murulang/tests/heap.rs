//! Random programs on text and lists. The test works out what each one prints, and every block has to be let go once.

mod common;
use common::{Ran, Runner, compile};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Text(String),
    List(Vec<String>),
    Pair(String, Vec<String>),
    /// `Leaf`, or `Node(Tree, bytes, Tree)`
    Tree(Option<Box<(Value, String, Value)>>),
}

impl Value {
    fn text(self) -> String {
        let Value::Text(t) = self else { panic!("{self:?}") };
        t
    }

    fn list(self) -> Vec<String> {
        let Value::List(l) = self else { panic!("{self:?}") };
        l
    }

    fn all(&self) -> String {
        let Value::Tree(t) = self else { panic!("{self:?}") };
        t.as_ref().map_or("_".into(), |n| format!("({}{}{})", n.0.all(), n.1, n.2.all()))
    }
}

/// The functions that programs use
const LIBRARY: &str = r#"
type Box = Box(label : bytes, items : [bytes])

fill : (Box, bytes) -> Box
fill(box, x) = Box(items = box.items ++ [box.label ++ x], label = x, ..box)

shelve : ([bytes], bytes) -> [bytes]
shelve(list, x) =
  full = list.fold(list, Box(label = x, items = []), fill)
  if full.label == x then full.items else full.items ++ [full.label]

tally : ([bytes], bytes) -> [bytes]
tally(list, x) =
  table = list.fold(list, map.empty, (t, w) => map.update(t, w, x, v => v ++ w))
  map.keys(map.remove(table, x)) ++ map.values(table)

type Tree = Leaf | Node(Tree, bytes, Tree)

twice : bytes -> bytes
twice(x) = x ++ x

swap : (bytes, bytes) -> bytes
swap(a, b) = b ++ "/" ++ a

first : ([bytes], bytes) -> bytes
first([], other) = other
first([x, ..], _) = x

rest : [bytes] -> [bytes]
rest([]) = []
rest([_, ..more]) = more

ends : [bytes] -> [bytes]
ends([a, _, b]) = [b, a]
ends(["a", ..more]) = more ++ ["was a"]
ends(other) = other

head : bytes -> bytes
head("ab" ++ more) = more
head([c, ..more]) if c != 'x' = more ++ byte(c)
head(other) = other

pair : ([bytes], bytes) -> (bytes, [bytes])
pair(list, x) = (first(list, x), [x] ++ list)

grow : (Tree, bytes) -> Tree
grow(Leaf, x) = Node(Leaf, x, Leaf)
grow(Node(l, y, r), x) if x == y = Node(r, y, l)
grow(Node(l, y, r), x) if x < y = Node(grow(l, x), y, r)
grow(Node(l, y, r), x) = Node(l, y, grow(r, x))

left : Tree -> Tree
left(Node(l, _, _)) = l
left(Leaf) = Leaf

all : Tree -> bytes
all(Leaf) = "_"
all(Node(l, x, r)) = "(" ++ all(l) ++ x ++ all(r) ++ ")"

count : (i32, bytes) -> bytes
count(0, x) = x
count(n, x) = count(n - 1, slice(x, 1, len(x)) ++ slice(x, 0, 2))
"#;

fn grow(t: Value, x: String) -> Value {
    let Value::Tree(t) = t else { panic!("a tree") };
    let node = |l, y, r| Value::Tree(Some(Box::new((l, y, r))));
    match t.map(|n| *n) {
        None => node(Value::Tree(None), x, Value::Tree(None)),
        Some((l, y, r)) if x == y => node(r, y, l),
        Some((l, y, r)) if x < y => node(grow(l, x), y, r),
        Some((l, y, r)) => node(l, y, grow(r, x)),
    }
}

/// Texts are ASCII, so that slices are text too.
fn cut(s: &str, from: i64, to: i64) -> String {
    let start = from.clamp(0, s.len() as i64);
    s[start as usize..to.clamp(start, s.len() as i64) as usize].to_string()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Text,
    List,
    Tree,
}

struct Writer {
    r: Random,
    names: Vec<(String, Kind, Value)>,
    next: usize,
}

impl Writer {
    /// An expression, and what it is worth.
    fn expr(&mut self, kind: Kind, depth: usize) -> (String, Value) {
        let fit: Vec<usize> = (0..self.names.len()).filter(|&i| self.names[i].1 == kind).collect();
        if !fit.is_empty() && (depth == 0 || self.r.below(4) == 0) {
            let (name, _, value) = &self.names[fit[self.r.below(fit.len())]];
            return (name.clone(), value.clone());
        }
        if depth == 0 {
            return match kind {
                Kind::Text => {
                    let t = ["", "a", "ab", "xyz", "longer text that takes more room"][self.r.below(5)];
                    (format!("\"{t}\""), Value::Text(t.into()))
                }
                Kind::List => match self.r.below(3) {
                    0 => ("[\"p\", \"q\", \"r\"]".into(), Value::List(vec!["p".into(), "q".into(), "r".into()])),
                    1 => ("[\"a\"]".into(), Value::List(vec!["a".into()])),
                    _ => ("rest([\"\"])".into(), Value::List(vec![])),
                },
                Kind::Tree => ("Leaf".into(), Value::Tree(None)),
            };
        }
        let d = depth - 1;
        if self.r.below(6) == 0 {
            let ((a, va), (b, vb)) = (self.expr(Kind::Text, d), self.expr(Kind::Text, d));
            let ((x, vx), (y, vy)) = (self.expr(kind, d), self.expr(kind, d));
            return (format!("(if {a} < {b} then {x} else {y})"), if va.text() < vb.text() { vx } else { vy });
        }
        match kind {
            Kind::Text => {
                let (a, va) = self.expr(Kind::Text, d);
                let va = va.text();
                let (text, value) = match self.r.below(8) {
                    0 | 1 => {
                        let (b, vb) = self.expr(Kind::Text, d);
                        (format!("({a} ++ {b})"), va + &vb.text())
                    }
                    2 => (format!("twice({a})"), va.clone() + &va),
                    3 => {
                        let (b, vb) = self.expr(Kind::Text, d);
                        (format!("swap({a}, {b})"), vb.text() + "/" + &va)
                    }
                    4 => {
                        let (l, vl) = self.expr(Kind::List, d);
                        (format!("first({l}, {a})"), vl.list().first().cloned().unwrap_or(va))
                    }
                    5 => {
                        let (from, to) = (self.r.below(5) as i64 - 1, self.r.below(9) as i64);
                        (format!("slice({a}, {from}, {to})"), cut(&va, from, to))
                    }
                    6 => {
                        let value = match va.strip_prefix("ab") {
                            Some(more) => more.to_string(),
                            None if va.is_empty() || va.starts_with('x') => va.clone(),
                            None => format!("{}{}", &va[1..], &va[..1]),
                        };
                        (format!("head({a})"), value)
                    }
                    _ => {
                        let n = self.r.below(4);
                        let value = (0..n).fold(va, |x, _| cut(&x, 1, x.len() as i64) + &cut(&x, 0, 2));
                        (format!("count({n}, {a})"), value)
                    }
                };
                (text, Value::Text(value))
            }
            Kind::List => {
                let (l, vl) = self.expr(Kind::List, d);
                let vl = vl.list();
                let (text, value) = match self.r.below(10) {
                    8 => {
                        let (a, va) = self.expr(Kind::Text, d);
                        let va = va.text();
                        let (mut label, mut items) = (va.clone(), vec![]);
                        for x in vl {
                            items.push(label + &x);
                            label = x;
                        }
                        if label != va {
                            items.push(label);
                        }
                        (format!("shelve({l}, {a})"), items)
                    }
                    9 => {
                        let (a, va) = self.expr(Kind::Text, d);
                        let va = va.text();
                        let mut table = std::collections::BTreeMap::new();
                        for x in vl {
                            table.entry(x.clone()).or_insert(va.clone()).push_str(&x);
                        }
                        let keys = table.keys().filter(|k| **k != va).cloned();
                        (format!("tally({l}, {a})"), keys.chain(table.values().cloned()).collect())
                    }
                    0 | 1 => {
                        let (m, vm) = self.expr(Kind::List, d);
                        (format!("({l} ++ {m})"), [vl, vm.list()].concat())
                    }
                    2 => {
                        let ((a, va), (b, vb)) = (self.expr(Kind::Text, d), self.expr(Kind::Text, d));
                        (format!("([{a}, {b}] ++ {l})"), [vec![va.text(), vb.text()], vl].concat())
                    }
                    3 => (format!("rest({l})"), vl.get(1..).unwrap_or(&[]).to_vec()),
                    4 => {
                        // The function keeps a value from around it.
                        let (a, va) = self.expr(Kind::Text, d);
                        let (va, x) = (va.text(), self.name());
                        let value = vl.iter().map(|x| format!("{x}{va}{x}")).collect();
                        (format!("list.map({l}, {x} => {x} ++ {a} ++ {x})"), value)
                    }
                    5 => {
                        let mut value = vl;
                        value.sort();
                        (format!("list.sort({l}, (a, b) => a < b)"), value)
                    }
                    6 => {
                        let value = match &vl[..] {
                            [a, _, b] => vec![b.clone(), a.clone()],
                            [a, more @ ..] if a == "a" => [more, &["was a".to_string()]].concat(),
                            other => other.to_vec(),
                        };
                        (format!("ends({l})"), value)
                    }
                    _ => {
                        let (a, va) = self.expr(Kind::Text, d);
                        let va = va.text();
                        let value = vl.into_iter().filter(|x| *x != va).collect();
                        let x = self.name();
                        (format!("list.filter({l}, {x} => {x} != {a})"), value)
                    }
                };
                (text, Value::List(value))
            }
            Kind::Tree => {
                let (t, vt) = self.expr(Kind::Tree, d);
                match self.r.below(5) {
                    0 => {
                        let Value::Tree(inner) = vt else { panic!("a tree") };
                        (format!("left({t})"), inner.map_or(Value::Tree(None), |n| n.0))
                    }
                    1 => {
                        let ((x, vx), (u, vu)) = (self.expr(Kind::Text, d), self.expr(Kind::Tree, d));
                        (format!("Node({t}, {x}, {u})"), Value::Tree(Some(Box::new((vt, vx.text(), vu)))))
                    }
                    2 => {
                        let (l, vl) = self.expr(Kind::List, d);
                        (format!("list.fold({l}, {t}, grow)"), vl.list().into_iter().fold(vt, grow))
                    }
                    _ => {
                        let (x, vx) = self.expr(Kind::Text, d);
                        (format!("grow({t}, {x})"), grow(vt, vx.text()))
                    }
                }
            }
        }
    }

    fn name(&mut self) -> String {
        self.next += 1;
        format!("x{}", self.next)
    }

    /// A program and its output.
    fn program(&mut self) -> (String, String) {
        let mut source = String::from("import std/bytes\nimport std/io\nimport std/list\nimport std/map\n\nmain! =\n");
        let mut out = String::new();
        for _ in 0..8 {
            let kind = [Kind::Text, Kind::List, Kind::Tree][self.r.below(3)];
            let (text, value) = self.expr(kind, 3);
            let size = match &value {
                Value::Text(t) => t.len(),
                Value::List(l) => l.iter().map(|x| x.len() + 1).sum(),
                v => v.all().len(),
            };
            if size > 20_000 {
                continue;
            }
            let name = self.name();
            source += &format!("  {name} = {text}\n");
            let (print, line) = match (kind, &value) {
                (Kind::Text, Value::Text(t)) => (name.clone(), t.clone()),
                (Kind::List, Value::List(l)) => (format!("bytes.join({name}, \",\")"), l.join(",")),
                _ => (format!("all({name})"), value.all()),
            };
            if self.r.below(2) == 0 {
                source += &format!("  io.print!({print} ++ \"\\n\")\n");
                out += &(line + "\n");
            }
            if let (Kind::List, Value::List(l)) = (kind, &value)
                && self.r.below(3) == 0
            {
                let (a, b) = (self.name(), self.name());
                source += &format!("  ({a}, {b}) = pair({name}, \"z\")\n");
                let Value::Pair(x, y) =
                    Value::Pair(l.first().cloned().unwrap_or("z".into()), [vec!["z".to_string()], l.clone()].concat())
                else {
                    unreachable!()
                };
                self.names.push((a, Kind::Text, Value::Text(x)));
                self.names.push((b, Kind::List, Value::List(y)));
            }
            self.names.push((name, kind, value));
        }
        source += "  io.print!(\"end\")\n";
        (source + LIBRARY, out + "end")
    }
}

#[test]
fn random_programs_print_what_they_should() {
    let threads: Vec<_> = (0..4).map(|t| std::thread::spawn(move || check((1..=200).skip(t).step_by(4)))).collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
}

fn check(seeds: impl Iterator<Item = u64>) {
    let runner = Runner::new();
    let folder = std::env::temp_dir();
    for seed in seeds {
        let r = Random(seed.wrapping_mul(0x9e3779b97f4a7c15) | 1);
        let (source, want) = Writer { r, names: vec![], next: 0 }.program();
        for optimise in [false, true] {
            let got = runner.command(&compile(&source, optimise), &[], b"", &folder);
            let want = Ran { code: 0, out: want.clone(), err: String::new() };
            assert!(got == want, "seed {seed}, optimise: {optimise}\n{source}\ngot: {got:?}\nwanted: {want:?}");
        }
    }
}
