use murulang::shape::{self, Shape};
use murulang::tape::{LANES, Nothing, Outside, Range, Scratch, outside_module};

/// Finds the solids, and the files given.
fn compile(source: &str, files: &[(&str, &[u8])]) -> Result<Shape, Vec<murulang::diag::Diag>> {
    shape::compile(source, &|f| {
        let solid = ("solid.muru", include_bytes!("solid.muru").as_slice());
        files.iter().chain([&solid]).find(|g| g.0 == f).map(|g| g.1.to_vec())
    })
}

const PLATE: &str = r#"import "solid.muru"
import std/math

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
    compile(source, &[]).unwrap_or_else(|e| panic!("{e:?}"))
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
    let post = r#"import "solid.muru"
export post : ((f64, f64, f64), f64) -> f64
post(p, height) = solid.cut(solid.cylinder(p, 5, height), solid.cylinder(p, 2, height + 2))
"#;
    let source = r#"import "post.muru"
export shape : (f64, f64, f64) -> f64
shape(x, y, z) = min(post.post((x - 10, y, z), 12), post.post((x + 10, y, z), 30))
"#;
    let s = compile(source, &[("post.muru", post.as_bytes())]).unwrap();
    assert_eq!(values(&s), [10.0, 12.0, 10.0, 30.0]);
    assert_eq!(s.distance([10.0, 3.5, 0.0], &values(&s), &Nothing), -1.5);
    assert_eq!(s.distance([10.0, 0.0, 0.0], &values(&s), &Nothing), 2.0);
    assert_eq!(s.knobs[1].label, "height");
}

#[test]
fn says_what_a_model_cannot_do() {
    let error = |source: &str| compile(source, &[]).err().unwrap()[0].message.clone();
    assert_eq!(error("export main : i32\nmain = 1\n"), "a model needs the function `shape`");
    let recursive = "export shape : (f64, f64, f64) -> f64\nshape(x, y, z) = if x > 9 then shape(x - 9, y, z) else x\n";
    assert!(error(recursive).contains("`shape` calls itself too often"), "{}", error(recursive));
    let long =
        "import std/list\nexport shape : (f64, f64, f64) -> f64\nshape(x, _, _) = f64(len(list.range(0, i32(x))))\n";
    assert!(
        error(long).contains("length depends on the point") || error(long).contains("too often"),
        "{}",
        error(long)
    );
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
    assert_eq!((end.point.as_str(), end.brackets), ("p", false));
    let short = "export shape : ((f64, f64, f64)) -> f64\nshape((a, b, c)) = if a > 0 then b else c\n";
    let end = shape(short).ending.unwrap();
    assert_eq!((end.point.as_str(), end.brackets), ("(a, b, c)", true));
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
    shape(&format!("import \"solid.muru\"\nexport shape : ((f64, f64, f64)) -> f64\nshape(p) = {body}\n"))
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
                "import std/math\nimport \"solid.muru\"\n\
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
    let part = "import \"ball.stl\"\nexport moved : ((f64, f64, f64), f64) -> f64\n\
                moved((x, y, z), up) = ball.shape((x, y, z - up))\n";
    let source = "import \"small.stl\"\nimport \"part.muru\"\n\
                  export shape : ((f64, f64, f64)) -> f64\nshape(p) = min(small.shape(p), part.moved(p, 20))\n";
    let (small, ball) = (outside_module(0), outside_module(1));
    let s = compile(source, &[("small.stl", &small), ("ball.stl", &ball), ("part.muru", part.as_bytes())]).unwrap();
    assert_eq!(s.tape.outsides(), [0, 1]);
    assert_eq!(s.distance([3.0, 0.0, 0.0], &[20.0], &Balls), 1.0);
    let (d, slopes) = s.slopes([0.0, 0.0, 14.0], &[20.0], &Balls);
    assert_eq!((d, slopes[2], slopes[3]), (1.0, -1.0, 1.0));
    assert!(s.tape.glsl().unwrap().contains("outside(1, "));
}

/// A model whose body can use `p`, `x`, `y` and `z`, after some other functions.
fn model(body: &str, more: &str) -> Shape {
    shape(&format!(
        "import \"solid.muru\"\nimport std/list\nimport std/math\nexport shape : (f64, f64, f64) -> f64\n\
         shape(x, y, z) =\n  p = (x, y, z)\n  {body}\n\n{more}"
    ))
}

#[test]
fn recursion_with_a_count_is_unrolled() {
    // Eight balls on a circle, each turned a bit further
    let s = model(
        "balls(p, 8)",
        "balls : ((f64, f64, f64), i32) -> f64\nballs(_, 0) = 1e9\n\
         balls(p, n) = min(solid.sphere(solid.move(solid.turn_z(p, 45 * f64(n)), (20, 0, 0)), 3), balls(p, n - 1))\n",
    );
    let k = values(&s);
    for n in 0..8 {
        let a = (n as f64 * 45.0).to_radians();
        let d = s.distance([20.0 * a.cos(), 20.0 * a.sin(), 0.0], &k, &Nothing);
        assert!((d + 3.0).abs() < 1e-9, "{n}: {d}");
    }
    // One number, used by all of them
    assert_eq!(k.iter().filter(|k| **k == 20.0).count(), 1);
    let radius = k.iter().position(|k| *k == 20.0).unwrap();
    assert!((s.slopes([24.0, 0.0, 0.0], &k, &Nothing).1[3 + radius] + 1.0).abs() < 1e-9);
}

