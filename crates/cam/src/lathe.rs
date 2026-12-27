//! Turning. X is the distance from the axis, Z goes away from the chuck; Y
//! is always 0. A place is that of the tool's corner as it is set on the
//! machine: where its nose touches along X and along Z.

use crate::area::{Area, thin};
use crate::flat::steps;
use crate::path::{For, Hole, How, Move};
use crate::shape::Shape;
use crate::{Work, n};
use glam::{DVec2, DVec3};
use mendy_document::cam::{OpKind, ToolKind, coarse};

/// The radius of a turned part along its axis, from its free end to the
/// chuck: (z, outside, inside; 0 where it is full).
pub fn profile(part: &Shape) -> Vec<(f64, f64, f64)> {
    let rho = |p: DVec3| p.truncate().length();
    let mut z: Vec<f64> = part.tris.iter().flatten().map(|p| p.z).collect();
    z.sort_by(|a, b| b.total_cmp(a));
    z.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    // Edges that go along it, and whether they lie on the surface all the way.
    let mut edges: Vec<(DVec3, DVec3, bool)> = vec![];
    for t in &part.tris {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            if a.z < b.z - 1e-6 {
                let m = (a + b) / 2.0;
                edges.push((a, b, (rho(m) - (rho(a) + rho(b)) / 2.0).abs() < 1e-4 + 1e-5 * rho(m)));
            }
        }
    }
    let ray = DVec2::from_angle(0.0123);
    let full = |z: f64| {
        // Out from the axis: in it, if it comes out more often than in.
        let k = part.tris.iter().filter(|t| {
            let (lo, hi) = (t[0].z.min(t[1].z).min(t[2].z), t[0].z.max(t[1].z).max(t[2].z));
            if lo > z || hi < z {
                return false;
            }
            let p: Vec<DVec2> = t.iter().map(|p| DVec2::new(ray.perp_dot(p.truncate()), p.z - z)).collect();
            let q: Vec<f64> = t.iter().map(|p| ray.dot(p.truncate())).collect();
            let s = [p[0].perp_dot(p[1]), p[1].perp_dot(p[2]), p[2].perp_dot(p[0])];
            let all = s[0] + s[1] + s[2];
            (s.iter().all(|x| *x > 0.0) || s.iter().all(|x| *x < 0.0)) && (s[1] * q[0] + s[2] * q[1] + s[0] * q[2]) / all > 0.0
        }).count();
        k % 2 == 1
    };
    let mut out = vec![];
    for w in z.windows(2) {
        let (hi, lo) = (w[0], w[1]);
        let mid = (hi + lo) / 2.0;
        let at = |e: &(DVec3, DVec3, bool), z: f64| rho(e.0.lerp(e.1, ((z - e.0.z) / (e.1.z - e.0.z)).clamp(0.0, 1.0)));
        let on = || edges.iter().filter(|e| e.0.z <= lo + 1e-6 && e.1.z >= hi - 1e-6);
        let most = |z: f64| on().map(|e| at(e, z)).fold(0.0, f64::max);
        let hollow = !full(mid);
        let least = |z: f64| if hollow { on().filter(|e| e.2).map(|e| at(e, z)).fold(f64::MAX, f64::min) } else { 0.0 };
        out.push((hi, most(hi), least(hi)));
        out.push((lo, most(lo), least(lo)));
    }
    out
}

