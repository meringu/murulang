//! What `parts` says about the values of an export.

use murulang::parts::parts;

const SOURCE: &str = "\
type Op = Add | Load(i32)
type Write = Write(on : bool, value : i64)
type State = State(pc : i64, last : Write, op : Op)

host regs : i32 -> i64 from \"memory\"

export start : State
start = State(pc = 4096, last = Write(false, 0), op = Load(3))

export step : (State, i32) -> (State, i64)
step(s, n) = (State(pc = s.pc + 4, last = Write(true, regs(n)), ..s), s.pc)
";

#[test]
fn ports_have_names() {
    let p = parts(SOURCE, &|_| None).unwrap_or_else(|e| panic!("{e:?}"));
    let step = p.exports.iter().find(|e| e.name == "step").unwrap();
    let names = |ports: &[murulang::parts::Port]| ports.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&step.params[0]), ["pc", "last.on", "last.value", "op.case", "op.0"]);
    assert_eq!(names(&step.params[1]), [""]);
    assert_eq!(names(&step.result), ["0.pc", "0.last.on", "0.last.value", "0.op.case", "0.op.0", "1"]);
    assert!(step.params[0][1].bool);
    assert_eq!(step.params[0][3].cases, Some(2));
    // The names stand for the values of the function itself.
    for e in &p.exports {
        let f = &p.funcs[e.func];
        assert_eq!(e.params.iter().flatten().map(|p| p.ty).collect::<Vec<_>>(), f.locals[..f.params]);
        assert_eq!(e.result.iter().map(|p| p.ty).collect::<Vec<_>>(), f.results);
    }
}
