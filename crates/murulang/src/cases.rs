//! Finds values that a list of patterns misses.

use crate::ast::Number;
use crate::check::TPat;
use crate::types::{Data, Ty};

/// An example of values that match `wanted` but none of `rows`, or None if there are none.
pub fn missing(rows: &[Vec<TPat>], wanted: &[TPat], tys: &[Ty], datas: &[Data]) -> Option<Vec<String>> {
    let Some((ty, rest_tys)) = tys.split_first() else {
        return rows.is_empty().then(Vec::new);
    };
    if rows.iter().any(|r| r.iter().all(wild)) {
        return None;
    }
    if rows.is_empty() && wanted.iter().all(|p| matches!(p, TPat::Any | TPat::Bind(_))) {
        return Some(tys.iter().map(|t| any_value(t, &[])).collect());
    }
    let (first, rest) = wanted.split_first().unwrap();
    if let TPat::Or(options) = first {
        return options.iter().find_map(|o| {
            let mut w = vec![o.clone()];
            w.extend_from_slice(rest);
            missing(rows, &w, tys, datas)
        });
    }
    let rows: Vec<Vec<TPat>> = rows.iter().flat_map(|r| expand(r)).collect();
    // The rows that still apply once the first value is known to match `head`, without their first column.
    let keep = |head: &dyn Fn(&TPat) -> bool| -> Vec<Vec<TPat>> {
        rows.iter().filter(|r| wild(&r[0]) || head(&r[0])).map(|r| r[1..].to_vec()).collect()
    };
    let with = |example: String, rows: Vec<Vec<TPat>>| {
        missing(&rows, rest, rest_tys, datas).map(|mut v| {
            v.insert(0, example);
            v
        })
    };
    // No pattern looks at this value. Going into it might never end, if its type holds itself.
    if wild(first) && rows.iter().all(|r| wild(&r[0])) {
        return with(any_value(ty, &[]), rows.iter().map(|r| r[1..].to_vec()).collect());
    }
    match ty {
        Ty::Bool => [true, false].into_iter().find_map(|b| {
            let wanted_here = wild(first) || matches!(first, TPat::Bool(x) if *x == b);
            if !wanted_here {
                return None;
            }
            with(b.to_string(), keep(&|p| matches!(p, TPat::Bool(x) if *x == b)))
        }),
        Ty::Tuple(parts) => {
            let open = |p: &TPat| match p {
                TPat::Tuple(ps) => Some(ps.clone()),
                p => wild(p).then(|| vec![TPat::Any; parts.len()]),
            };
            let (inside, tail) = nested(&rows, wanted, &parts.iter().collect::<Vec<_>>(), rest_tys, datas, &open)?;
            Some(join(format!("({})", inside.join(", ")), tail))
        }
        Ty::Data(id, _, args) => {
            let data = &datas[*id];
            data.cases.iter().enumerate().find_map(|(n, (name, fields))| {
                let fields: Vec<Ty> = fields.iter().map(|f| f.with(&data.params, args)).collect();
                let open = |p: &TPat| match p {
                    TPat::Case(m, ps) => (*m == n).then(|| ps.clone()),
                    _ => Some(vec![TPat::Any; fields.len()]),
                };
                let (inside, tail) = nested(&rows, wanted, &fields.iter().collect::<Vec<_>>(), rest_tys, datas, &open)?;
                let show = if inside.is_empty() { name.clone() } else { format!("{name}({})", inside.join(", ")) };
                Some(join(show, tail))
            })
        }
        Ty::Bytes | Ty::List(_) => {
            let item = if let Ty::List(t) = ty { (**t).clone() } else { Ty::I32 };
            let starts: Vec<Option<(Vec<TPat>, bool)>> = rows.iter().map(|r| start(&r[0])).collect();
            // Beyond the longest pattern, all lengths are alike.
            let longest = starts.iter().chain([&start(first)]).flatten().map(|s| s.0.len()).max().unwrap_or(0) + 1;
            (0..=longest).find_map(|n| {
                let open = |p: &TPat| match start(p) {
                    None => Some(vec![TPat::Any; n]),
                    Some((mut items, more)) => {
                        let fits = items.len() == n || more && items.len() < n;
                        items.resize(n, TPat::Any);
                        fits.then_some(items)
                    }
                };
                let (mut inside, tail) = nested(&rows, wanted, &vec![&item; n], rest_tys, datas, &open)?;
                if n == longest {
                    inside.push("..".into());
                }
                Some(join(format!("[{}]", inside.join(", ")), tail))
            })
        }
        _ => {
            let seen: Vec<Number> = rows.iter().filter_map(|r| number(&r[0])).collect();
            if let Some(n) = number(first) {
                return with(show(n), keep(&|p| number(p).is_some_and(|m| same(m, n, ty))));
            }
            // First a number no pattern names, then each one that is named.
            with(any_value(ty, &seen), keep(&|_| false)).or_else(|| {
                seen.iter().find_map(|&n| with(show(n), keep(&|p| number(p).is_some_and(|m| same(m, n, ty)))))
            })
        }
    }
}

