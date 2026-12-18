//! Finds values that a list of patterns misses.

use crate::ast::Number;
use crate::check::TPat;
use crate::types::Ty;

/// An example of values that match `wanted` but none of `rows`, or None if there are none.
pub fn missing(rows: &[Vec<TPat>], wanted: &[TPat], tys: &[Ty]) -> Option<Vec<String>> {
    let Some((ty, rest_tys)) = tys.split_first() else {
        return rows.is_empty().then(Vec::new);
    };
    if rows.is_empty() && wanted.iter().all(|p| matches!(p, TPat::Any | TPat::Bind(_))) {
        return Some(tys.iter().map(|t| any_value(t, &[])).collect());
    }
    let (first, rest) = wanted.split_first().unwrap();
    if let TPat::Or(options) = first {
        return options.iter().find_map(|o| {
            let mut w = vec![o.clone()];
            w.extend_from_slice(rest);
            missing(rows, &w, tys)
        });
    }
    let rows: Vec<Vec<TPat>> = rows.iter().flat_map(|r| expand(r)).collect();
    // The rows that still apply once the first value is known to match `head`, without their first column.
    let keep = |head: &dyn Fn(&TPat) -> bool| -> Vec<Vec<TPat>> {
        rows.iter().filter(|r| wild(&r[0]) || head(&r[0])).map(|r| r[1..].to_vec()).collect()
    };
    let with = |example: String, rows: Vec<Vec<TPat>>| {
        missing(&rows, rest, rest_tys).map(|mut v| {
            v.insert(0, example);
            v
        })
    };
    match ty {
        Ty::Bool => [true, false].into_iter().find_map(|b| {
            let wanted_here = wild(first) || matches!(first, TPat::Bool(x) if *x == b);
            if !wanted_here {
                return None;
            }
            with(b.to_string(), keep(&|p| matches!(p, TPat::Bool(x) if *x == b)))
        }),
        Ty::Tuple(parts) => {
            let open = |row: &[TPat]| {
                let mut out = match &row[0] {
                    TPat::Tuple(ps) => ps.clone(),
                    _ => vec![TPat::Any; parts.len()],
                };
                out.extend_from_slice(&row[1..]);
                out
            };
            let rows: Vec<Vec<TPat>> = rows.iter().map(|r| open(r)).collect();
            let tys: Vec<Ty> = parts.iter().chain(rest_tys).cloned().collect();
            let mut v = missing(&rows, &open(wanted), &tys)?;
            let tail = v.split_off(parts.len());
            let mut out = vec![format!("({})", v.join(", "))];
            out.extend(tail);
            Some(out)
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
        _ => (0..).find(|&v| avoid.iter().all(|a| as_float(*a) != v as f64)).unwrap().to_string(),
    }
}
