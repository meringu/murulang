use murulang::shape::{Shape, compile};

const PLATE: &str = r#"import solid from "solid.wasm"
import math from "math.wasm"

export shape : (f64, f64, f64) -> f64
shape(x, y, z) =
  p = (x, y, z)
  plate = solid.box(p, (60, 30, 6))
  post = solid.cylinder(solid.move(p, (-18, 0, 10)), radius, 20)
  hole = solid.cylinder(solid.move(p, (15, 2 * 1.5, 0)), 4 + math.sin(0.5), 10)
  solid.cut(solid.blend(plate, post, 5), hole)

radius = 7
"#;

fn shape(source: &str) -> Shape {
    compile(source, &|_| None).unwrap_or_else(|e| panic!("{e:?}"))
}

fn values(s: &Shape) -> Vec<f64> {
    s.knobs.iter().map(|k| k.value).collect()
}

#[test]
fn knobs_are_the_numbers_in_the_source() {
    let s = shape(PLATE);
    for k in &s.knobs {
        assert_eq!(PLATE[k.span.start..k.span.end].parse(), Ok(k.value));
    }
    let mut sorted = s.knobs.clone();
    sorted.sort_by_key(|k| k.span.start);
    let sorted: Vec<f64> = sorted.iter().map(|k| k.value).collect();
    let all = [60.0, 30.0, 6.0, -18.0, 0.0, 10.0, 20.0, 15.0, 2.0, 1.5, 0.0, 4.0, 0.5, 10.0, 5.0, 7.0];
    assert_eq!(sorted, all);
}

#[test]
fn distances_match_the_compiled_program() {
    let s = shape(PLATE);
    let k = values(&s);
    assert_eq!(s.distance([0.0, 0.0, 3.0], &k), 0.0);
    assert_eq!(s.distance([25.0, 0.0, 13.0], &k), 10.0);
    // Changing a knob is the same as writing another number.
    let taller = shape(&PLATE.replace("(60, 30, 6)", "(60, 30, 9)"));
    let mut changed = k.clone();
    changed[s.knobs.iter().position(|k| k.value == 6.0).unwrap()] = 9.0;
    for i in 0..200 {
        let p = [(i * 7 % 70) as f64 - 35.0, (i * 11 % 40) as f64 - 20.0, (i * 3 % 30) as f64 - 5.0];
        assert_eq!(s.distance(p, &changed), taller.distance(p, &values(&taller)));
    }
}

#[test]
fn slopes_match_small_steps() {
    let s = shape(PLATE);
    let k = values(&s);
    let mut compared = 0;
    for i in 0..300 {
        let f = i as f64;
        let p = [(f * 7.31) % 70.0 - 35.0, (f * 11.17) % 40.0 - 20.0, (f * 3.37) % 30.0 - 5.0];
        let (v, d) = s.slopes(p, &k);
        assert_eq!(v, s.distance(p, &k));
        for (n, slope) in d.iter().enumerate() {
            let at = |step: f64| {
                let mut all: Vec<f64> = p.iter().chain(&k).copied().collect();
                all[n] += step;
                s.distance([all[0], all[1], all[2]], &all[3..])
            };
            let (left, right) = ((v - at(-1e-6)) / 1e-6, (at(1e-6) - v) / 1e-6);
            // Where the two sides differ, the point is on a crease.
            if (left - right).abs() < 1e-3 {
                assert!((slope - right).abs() < 1e-3, "input {n} at {p:?}: {slope} and {right}");
                compared += 1;
            }
        }
    }
    assert!(compared > 5000);
}

#[test]
fn a_part_can_use_another_part() {
    let post = r#"import solid from "solid.wasm"
export post : ((f64, f64, f64), f64) -> f64
post(p, height) = solid.cut(solid.cylinder(p, 5, height), solid.cylinder(p, 2, height + 2))
"#;
    let wasm = murulang::compile(post, &|_| None).unwrap().wasm;
    let source = r#"import post from "post.wasm"
export shape : (f64, f64, f64) -> f64
shape(x, y, z) = min(post.post((x - 10, y, z), 12), post.post((x + 10, y, z), 30))
"#;
    let s = compile(source, &|f| (f == "post.wasm").then(|| wasm.clone())).unwrap();
    assert_eq!(values(&s), [10.0, 12.0, 10.0, 30.0]);
    assert_eq!(s.distance([10.0, 3.5, 0.0], &values(&s)), -1.5);
    assert_eq!(s.distance([10.0, 0.0, 0.0], &values(&s)), 2.0);
}

#[test]
fn says_what_a_model_cannot_do() {
    let error = |source: &str| compile(source, &|_| None).err().unwrap()[0].message.clone();
    assert_eq!(error("export main : i32\nmain = 1\n"), "a model needs the function `shape`");
    let recursive = "export shape : (f64, f64, f64) -> f64\nshape(x, y, z) = if x > 9 then shape(x - 9, y, z) else x\n";
    assert_eq!(error(recursive), "a model can't use recursion yet, and `shape` does");
}
