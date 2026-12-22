//! Text, lists and types with cases. Each program runs with and without the optimiser, and has to give back all memory.

mod common;
use common::{Ran, Runner, compile};

#[track_caller]
fn prints(source: &str, want: &str) {
    prints_with(source, &[], "", want);
}

#[track_caller]
fn prints_with(source: &str, args: &[&str], input: &str, want: &str) {
    let folder = std::env::temp_dir();
    for optimise in [false, true] {
        let got = Runner::new().command(&compile(source, optimise), args, input.as_bytes(), &folder);
        assert_eq!(got, Ran { code: 0, out: want.into(), err: String::new() }, "optimise: {optimise}\n{source}");
    }
}

/// `body` is the value of `main!`, as bytes.
#[track_caller]
fn gives(body: &str, want: &str) {
    prints(&format!("import std/io\nimport std/bytes\nimport std/list\nmain! = io.print!(text)\ntext = {body}"), want);
}

#[test]
fn hello() {
    prints("import std/io\nmain! = io.print!(\"Hello\\n\")", "Hello\n");
    prints("import std/io\nmain!([]) = io.print!(\"none\")\nmain!([a, ..]) = io.print!(a)", "none");
    prints_with("import std/io\nmain!([]) = io.print!(\"none\")\nmain!([a, ..]) = io.print!(a)", &["x", "y"], "", "x");
}

#[test]
fn joining() {
    gives("\"a\" ++ \"b\" ++ \"c\"", "abc");
    gives("bytes.repeat(\"ab\", 5) ++ \"\"", "ababababab");
    gives("twice(bytes.repeat(\"ab\", 2))\ntwice(x) = x ++ x ++ x", "abababababab");
    // The first use may not change what the second sees.
    gives("both(bytes.repeat(\"-\", 3))\nboth(x) =\n  a = x ++ \"1\"\n  b = x ++ \"2\"\n  a ++ b ++ x", "---1---2---");
    gives("slice(\"hello\", 1, 3) ++ slice(\"hello\", 3, 99) ++ slice(\"hello\", 4, 2)", "ello");
    gives("if \"abc\" < \"abd\" and \"ab\" < \"abc\" and \"b\" > \"abc\" then \"yes\" else \"no\"", "yes");
}

#[test]
fn text_library() {
    gives("bytes.join(bytes.split(\"a,b,,c\", ','), \";\")", "a;b;;c");
    gives("bytes.join(bytes.lines(\"a\\nb\\n\\nc\"), \"|\")", "a|b||c");
    gives("bytes.join(bytes.words(\"  one two\\n three \"), \"|\")", "one|two|three");
    gives("bytes.trim(\"  a b \\n\") ++ bytes.upper(\"xYz1\")", "a bXYZ1");
    gives(
        "bytes.from_int(-1203) ++ bytes.from_int(0) ++ bytes.from_int(9223372036854775807)",
        "-120309223372036854775807",
    );
    gives(
        "bytes.from_float(3.14159, 2) ++ \" \" ++ bytes.from_float(-0.999, 1) ++ \" \" ++ bytes.from_float(2.5, 0)",
        "3.14 -1.0 3",
    );
    gives(
        "show(bytes.to_int(\"-42\")) ++ show(bytes.to_int(\"4x\")) ++ show(bytes.to_int(\"\"))\nshow(None) = \"none\"\nshow(Some(n)) = bytes.from_int(n + 1)",
        "-41nonenone",
    );
    gives("bytes.join(bytes.characters(\"aé€\"), \"-\")", "a-é-€");
    gives("bytes.pad_left(\"7\", 3) ++ bytes.pad_right(\"8\", 3) ++ \"|\"", "  78  |");
    gives(
        "if bytes.contains(\"hello\", \"ell\") and not bytes.contains(\"hello\", \"elo\") then \"ok\" else \"bad\"",
        "ok",
    );
}

#[test]
fn lists() {
    let show = "\nshow(l) = bytes.join(list.map(l, n => bytes.from_int(i64(n))), \" \")\nshow : [i32] -> bytes";
    gives(&format!("show([3, 1, 2]){show}"), "3 1 2");
    gives(&format!("show(list.sort([3, 1, 2, 9, 7, 7, 0], (a, b) => a < b)){show}"), "0 1 2 3 7 7 9");
    gives(&format!("show(list.reverse(list.range(0, 5)) ++ [9]){show}"), "4 3 2 1 0 9");
    gives(&format!("show(list.filter(list.range(0, 10), n => n % 3 == 0)){show}"), "0 3 6 9");
    gives(&format!("show([list.fold([1, 2, 3], 0, (sum, x) => sum + x)]){show}"), "6");
    gives(&format!("show([[1, 2], [3]][1] ++ [len([1, 2])]){show}"), "3 2");
    gives("bytes.join(list.sort([\"pear\", \"fig\", \"apple\" ++ \"s\"], (a, b) => a < b), \" \")", "apples fig pear");
    gives(
        "if [1, 2] == [1, 2] and [\"a\"] != [\"b\"] and [1] < [1, 0] and list.contains([\"x\", \"y\"], \"y\") then \"ok\" else \"bad\"",
        "ok",
    );
    gives("bytes.join(copies([\"a\" ++ \"b\"]), \",\")\ncopies(l) = l ++ l ++ list.map(l, x => x ++ x)", "ab,ab,abab");
}