#[test]
fn lists_and_functions_as_arguments_are_unrolled() {
    let s = model(
        "holes = [(10, 5), (-10, 5), (0, -8)]\n  \
         list.fold(holes, solid.box(p, (40, 30, 5)), (d, (a, b)) => solid.cut(d, solid.cylinder(solid.move(p, (a, b, 0)), 2, 20)))",
        "",
    );
    let k = values(&s);
    assert_eq!(s.distance([10.0, 5.0, 0.0], &k, &Nothing), 2.0);
    assert_eq!(s.distance([0.0, -8.0, 0.0], &k, &Nothing), 2.0);
    assert_eq!(s.distance([0.0, 0.0, 0.0], &k, &Nothing), -2.5);
    // A number in the list moves its hole.
    let place = k.iter().position(|k| *k == -8.0).unwrap();
    let mut moved = k.clone();
    moved[place] = -10.0;
    assert_eq!(s.distance([0.0, -10.0, 0.0], &moved, &Nothing), 2.0);

    let s = model("list.fold(list.map(list.range(0, 5), n => abs(x - 10 * f64(n)) - 1), 1e9, (a, b) => min(a, b))", "");
    let k = values(&s);
    for n in 0..5 {
        assert_eq!(s.distance([10.0 * n as f64, 0.0, 0.0], &k, &Nothing), -1.0);
    }
    assert_eq!(s.distance([25.0, 0.0, 0.0], &k, &Nothing), 4.0);
}

#[test]
fn a_type_with_cases_can_depend_on_the_point() {
    let s = model(
        "match side(x)\n    Some(d) -> d - 2\n    None -> 7",
        "side : f64 -> Option(f64)\nside(x) = if x > 0 then Some(x) else None\n",
    );
    let k = values(&s);
    assert_eq!(s.distance([5.0, 0.0, 0.0], &k, &Nothing), 3.0);
    assert_eq!(s.distance([-5.0, 0.0, 0.0], &k, &Nothing), 7.0);
}

#[test]
fn lists_of_constants_are_unrolled() {
    for (body, want) in [
        ("list.fold([(1, 5), (2, 6), (3, 8)], 0, (d, (a, b)) => d * 100 + a * 10 + b)", 152638.0),
        ("list.fold([1, 2, 3], 0, (d, a) => d * 10 + a)", 123.0),
        ("list.fold([1, 2, 3], x, (d, a) => min(d, a))", 1.0),
        ("list.fold([(3, 5), (2, 6), (1, 8)], 20, (d, (a, b)) => max(-(abs(x - a)), min(d, b)))", 5.0),
    ] {
        let s = model(body, "");
        assert_eq!(s.distance([100.0, 0.0, 0.0], &values(&s), &Nothing), want, "{body}");
    }
}

#[test]
fn functions_of_math_are_one_step() {
    // In a file that is imported too, and beside a function with the same name.
    let body = "mine = sin(x)\n  ring = solid.sphere(solid.around(p, 5), math.exp(z / 9))\n  \
                min(ring, math.sin(x) + math.cos(y / 2) + math.log(x * x + 1) + math.atan2(y, z) + math.atan(z) + mine)";
    let s = model(body, "sin(a) = a * 100\n");
    assert!(s.tape.len() < 80, "{}", s.tape.len());
    let glsl = s.tape.glsl().unwrap();
    for name in ["sin(", "cos(", "log(", "atan(", "exp("] {
        assert!(glsl.contains(name), "{name} in {glsl}");
    }
    let k = values(&s);
    for [x, y, z] in scattered(200) {
        let (d, slopes) = s.slopes([x, y, z], &k, &Nothing);
        let sum = x.sin() + (y / 2.0).cos() + (x * x + 1.0).ln() + y.atan2(z) + z.atan() + 100.0 * x;
        let step = std::f64::consts::TAU / 5.0;
        let angle = y.atan2(x);
        let (part, out) = (angle - (angle / step).round_ties_even() * step, x.hypot(y));
        let q = [out * part.cos(), out * part.sin(), z];
        let ball = q.iter().map(|c| c * c).sum::<f64>().sqrt() - (z / 9.0).exp();
        assert!((d - ball.min(sum)).abs() < 1e-9, "{d}, not {}", ball.min(sum));
        for i in 0..3 {
            let mut p = [x, y, z];
            p[i] += 1e-6;
            let rate = (s.distance(p, &k, &Nothing) - d) / 1e-6;
            assert!((rate - slopes[i]).abs() < 1e-3 * (1.0 + rate.abs()), "{rate}, not {}", slopes[i]);
        }
    }
}

#[test]
fn ranges_of_curves_hold() {
    for body in
        ["math.sin(x)", "math.cos(x * 3)", "math.atan2(x, y)", "math.atan(x / y)", "math.exp(x)", "math.log(x + 9)"]
    {
        let s = model(body, "");
        let k = values(&s);
        for (i, middle) in scattered(300).into_iter().enumerate() {
            let half = [0.01, 0.3, 2.0, 6.0][i % 4];
            let inputs = middle.iter().map(|m| Range::new(m - half, m + half));
            let inputs: Vec<Range> = inputs.chain(k.iter().map(|k| Range::new(*k, *k))).collect();
            let (range, _) = s.tape.region(&inputs, &Nothing);
            for q in scattered(50) {
                let p: [f64; 3] = std::array::from_fn(|i| middle[i] + q[i] / 12.0 * half);
                let d = s.distance(p, &k, &Nothing);
                assert!(
                    d.is_nan() || (range.low - 1e-12 <= d && d <= range.high + 1e-12),
                    "{body} at {p:?}: {d} in {range:?}"
                );
            }
        }
    }
}
