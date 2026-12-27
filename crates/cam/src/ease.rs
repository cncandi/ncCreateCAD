//! Slower in inside corners, where the tool bites all round its side.

use crate::path::{For, How, Move, Step};
use glam::{DVec2, DVec3};

/// The way at the beginning and the end of a move, seen from above.
fn ends(from: DVec3, m: &Move) -> (DVec2, DVec2) {
    let (a, b) = (from.truncate(), m.to.truncate());
    match m.how {
        How::Arc { center, cw } => {
            let s = if cw { -1.0 } else { 1.0 };
            ((a - center).perp().normalize_or_zero() * s, (b - center).perp().normalize_or_zero() * s)
        }
        _ => { let u = (b - a).normalize_or_zero(); (u, u) }
    }
}

/// `part`: of the feed, in the sharpest corners. `left`: on which side the
/// free side is (None: either).
pub fn corners(steps: &mut Vec<Step>, r: f64, part: f64, left: Option<bool>) {
    let part = part.clamp(0.05, 1.0);
    let mut at: Option<DVec3> = None;
    let from: Vec<Option<DVec3>> = steps.iter().map(|s| { let was = at; match s { Step::Go(m) => at = Some(m.to), Step::Hole(_) => at = None, _ => {} } was }).collect();
    let cut = |i: usize| match (steps.get(i), from.get(i).copied().flatten()) {
        (Some(Step::Go(m)), Some(f)) if m.why == For::Cut && !matches!(m.how, How::Thread(_)) => Some((f, *m)),
        _ => None,
    };
    // How long before the end of each, and after its beginning.
    let mut slow = vec![[0f64; 2]; steps.len()];
    for i in 1..steps.len() {
        let (Some(a), Some(b)) = (cut(i - 1), cut(i)) else { continue };
        let (u, v) = (ends(a.0, &a.1).1, ends(b.0, &b.1).0);
        if u == DVec2::ZERO || v == DVec2::ZERO {
            continue;
        }
        let turn = u.perp_dot(v).atan2(u.dot(v));
        if turn.abs() > 0.35 && left.is_none_or(|l| l == (turn > 0.0)) {
            let d = r * (turn.abs() / 2.0).tan().clamp(0.3, 1.0);
            slow[i - 1][1] = d;
            slow[i][0] = d;
        }
    }
    let mut out = Vec::with_capacity(steps.len());
    for (i, s) in steps.iter().enumerate() {
        let Some((f, m)) = cut(i) else { out.push(*s); continue };
        if let How::Arc { center, cw } = m.how {
            // Its rim runs faster along the wall than its middle.
            let rho = f.truncate().distance(center);
            let inside = left.is_none_or(|l| l != cw);
            let k = if inside && left.is_some() { (rho / (rho + r)).max(part) } else { 1.0 };
            let swept = f.truncate().distance(m.to.truncate());
            let k = if slow[i] != [0.0; 2] && swept < 2.0 * r { k.min(part) } else { k };
            out.push(Step::Go(Move { feed: m.feed * k, ..m }));
            continue;
        }
        let all = f.distance(m.to);
        let [a, b] = slow[i];
        if a + b == 0.0 || all < 1e-9 {
            out.push(*s);
            continue;
        }
        let low = Move { feed: m.feed * part, ..m };
        if a + b >= all {
            out.push(Step::Go(low));
            continue;
        }
        if a > 0.0 {
            out.push(Step::Go(Move { to: f.lerp(m.to, a / all), ..low }));
        }
        if b > 0.0 {
            out.push(Step::Go(Move { to: f.lerp(m.to, 1.0 - b / all), ..m }));
            out.push(Step::Go(low));
        } else {
            out.push(*s);
        }
    }
    *steps = out;
}