#[test]
fn functions_keep_what_is_around_them() {
    gives(
        "bytes.join(all(\"<\" ++ \">\"), \"\")\nall(mark) = list.map([\"a\", \"b\"], x => mark ++ x ++ mark)",
        "<>a<><>b<>",
    );
    gives(
        "bytes.join(outer(\"-\"), \"\")\nouter(m) = list.map([\"a\", \"b\"], x => bytes.join(list.map([\"c\", \"d\"], y => x ++ m ++ y), \".\"))",
        "a-c.a-db-c.b-d",
    );
}

#[test]
fn types_with_cases() {
    let tree = "type Tree = Leaf | Node(Tree, bytes, Tree)
insert : (Tree, bytes) -> Tree
insert(Leaf, x) = Node(Leaf, x, Leaf)
insert(Node(l, y, r), x) if x < y = Node(insert(l, x), y, r)
insert(Node(l, y, r), x) = Node(l, y, insert(r, x))
all : Tree -> [bytes]
all(Leaf) = []
all(Node(l, x, r)) = all(l) ++ [x] ++ all(r)
";
    gives(
        &format!("bytes.join(all(list.fold(bytes.words(\"the quick brown fox jumps\"), Leaf, insert)), \" \")\n{tree}"),
        "brown fox jumps quick the",
    );
    gives(
        &format!(
            "if same(insert(Leaf, \"a\")) then \"ok\" else \"bad\"\nsame(t) = t == t and t != Leaf and Leaf < t\n{tree}"
        ),
        "ok",
    );
    let shape = "type Shape = Dot | Circle(f64) | Named(bytes, Shape2)\ntype Shape2 = Square(f64, i32) | Text(bytes)\n";
    gives(
        &format!(
            "name(Named(\"a\" ++ \"b\", Text(\"c\" ++ \"d\"))) ++ name(Dot) ++ name(Circle(2.0)) ++ name(Named(\"x\", Square(1.0, 2)))\nname(Dot) = \".\"\nname(Circle(r)) if r > 1 = \"O\"\nname(Circle(_)) = \"o\"\nname(Named(n, Text(t))) = n ++ t\nname(Named(n, Square(_, i))) = n ++ bytes.from_int(i64(i))\n{shape}"
        ),
        "abcd.Ox2",
    );
}

#[test]
fn patterns_on_text() {
    let f = "\nf(\"\") = \"empty\"\nf(\"--\" ++ name) = \"long \" ++ name\nf([45, letter, ..rest]) = \"short \" ++ byte(letter) ++ rest\nf(\"help\") = \"!\"\nf(other) = other";
    gives(
        &format!("bytes.join(list.map([\"\", \"--all\", \"-xy\", \"help\", \"helps\"], f), \",\"){f}"),
        "empty,long all,short xy,!,helps",
    );
}

#[test]
fn reading_and_effects_stay_in_order() {
    prints_with(
        "import std/io\nmain! =\n  match io.read_all!(io.stdin)\n    Ok(text) -> io.print!(text ++ text)\n    Error(why) -> io.warn!(why)",
        &[],
        "abc",
        "abcabc",
    );
    prints_with(
        "import std/io\nmain! =\n  first = io.read_at_most!(io.stdin, 2)\n  match (first, io.read_all!(io.stdin))\n    (Ok(a), Ok(b)) -> io.print!(b ++ \"-\" ++ a)\n    _ -> ()",
        &[],
        "abcde",
        "cde-ab",
    );
    prints(
        "import std/io\nmain! =\n  a = say!(1)\n  _ = say!(2)\n  b = say!(3)\n  if b * 0 + say!(4) * 0 == 0 then io.print!(\"!\") else ()\n  _ = a\n  ()\nsay!(n) =\n  io.print!(byte('0' + n))\n  n",
        "1234!",
    );
    // The call comes before the addition, and prints first.
    prints(
        "import std/io\nmain! =\n  _ = down!(3)\n  ()\ndown!(0) = 0\ndown!(n) = down!(n - 1) + say!(n)\nsay!(n) =\n  io.print!(byte('0' + n))\n  n",
        "123",
    );
}

#[test]
fn exit_codes_and_stops() {
    let run = |s: &str| Runner::new().command(&compile(s, true), &["a", "b"], b"", &std::env::temp_dir());
    assert_eq!(run("main!(args) = len(args) + 1").code, 3);
    assert_eq!(run("main! = 0").code, 0);
    assert_eq!(run("import std/process\nmain! =\n  process.exit!(4)\n  process.exit!(5)").code, 4);
    let stopped = run("main!(args) = len(args[2])");
    assert_eq!((stopped.code, stopped.err.contains("unreachable")), (134, true), "{stopped:?}");
}