/// Where the middle of a nose of radius `r` goes along a line (z, x), given
/// from the free end on, with the part below it; or above it, for a bore.
fn offset(line: &[DVec2], r: f64, inside: bool) -> Vec<DVec2> {
    let (f, l) = (line[0], line[line.len() - 1]);
    let far = if inside { 1e4 } else { -1e4 };
    let mut poly = line.to_vec();
    poly.extend([DVec2::new(l.x, far), DVec2::new(f.x, far)]);
    let g = Area::joined(&[poly.clone()]);
    let g = if g.empty() { Area::joined(&[poly.into_iter().rev().collect()]) } else { g };
    let Some(ring) = g.grow(r.max(1e-6)).loops().max_by_key(|l| l.len()) else { return vec![] };
    // The run of points between its two far ends.
    let good = |p: DVec2| p.y.abs() < 5e3;
    let k = ring.len();
    let Some(from) = (0..k).find(|i| !good(ring[*i]) && good(ring[(i + 1) % k])) else { return vec![] };
    let mut v: Vec<DVec2> = (1..k).map(|i| ring[(from + i) % k]).take_while(|p| good(*p)).collect();
    // (From the far end, straight along its side.)
    let near = |v: &[DVec2]| v.first().map(|p| DVec2::new(p.x, if inside { line[0].y.max(p.y) } else { 0.0 }));
    if v.first().map(|p| p.x) < v.last().map(|p| p.x) {
        v.reverse();
    }
    if let Some(p) = near(&v).filter(|_| !inside) {
        v.insert(0, p);
    }
    v.retain(|p| p.x >= l.x - 1e-9);
    if let Some(p) = v.last().copied() {
        v.push(DVec2::new(l.x, p.y));
    }
    thin(&v, 2e-3)
}

/// How far it can go toward the chuck at a distance from the axis.
fn until(way: &[DVec2], x: f64, inside: bool) -> f64 {
    let over = |y: f64| if inside { y < x } else { y > x };
    for w in way.windows(2) {
        if over(w[1].y) {
            let t = (x - w[0].y) / (w[1].y - w[0].y);
            return if (0.0..=1.0).contains(&t) { w[0].x + (w[1].x - w[0].x) * t } else { w[0].x };
        }
    }
    way.last().map_or(0.0, |p| p.x)
}