/// Goes on with the first value's parts in its place. `open` gives a pattern's parts, or None if it can't match.
fn nested(
    rows: &[Vec<TPat>],
    wanted: &[TPat],
    parts: &[&Ty],
    rest: &[Ty],
    datas: &[Data],
    open: &dyn Fn(&TPat) -> Option<Vec<TPat>>,
) -> Option<(Vec<String>, Vec<String>)> {
    let open_row = |row: &[TPat]| {
        let mut out = open(&row[0])?;
        out.extend_from_slice(&row[1..]);
        Some(out)
    };
    let rows: Vec<Vec<TPat>> = rows.iter().filter_map(|r| open_row(r)).collect();
    let tys: Vec<Ty> = parts.iter().copied().chain(rest).cloned().collect();
    let mut v = missing(&rows, &open_row(wanted)?, &tys, datas)?;
    let tail = v.split_off(parts.len());
    Some((v, tail))
}

fn join(first: String, mut rest: Vec<String>) -> Vec<String> {
    rest.insert(0, first);
    rest
}

/// The items a pattern for a list or bytes names, and whether more may follow.
fn start(p: &TPat) -> Option<(Vec<TPat>, bool)> {
    match p {
        TPat::List(items, rest) => Some((items.clone(), rest.is_some())),
        TPat::Text(text, rest) => {
            let number = |b: &u8| TPat::Number(Number::Int { value: *b as i128, bits: false }, Ty::I32);
            Some((text.iter().map(number).collect(), rest.is_some()))
        }
        _ => None,
    }
}

fn wild(p: &TPat) -> bool {
    matches!(p, TPat::Any | TPat::Bind(_))
}

fn number(p: &TPat) -> Option<Number> {
    match p {
        TPat::Number(n, _) => Some(*n),
        _ => None,
    }
}

fn same(a: Number, b: Number, ty: &Ty) -> bool {
    match (a, b) {
        (Number::Int { value: x, .. }, Number::Int { value: y, .. }) => match ty {
            Ty::I32 => x as i32 == y as i32,
            Ty::I64 => x as i64 == y as i64,
            _ => x == y,
        },
        _ => as_float(a) == as_float(b),
    }
}

fn as_float(n: Number) -> f64 {
    match n {
        Number::Int { value, .. } => value as f64,
        Number::Float(v) => v,
    }
}

fn show(n: Number) -> String {
    match n {
        Number::Int { value, .. } => value.to_string(),
        Number::Float(v) => v.to_string(),
    }
}

/// Splits `a | b` in the first column into separate rows.
fn expand(row: &[TPat]) -> Vec<Vec<TPat>> {
    match &row[0] {
        TPat::Or(options) => options
            .iter()
            .flat_map(|o| {
                let mut r = vec![o.clone()];
                r.extend_from_slice(&row[1..]);
                expand(&r)
            })
            .collect(),
        _ => vec![row.to_vec()],
    }
}

/// Some value of the type, other than the numbers in `avoid`.
fn any_value(ty: &Ty, avoid: &[Number]) -> String {
    match ty {
        Ty::Bool => "true".into(),
        Ty::Tuple(parts) => format!("({})", parts.iter().map(|p| any_value(p, &[])).collect::<Vec<_>>().join(", ")),
        Ty::Bytes => "\"...\"".into(),
        Ty::List(_) | Ty::Data(..) | Ty::Param(_) => "_".into(),
        _ => (0..).find(|&v| avoid.iter().all(|a| as_float(*a) != v as f64)).unwrap().to_string(),
    }
}