#[test]
fn links_and_places_in_files() {
    let folder = std::env::temp_dir().join(format!("murulang-links-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let source = "import std/file\nimport std/io\nimport std/bytes
main! =
  say!(\"write\", file.write!(\"a\", \"0123456789\"))
  say!(\"link\", file.make_link!(\"l\", \"a\"))
  say!(\"name\", file.add_name!(\"a\", \"b\"))
  say!(\"time\", file.set_time!(\"a\", 1500000000000000000))
  match (file.read_link!(\"l\"), file.info!(\"l\"), file.link_info!(\"l\"), file.info!(\"b\"))
    (Ok(to), Ok(a), Ok(l), Ok(b)) if a.kind == file.File and l.kind == file.Link and a.id == b.id and l.id != a.id ->
      io.print!(to ++ \" \" ++ bytes.from_int(a.names) ++ \" \" ++ bytes.from_int(b.modified) ++ \"\\n\")
    _ -> io.print!(\"no\\n\")
  match file.open_end!(\"a\")
    Ok(s) ->
      say!(\"size\", io.set_size!(s, 4))
      say!(\"sync\", io.sync!(s))
      io.close!(s)
    Error(why) -> io.print!(why)
  match file.open!(\"b\")
    Ok(s) ->
      say!(\"seek\", io.seek!(s, 1))
      match (io.read!(s), io.place!(s))
        (Ok(t), Ok(n)) -> io.print!(t ++ \" \" ++ bytes.from_int(n) ++ \"\\n\")
        _ -> io.print!(\"no\\n\")
    Error(why) -> io.print!(why)
  say!(\"not a link\", file.read_link!(\"a\"))
say! : (bytes, Result(a)) -> ()
say!(what, Ok(_)) = io.print!(what ++ \"\\n\")
say!(what, Error(why)) = io.print!(what ++ \": \" ++ why ++ \"\\n\")
";
    let want =
        "write\nlink\nname\ntime\na 2 1500000000000000000\nsize\nsync\nseek\n123 4\nnot a link: Invalid argument\n";
    for optimise in [false, true] {
        let got = Runner::new().command(&compile(source, optimise), &[], b"", &folder);
        assert_eq!(got, Ran { code: 0, out: want.into(), err: String::new() });
        for name in ["a", "b", "l"] {
            std::fs::remove_file(folder.join(name)).unwrap();
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn files() {
    let folder = std::env::temp_dir().join(format!("murulang-files-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("open")).unwrap();
    let source = "import std/file\nimport std/io\nimport std/list\nimport std/bytes
main! =
  say!(\"make\", file.make_folder!(\"d\"))
  say!(\"again\", file.make_folder!(\"/d\"))
  say!(\"write\", file.write!(\"d/a.txt\", \"one\"))
  say!(\"append\", file.append!(\"d//a.txt\", \" two\"))
  say!(\"move\", file.rename!(\"d/a.txt\", \"d/b.txt\"))
  say!(\"other\", file.write!(\"d/c\", bytes.repeat(\"x\", 100000)))
  match file.read!(\"d/b.txt\")
    Ok(text) -> io.print!(text ++ \"\\n\")
    Error(why) -> io.warn!(why)
  match file.list!(\"d\")
    Ok(names) -> io.print!(bytes.join(list.sort(list.map(names, ((n, k)) => if k == file.File then n else n ++ \"?\"), (a, b) => a < b), \" \") ++ \"\\n\")
    Error(why) -> io.warn!(why)
  match file.stat!(\"d/c\")
    Ok((_, size)) -> io.print!(bytes.from_int(size) ++ \"\\n\")
    Error(why) -> io.warn!(why)
  say!(\"full\", file.remove_folder!(\"d\"))
  say!(\"b\", file.remove!(\"d/b.txt\"))
  say!(\"c\", file.remove!(\"d/c\"))
  say!(\"gone\", file.remove!(\"d/c\"))
  say!(\"folder\", file.remove_folder!(\"d\"))
  say!(\"inside\", file.write!(\"/open/a\", \"one\"))
  say!(\"inside\", file.remove!(\"open/a\"))
  say!(\"itself\", file.remove_folder!(\"/open\"))
  say!(\"itself\", file.make_folder!(\"open\"))
say!(what, Ok(())) = io.print!(what ++ \"\\n\")
say!(what, Error(why)) = io.print!(what ++ \": \" ++ why ++ \"\\n\")
";
    let want = "make\nagain: File exists\nwrite\nappend\nmove\nother\none two\nb.txt c\n100000\nfull: Directory not empty\nb\nc\ngone: No such file or directory\nfolder\ninside\ninside\nitself\nitself\n";
    for optimise in [false, true] {
        let got = Runner::new().command(&compile(source, optimise), &[], b"", &folder);
        assert_eq!(got, Ran { code: 0, out: want.into(), err: String::new() });
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