pub fn cut(w: &mut Work) -> Result<(), String> {
    let line = profile(w.part);
    if line.is_empty() {
        return Err("There is no part.".into());
    }
    let r = w.block.bar.map_or(w.block.hi.x, |b| b.1);
    if line.iter().any(|p| p.1 > r + 1e-6) {
        return Err("The bar is thinner than the part.".into());
    }
    let nose = w.tool.corner.max(0.0);
    let front = w.block.hi.z + w.retract;
    let out = r + w.retract;
    // Not into the jaws.
    let chuck = w.holds.iter().filter(|h| h.lo < w.block.hi.z - 1e-6).map(|h| h.hi + w.apart).fold(f64::MIN, f64::max);
    let back = (w.part.lo.z - w.op.through.max(0.0)).max(w.block.lo.z).max(chuck);
    if back >= w.part.hi.z {
        return Err("The chuck holds all of the part: nothing of it is left to be turned.".into());
    }
    if chuck > w.part.lo.z + 1e-6 && matches!(w.op.kind, OpKind::TurnRough | OpKind::TurnFinish) {
        w.note(format!("{} mm of the part are in the chuck, and are not turned here.", n(chuck - w.part.lo.z)));
    }
    let p = |x: f64, z: f64| DVec3::new(x, 0.0, z);
    let begin = |w: &mut Work| {
        w.pen.rapid(p(out, front));
    };
    // The outside as a tool from the free end can get to it.
    let mut most = 0f64;
    let mut outer: Vec<DVec2> = line.iter().filter(|l| l.0 >= back - 1e-9).map(|l| { most = most.max(l.1); DVec2::new(l.0, most) }).collect();
    if let Some(i) = line.windows(2).position(|l| l[0].0 > back + 1e-9 && l[1].0 < back - 1e-9) {
        // (As thick as it is where it is left off.)
        let (a, b) = (line[i], line[i + 1]);
        most = most.max(a.1 + (b.1 - a.1) * (a.0 - back) / (a.0 - b.0));
    }
    outer.push(DVec2::new(back, most));
    match w.op.kind {
        OpKind::TurnFace => {
            let z = w.part.hi.z + w.op.leave_floor;
            // (The stock is only known to its cells there.)
            if w.begun.is_some_and(|l| w.top - z < l.cell() * 1.5) {
                return Err(crate::GONE.into());
            }
            if w.top - z < 1e-4 {
                return Err("The bar is no longer than the part there: give the stock more in front.".into());
            }
            begin(w);
            for (_, z) in steps(w.top, z, w.op.step_down) {
                w.pen.rapid(p(out, z));
                w.pen.line(p(-nose, z), For::Cut);
                w.pen.line(p(-nose, z + 0.5), For::Lead);
                w.pen.rapid(p(-nose, front));
                w.pen.rapid(p(out, front));
            }
        }
        OpKind::TurnRough | OpKind::TurnFinish => {
            let way = offset(&outer, nose + w.op.leave, false);
            if way.len() < 2 {
                return Err("The outside could not be followed.".into());
            }
            begin(w);
            if w.op.kind == OpKind::TurnRough {
                let least = way.iter().map(|q| q.y).fold(f64::MAX, f64::min).max(nose) - nose;
                let (mut passes, mut any) = (0, w.begun.is_none());
                for (_, x) in steps(r, least, w.op.step_down) {
                    let z = until(&way, x + nose, false) - nose;
                    if z > w.top - 0.05 {
                        continue;
                    }
                    // From where the bar is still thicker than that.
                    let from = match w.begun {
                        Some(l) => match l.thicker(x + 0.02, z) { Some(t) => (t + 1.0).min(front), None => continue },
                        None => front,
                    };
                    passes += 1;
                    if from < front - 0.5 {
                        w.pen.rapid(p(x + 0.5, front));
                        w.pen.rapid(p(x + 0.5, from));
                        w.pen.line(p(x, from), For::Lead);
                    } else {
                        w.pen.rapid(p(x, front));
                    }
                    w.pen.line(p(x, z), For::Cut);
                    w.pen.line(p(x + 0.3, z + 0.3), For::Lead);
                    w.pen.rapid(p(x + 0.3, front));
                }
                if let (Some(l), 0) = (w.begun, passes) {
                    // Is anything over the shape itself?
                    any = l.over_line(&outer, w.op.leave + 0.05) > 0.03;
                }
                if passes == 0 && !any {
                    return Err(crate::GONE.into());
                }
                w.note("It leaves steps on slopes: Turn Finish takes them off.");
            }
            // Along it once.
            let tip: Vec<DVec3> = way.iter().map(|q| p(q.y - nose, q.x - nose)).collect();
            w.pen.rapid(p(tip[0].x, front));
            for q in tip {
                w.pen.line(q, For::Cut);
            }
            let at = w.pen.at.unwrap();
            w.pen.line(p(out, at.z), For::Lead);
            w.pen.rapid(p(out, front));
        }
        OpKind::Drill => {
            let (d, kind) = (w.tool.diameter, w.tool.kind);
            let hole = line.first().filter(|l| l.2 > 1e-3).map(|l| l.2);
            let half = (w.tool.angle.clamp(20.0, 179.9) / 2.0).to_radians().tan();
            // As deep as it stays as wide as the drill.
            let deep = line.iter().take_while(|l| l.2 >= d / 2.0 - 0.03).last().map(|l| l.0);
            let through = line.iter().all(|l| l.2 >= d / 2.0 - 0.03);
            let tip = if kind == ToolKind::Drill { d / 2.0 / half } else { 0.0 };
            let to = match (w.op.depth, deep) {
                (Some(x), _) => w.part.hi.z - x,
                _ if kind == ToolKind::SpotDrill => w.part.hi.z - 0.45 * d.min(hole.map_or(d, |h| h * 2.0)) / half,
                (_, Some(_)) if through => w.part.lo.z - tip - w.op.through,
                (_, Some(z)) => {
                    // Its point must not go into the floor.
                    let floor = w.part.drop(DVec2::ZERO, &w.cut.thinner(d / 2.0 * 0.98));
                    floor.map_or(z, |f| f.max(z - tip))
                }
                _ => return Err(match hole { Some(h) => format!("A {} mm drill is thicker than the hole of {} mm in the middle.", n(d), n(h * 2.0)), None => "The part has no hole along its axis. Give a depth to drill one all the same.".into() }),
            };
            if hole.is_none() && kind != ToolKind::SpotDrill {
                return Err("The part has no hole along its axis: this would drill into it.".into());
            }
            if front - to > w.tool.length + w.retract {
                return Err(format!("The tool stands out {} mm, but the hole needs {} mm.", n(w.tool.length), n(w.block.hi.z - to)));
            }
            let rpm = w.op.rpm.unwrap_or(w.tool.rpm);
            let tap = (kind == ToolKind::Tap).then_some((w.tool.pitch, w.op.left_hand));
            w.pen.over = front;
            w.pen.rapid(p(0.0, front));
            w.pen.hole(Hole { at: DVec2::ZERO, from: front, to, peck: if tap.is_some() || kind == ToolKind::Reamer { 0.0 } else { w.op.peck.max(0.0) }, dwell: w.op.dwell, feed: if tap.is_some() { rpm * w.tool.pitch } else { w.pen.plunge }, tap, ream: kind == ToolKind::Reamer });
        }
        OpKind::BoreRough | OpKind::BoreFinish => {
            let start = w.sight.bores.first().map_or(0.0, |b| b.r);
            if line[0].2 <= 1e-3 {
                return Err("The part has no bore that opens at its free end.".into());
            }
            if start < 1e-3 {
                return Err("Drill a hole first, for the bar to go into.".into());
            }
            let mut least = f64::MAX;
            let mut inner: Vec<DVec2> = vec![];
            for l in &line {
                if l.2 <= 1e-3 {
                    // Its floor.
                    inner.push(DVec2::new(l.0, 0.0));
                    break;
                }
                least = least.min(l.2);
                inner.push(DVec2::new(l.0, least));
            }
            if inner.last().is_some_and(|l| l.y > 0.0) {
                inner.push(DVec2::new(back, least));
            }
            // (Mirrored: the part is on the far side.)
            let floor = inner.last().is_some_and(|l| l.y == 0.0).then(|| inner.last().unwrap().x);
            let far = inner[0].y.max(1.0) * 4.0;
            let mut turned: Vec<DVec2> = inner.iter().map(|q| DVec2::new(q.x, far - q.y)).collect();
            if floor.is_some() {
                let l = *turned.last().unwrap();
                turned.push(DVec2::new(l.x - 5.0, l.y));
            }
            let way: Vec<DVec2> = offset(&turned, nose + w.op.leave, false).into_iter().map(|q| DVec2::new(q.x, far - q.y)).collect();
            let way: Vec<DVec2> = way.into_iter().filter(|q| q.y < far * 0.999 && q.y >= start - nose - 1e-6).collect();
            if way.len() < 2 {
                return Err("The bore is no wider than the hole that is drilled: there is nothing to take off.".into());
            }
            if w.tool.diameter > start * 2.0 {
                return Err(format!("The boring bar is {} mm thick and does not go into a hole of {} mm.", n(w.tool.diameter), n(start * 2.0)));
            }
            begin(w);
            let clear = (start - nose - 0.3).max(0.0);
            w.pen.rapid(p(clear, front));
            let widest = way.iter().map(|q| q.y).fold(0.0, f64::max).min(inner[0].y - w.op.leave - nose) + nose;
            if w.op.kind == OpKind::BoreRough {
                let mut passes = 0;
                for (_, x) in steps(-start, -widest, w.op.step_down) {
                    let x = -x;
                    let z = until(&way, x - nose, true) - nose;
                    if z > w.top - 0.05 || w.begun.is_some_and(|l| !l.closer(x - 0.02, z)) {
                        continue;
                    }
                    passes += 1;
                    w.pen.rapid(p(x, front));
                    w.pen.line(p(x, z), For::Cut);
                    w.pen.line(p((x - 0.3).max(0.0), z + 0.1), For::Lead);
                    w.pen.rapid(p((x - 0.3).max(0.0), front));
                }
                if passes == 0 && w.begun.is_some() {
                    return Err(crate::GONE.into());
                }
            }
            let tip: Vec<DVec3> = way.iter().map(|q| p(q.y + nose, q.x - nose)).collect();
            w.pen.rapid(p(tip[0].x, front));
            for q in tip {
                w.pen.line(q, For::Cut);
            }
            let at = w.pen.at.unwrap();
            w.pen.line(p((at.x - 0.3).max(0.0), at.z + 0.1), For::Lead);
            w.pen.rapid(p((at.x - 0.3).max(0.0), front));
            w.pen.rapid(p(out, front));
        }
        OpKind::Groove => {
            let wide = w.tool.diameter;
            // Where the part is thinner than a turning tool leaves it.
            let mut deep: Vec<(f64, f64)> = vec![];
            for (l, o) in line.windows(2).zip(outer.windows(2)).filter(|x| x.0[1].0 >= back - 1e-9) {
                if (l[0].0 - l[1].0) > 1e-6 && (o[0].y - l[0].1 > 0.02 || o[1].y - l[1].1 > 0.02) {
                    match deep.last_mut().filter(|d| (d.1 - l[0].0).abs() < 1e-4) {
                        Some(d) => d.1 = l[1].0,
                        None => deep.push((l[0].0, l[1].0)),
                    }
                }
            }
            if !w.sight.spans.is_empty() {
                deep.retain(|d| w.sight.spans.iter().any(|s| s.1.min(d.0) - s.0.max(d.1) > 1e-3));
            }
            if deep.is_empty() {
                return Err("The outside has no groove.".into());
            }
            begin(w);
            for (hi, lo) in deep {
                if hi - lo < wide - 1e-3 {
                    return Err(format!("A groove is {} mm wide: narrower than the tool of {} mm.", n(hi - lo), n(wide)));
                }
                let bottom = |z: f64| line.windows(2).filter(|l| l[1].0 < z + wide - 1e-6 && l[0].0 > z + 1e-6).map(|l| l[0].1.max(l[1].1)).fold(0.0, f64::max) + w.op.leave;
                let k = ((hi - lo - wide) / (wide * 0.8)).ceil().max(0.0) as usize;
                for i in 0..=k {
                    let z = if k == 0 { lo } else { hi - wide + (lo - hi + wide) * i as f64 / k as f64 };
                    w.pen.rapid(p(out, z));
                    w.pen.line(p(bottom(z), z), For::Cut);
                    w.pen.line(p(out, z), For::Lead);
                }
            }
            w.pen.rapid(p(out, front));
        }
        OpKind::CutOff => {
            let wide = w.tool.diameter;
            let z = w.part.lo.z - wide;
            if z < w.block.lo.z {
                return Err(format!("The bar must stick out at least {} mm behind the part for this tool.", n(wide)));
            }
            if z < chuck {
                return Err(format!("The chuck is in the way: give the stock {} mm more at the chuck.", n(chuck - z)));
            }
            let to = line.last().map_or(0.0, |l| l.2);
            begin(w);
            w.pen.rapid(p(out, z));
            w.pen.line(p(if to > 0.0 { to - 0.3 } else { -0.2 }, z), For::Cut);
            w.pen.rapid(p(out, z));
            w.pen.rapid(p(out, front));
        }
        OpKind::TurnThread => {
            let Some((lo, hi, r)) = w.sight.spans.first().copied() else { return Err("Select the round face to thread.".into()) };
            let pitch = if w.op.pitch > 0.0 { w.op.pitch } else { coarse(r * 2.0) };
            let deep = 0.6134 * pitch;
            let rpm = w.op.rpm.unwrap_or(w.tool.rpm).min(2000.0);
            if deep >= r {
                return Err("The pitch is too large for so thin a face.".into());
            }
            let passes = w.op.passes.clamp(1, 60) + 1;
            begin(w);
            for i in 1..=passes {
                // The last goes over it once more.
                let x = r - deep * ((i as f64 / (passes - 1) as f64).min(1.0)).sqrt();
                w.pen.rapid(p(out, hi + 2.0 * pitch));
                w.pen.rapid(p(x, hi + 2.0 * pitch));
                if w.op.left_hand {
                    return Err("Left-hand threads are not made on a lathe yet.".into());
                }
                w.pen.thread(p(x, lo + 0.25 * pitch), pitch, rpm * pitch);
                w.pen.rapid(p(out, lo + 0.25 * pitch));
            }
            w.pen.rapid(p(out, front));
            w.note(format!("Pitch {} mm, {} mm deep.", n(pitch), n(deep)));
        }
        k => return Err(format!("{} is for a mill.", k.name())),
    }
    debug_assert!(w.pen.steps.iter().all(|s| !matches!(s, crate::path::Step::Go(Move { how: How::Arc { .. }, .. }))));
    Ok(())
}
