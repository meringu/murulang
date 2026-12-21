use murulang::shape::{self, Files, Shape};
use murulang::tape::{LANES, Nothing, Outside, Range, Scratch, outside_module};

/// Modules by name, and programs by the name of their module.
#[derive(Default)]
struct Given(Vec<(&'static str, Vec<u8>)>, Vec<(&'static str, &'static str)>);

impl Files for Given {
    fn module(&self, file: &str) -> Option<Vec<u8>> {
        self.0.iter().find(|f| f.0 == file).map(|f| f.1.clone())
    }
    fn source(&self, file: &str) -> Option<String> {
        self.1.iter().find(|f| f.0 == file).map(|f| f.1.to_string())
    }
}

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
    shape::compile(source, &Given::default()).unwrap_or_else(|e| panic!("{e:?}"))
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
    assert_eq!(s.distance([0.0, 0.0, 3.0], &k, &Nothing), 0.0);
    assert_eq!(s.distance([25.0, 0.0, 13.0], &k, &Nothing), 10.0);
    // Changing a knob is the same as writing another number.
    let taller = shape(&PLATE.replace("(60, 30, 6)", "(60, 30, 9)"));
    let mut changed = k.clone();
    changed[s.knobs.iter().position(|k| k.value == 6.0).unwrap()] = 9.0;
    for i in 0..200 {
        let p = [(i * 7 % 70) as f64 - 35.0, (i * 11 % 40) as f64 - 20.0, (i * 3 % 30) as f64 - 5.0];
        assert_eq!(s.distance(p, &changed, &Nothing), taller.distance(p, &values(&taller), &Nothing));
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
        let (v, d) = s.slopes(p, &k, &Nothing);
        assert_eq!(v, s.distance(p, &k, &Nothing));
        for (n, slope) in d.iter().enumerate() {
            let at = |step: f64| {
                let mut all: Vec<f64> = p.iter().chain(&k).copied().collect();
                all[n] += step;
                s.distance([all[0], all[1], all[2]], &all[3..], &Nothing)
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
    let s = shape::compile(source, &Given(vec![("post.wasm", wasm)], vec![("post.wasm", post)])).unwrap();
    assert_eq!(values(&s), [10.0, 12.0, 10.0, 30.0]);
    assert_eq!(s.distance([10.0, 3.5, 0.0], &values(&s), &Nothing), -1.5);
    assert_eq!(s.distance([10.0, 0.0, 0.0], &values(&s), &Nothing), 2.0);
    assert_eq!(s.knobs[1].label, "height");
}

#[test]
fn says_what_a_model_cannot_do() {
    let error = |source: &str| shape::compile(source, &Given::default()).err().unwrap()[0].message.clone();
    assert_eq!(error("export main : i32\nmain = 1\n"), "a model needs the function `shape`");
    let recursive = "export shape : (f64, f64, f64) -> f64\nshape(x, y, z) = if x > 9 then shape(x - 9, y, z) else x\n";
    assert_eq!(error(recursive), "a model can't use recursion yet, and `shape` does");
}

#[test]
fn numbers_are_named_after_what_they_are_for() {
    let s = shape(PLATE);
    let label = |value: f64| s.knobs.iter().find(|k| k.value == value).unwrap().label.clone();
    assert_eq!(label(60.0), "width");
    assert_eq!(label(-18.0), "right");
    assert_eq!(label(15.0), "right");
    assert_eq!(label(1.5), "back");
    assert_eq!(label(5.0), "size");
    assert_eq!(label(7.0), "radius");
}

#[test]
fn says_where_the_shape_can_be_added_to() {
    let end = shape(PLATE).ending.unwrap();
    assert_eq!(&PLATE[end.span.start..end.span.end], "solid.cut(solid.blend(plate, post, 5), hole)");
    assert_eq!((end.point.as_str(), end.solid.as_deref(), end.brackets), ("p", Some("solid"), false));
    let short = "export shape : ((f64, f64, f64)) -> f64\nshape((a, b, c)) = if a > 0 then b else c\n";
    let end = shape(short).ending.unwrap();
    assert_eq!((end.point.as_str(), end.solid, end.brackets), ("(a, b, c)", None, true));
}

/// Models that use every function of `solid`, one at a time.
const SOLIDS: &[&str] = &[
    "solid.sphere(p, 9)",
    "solid.box(p, (12, 8, 5))",
    "solid.rounded_box(p, (12, 8, 5), 2)",
    "solid.cylinder(p, 6, 9)",
    "solid.cone(p, 8, 3, 10)",
    "solid.cone(p, 0, 7, 6)",
    "solid.capsule(p, 3, 14)",
    "solid.hexagon(p, 10, 6)",
    "solid.torus(p, 8, 2)",
    "solid.box(solid.turn_x(p, 30), (12, 8, 5))",
    "solid.box(solid.turn_y(p, 30), (12, 8, 5))",
    "solid.box(solid.turn_z(p, 30), (12, 8, 5))",
    "solid.cylinder(solid.along_x(p), 3, 12)",
    "solid.cylinder(solid.along_y(p), 3, 12)",
    "solid.sphere(solid.move(solid.around(p, 5), (8, 0, 0)), 3)",
    "solid.sphere(solid.row_x(p, 3, 7), 3)",
    "solid.sphere(solid.row_y(p, 2, 7), 3)",
    "solid.sphere(solid.move(solid.mirror_x(solid.mirror_y(solid.mirror_z(p))), (5, 5, 5)), 3)",
    "solid.join(solid.sphere(p, 4), solid.overlap(solid.sphere(p, 9), solid.box(p, (30, 3, 3))))",
    "solid.blend(solid.sphere(p, 5), solid.box(p, (18, 4, 4)), 3)",
    "solid.blend_cut(solid.sphere(p, 9), solid.cylinder(p, 3, 30), 2)",
    "solid.grow(solid.hollow(solid.box(p, (12, 12, 12)), 1), 0.5)",
];

fn solid(body: &str) -> Shape {
    shape(&format!("import solid from \"solid.wasm\"\nexport shape : ((f64, f64, f64)) -> f64\nshape(p) = {body}\n"))
}

/// The same scattered points every time, up to 12 from the middle.
fn scattered(n: usize) -> Vec<[f64; 3]> {
    let mut seed = 7u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 40) as f64 / (1u64 << 24) as f64 * 24.0 - 12.0
    };
    (0..n).map(|_| [next(), next(), next()]).collect()
}

#[test]
fn solids_are_never_further_than_they_say() {
    for body in SOLIDS {
        let s = solid(body);
        let k = values(&s);
        let points = scattered(400);
        let d: Vec<f64> = points.iter().map(|p| s.distance(*p, &k, &Nothing)).collect();
        assert!(d.iter().any(|d| *d < 0.0) && d.iter().any(|d| *d > 0.0), "{body}");
        for (p, a) in points.iter().zip(&d) {
            for (q, b) in points.iter().zip(&d) {
                let apart = (0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f64>().sqrt();
                // A smooth join bends space a little.
                assert!((a - b).abs() <= apart * 1.001 + 1e-9, "{body} at {p:?} and {q:?}");
            }
        }
    }
}

#[test]
fn distances_of_simple_solids_are_right() {
    let at = |body: &str, p: [f64; 3]| {
        let s = solid(body);
        s.distance(p, &values(&s), &Nothing)
    };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a}, not {b}");
    near(at("solid.cone(p, 8, 3, 10)", [0.0, 0.0, 7.0]), 2.0);
    near(at("solid.cone(p, 8, 3, 10)", [10.0, 0.0, -5.0]), 2.0);
    near(at("solid.cone(p, 8, 3, 10)", [0.0, 0.0, -4.0]), -1.0);
    near(at("solid.capsule(p, 3, 14)", [0.0, 0.0, 9.0]), 2.0);
    near(at("solid.hexagon(p, 10, 6)", [7.0, 0.0, 0.0]), 2.0);
    near(at("solid.hexagon(p, 10, 6)", [0.0, 0.0, 2.0]), -1.0);
    // Turning is anticlockwise, seen from the end of the axis.
    near(at("solid.sphere(solid.move(solid.turn_z(p, 90), (5, 0, 0)), 1)", [0.0, 5.0, 0.0]), -1.0);
    near(at("solid.sphere(solid.move(solid.turn_x(p, 90), (0, 5, 0)), 1)", [0.0, 0.0, 5.0]), -1.0);
    near(at("solid.sphere(solid.move(solid.turn_y(p, 90), (0, 0, 5)), 1)", [5.0, 0.0, 0.0]), -1.0);
}

#[test]
fn many_points_at_once_give_the_same_distances() {
    for body in SOLIDS {
        let s = solid(body);
        let k = values(&s);
        let points = scattered(LANES);
        let all = s.tape.distances(&points, &k, &Nothing, &mut Scratch::default());
        for (p, d) in points.iter().zip(all) {
            assert_eq!(d, s.distance(*p, &k, &Nothing), "{body}");
        }
    }
}

#[test]
fn a_region_covers_its_points() {
    let (mut shorter, mut all) = (0, 0);
    for body in SOLIDS.iter().copied().chain(["solid.sphere(p, 5 + math.sin(1))"]) {
        let s = if body.contains("math") {
            shape(&format!(
                "import math from \"math.wasm\"\nimport solid from \"solid.wasm\"\n\
                 export shape : ((f64, f64, f64)) -> f64\nshape(p) = {body}\n"
            ))
        } else {
            solid(body)
        };
        let k = values(&s);
        for (i, middle) in scattered(60).into_iter().enumerate() {
            let half = [0.1, 1.0, 5.0][i % 3];
            let inputs = middle.iter().map(|m| Range::new(m - half, m + half));
            let inputs: Vec<Range> = inputs.chain(k.iter().map(|k| Range::new(*k, *k))).collect();
            let (range, tape) = s.tape.region(&inputs, &Nothing);
            shorter += (tape.len() < s.tape.len()) as usize;
            all += 1;
            for q in scattered(40) {
                let p: [f64; 3] = std::array::from_fn(|i| middle[i] + q[i] / 12.0 * half);
                let d = s.distance(p, &k, &Nothing);
                assert!(range.low - 1e-9 <= d && d <= range.high + 1e-9, "{body} at {p:?}: {d} in {range:?}");
                let inputs: Vec<f64> = p.iter().chain(&k).copied().collect();
                assert_eq!(tape.value(&inputs, &Nothing), d, "{body} at {p:?}");
            }
        }
    }
    assert!(shorter * 3 > all, "{shorter} of {all} regions need less work");
}

/// Two balls that aren't written in Murulang.
struct Balls;

impl Outside for Balls {
    fn distance(&self, index: usize, p: [f64; 3]) -> (f64, [f64; 3]) {
        let length = p.iter().map(|x| x * x).sum::<f64>().sqrt();
        (length - [2.0, 5.0][index], p.map(|x| x / length))
    }
}

#[test]
fn a_model_can_use_distances_from_outside() {
    // One is used directly, and the other in a part that this model imports.
    let part = "import ball from \"ball.stl\"\nexport moved : ((f64, f64, f64), f64) -> f64\n\
                moved((x, y, z), up) = ball.shape((x, y, z - up))\n";
    let ball = outside_module(1);
    let wasm = murulang::compile(part, &|_| Some(ball.clone())).unwrap().wasm;
    let source = "import small from \"small.stl\"\nimport part from \"part.wasm\"\n\
                  export shape : ((f64, f64, f64)) -> f64\nshape(p) = min(small.shape(p), part.moved(p, 20))\n";
    let files = Given(vec![("small.stl", outside_module(0)), ("part.wasm", wasm)], vec![]);
    let s = shape::compile(source, &files).unwrap();
    assert_eq!(s.tape.outsides(), [0, 1]);
    assert_eq!(s.distance([3.0, 0.0, 0.0], &[20.0], &Balls), 1.0);
    let (d, slopes) = s.slopes([0.0, 0.0, 14.0], &[20.0], &Balls);
    assert_eq!((d, slopes[2], slopes[3]), (1.0, -1.0, 1.0));
    assert!(s.tape.glsl().unwrap().contains("outside(1, "));
}
