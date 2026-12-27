//! A tool that does not stand upright: five axes at once, and what a tool
//! truly does to a part that turns under it.

use crate::area::Area;
use crate::path::{For, How, Move, Step, bent};
use crate::round::Roll;
use crate::shape::{Cutter, Shape};
use crate::{Work, many, n};
use glam::{DVec2, DVec3};
use mendy_document::cam::{Tool, ToolKind};

/// From where to where a line (`o + d * t`) is in a tool with its end at `tip`
/// that goes up along `a` for ever.
pub fn span(c: &Cutter, tip: DVec3, a: DVec3, o: DVec3, d: DVec3) -> Option<(f64, f64)> {
    let p = o - tip;
    let (pu, du) = (p.dot(a), d.dot(a));
    let (pe, de) = (p - a * pu, d - a * du);
    let (aa, bb, cc) = (de.length_squared(), pe.dot(de), pe.length_squared() - c.r * c.r);
    let (mut t1, mut t2) = (f64::NEG_INFINITY, f64::INFINITY);
    if aa < 1e-14 {
        if cc > 0.0 {
            return None;
        }
    } else {
        let q = bb * bb - aa * cc;
        if q <= 0.0 {
            return None;
        }
        (t1, t2) = ((-bb - q.sqrt()) / aa, (-bb + q.sqrt()) / aa);
    }
    // Over a height along the tool.
    let over = |h: f64| -> Option<(f64, f64)> {
        if du.abs() < 1e-12 {
            return (pu >= h).then_some((t1, t2));
        }
        let t = (h - pu) / du;
        let (x, y) = if du > 0.0 { (t1.max(t), t2) } else { (t1, t2.min(t)) };
        (x < y).then_some((x, y))
    };
    if c.is_flat() {
        return over(0.0);
    }
    if aa < 1e-14 {
        return over(c.up(pe.length().min(c.r)));
    }
    if c.is_ball() {
        let side = over(c.r);
        let m = p - a * c.r;
        let (b, k) = (m.dot(d) / d.length_squared(), (m.length_squared() - c.r * c.r) / d.length_squared());
        let q = b * b - k;
        let ball = (q > 0.0).then(|| (-b - q.sqrt(), -b + q.sqrt()));
        return match (side, ball) {
            (Some(s), Some(b)) => Some((s.0.min(b.0), s.1.max(b.1))),
            (s, b) => s.or(b),
        };
    }
    // Any other end: where it is over its profile, which is a hollow curve.
    let most = 1e4;
    let (x0, x1) = (t1.max(-most), t2.min(most));
    let g = |t: f64| pu + du * t - c.up((pe + de * t).length().min(c.r));
    let (mut x, mut y) = (x0, x1);
    for _ in 0..50 {
        let (u, v) = (x + (y - x) * 0.382, x + (y - x) * 0.618);
        if g(u) < g(v) { x = u } else { y = v }
    }
    let m = (x + y) / 2.0;
    if g(m) <= 0.0 {
        return None;
    }
    let edge = |mut out: f64| {
        if g(out) >= 0.0 {
            return out;
        }
        let mut inn = m;
        for _ in 0..40 {
            let z = (inn + out) / 2.0;
            if g(z) >= 0.0 { inn = z } else { out = z }
        }
        inn
    };
    Some((edge(x0), edge(x1)))
}

/// The skin of the part as points close to each other: what a tool must not
/// have inside itself.
pub struct Cloud {
    lo: DVec3,
    cell: f64,
    n: [usize; 3],
    first: Vec<u32>,
    pts: Vec<DVec3>,
    /// How far they are apart.
    pub each: f64,
}

impl Cloud {
    pub fn new(part: &Shape, roll: Option<&Roll>) -> Cloud {
        let half = roll.map_or(f64::MAX, |r| r.turn() / 2.0);
        let mine: Vec<&[DVec3; 3]> = part.tris.iter().filter(|t| ((t[0].y + t[1].y + t[2].y) / 3.0).abs() <= half + 1e-9).collect();
        let size: f64 = mine.iter().map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum();
        let most = if cfg!(target_arch = "wasm32") { 120_000.0 } else { 500_000.0 };
        let each = (size / most).sqrt().clamp(0.12, 5.0);
        let sets = many(mine.len(), |i| {
            // Rows along its longest side: a thin one is most often long.
            let t = mine[i];
            let j = (0..3).max_by(|a, b| t[*a].distance_squared(t[(a + 1) % 3]).total_cmp(&t[*b].distance_squared(t[(b + 1) % 3]))).unwrap();
            let (a, b, c) = (t[j], t[(j + 1) % 3], t[(j + 2) % 3]);
            let long = a.distance(b);
            let high = (b - a).cross(c - a).length() / long.max(1e-12);
            let rows = (high / each).ceil().max(1.0) as usize;
            let mut v = vec![];
            for y in 0..=rows {
                let s = y as f64 / rows as f64;
                let (p, q) = (a.lerp(c, s), b.lerp(c, s));
                let k = (long * (1.0 - s) / each).ceil() as usize;
                v.extend((0..=k).map(|x| p.lerp(q, x as f64 / k.max(1) as f64)).map(|p| roll.map_or(p, |r| r.back(p))));
            }
            v
        });
        let mut all: Vec<DVec3> = sets.concat();
        // (Thin triangles give far too many.)
        let grain = each * 0.45;
        let key = |p: &DVec3| { let q = (*p / grain).round(); [q.x as i32, q.y as i32, q.z as i32] };
        all.sort_unstable_by_key(key);
        all.dedup_by_key(|p| key(p));
        let (lo, hi) = all.iter().fold((DVec3::MAX, DVec3::MIN), |s, p| (s.0.min(*p), s.1.max(*p)));
        let (lo, hi) = if all.is_empty() { (DVec3::ZERO, DVec3::ZERO) } else { (lo, hi) };
        let cell = (each * 4.0).max((hi - lo).max_element() / 200.0).max(0.1);
        let count = ((hi - lo) / cell).floor();
        let n = [count.x as usize + 1, count.y as usize + 1, count.z as usize + 1];
        let id = |p: DVec3| { let q = ((p - lo) / cell).floor(); (q.z as usize).min(n[2] - 1) * n[0] * n[1] + (q.y as usize).min(n[1] - 1) * n[0] + (q.x as usize).min(n[0] - 1) };
        all.sort_unstable_by_key(|p| id(*p));
        let mut first = vec![0u32; n[0] * n[1] * n[2] + 1];
        for p in &all {
            first[id(*p) + 1] += 1;
        }
        for i in 1..first.len() {
            first[i] += first[i - 1];
        }
        Cloud { lo, cell, n, first, pts: all, each }
    }

    /// Each point nearer than `r` to a line from `a` along `u` for so far.
    fn along(&self, a: DVec3, u: DVec3, long: f64, r: f64, mut f: impl FnMut(DVec3)) {
        let b = a + u * long;
        let (p, q) = ((a.min(b) - r - self.lo) / self.cell, (a.max(b) + r - self.lo) / self.cell);
        if q.min_element() < 0.0 {
            return;
        }
        let from = p.floor().max(DVec3::ZERO);
        let top = [q.x, q.y, q.z];
        let end = |i: usize| (top[i].floor() as usize).min(self.n[i] - 1);
        let near = r + self.cell * 0.8661;
        for z in from.z as usize..=end(2) {
            for y in from.y as usize..=end(1) {
                for x in from.x as usize..=end(0) {
                    let i = (z * self.n[1] + y) * self.n[0] + x;
                    let (s, e) = (self.first[i] as usize, self.first[i + 1] as usize);
                    if s == e {
                        continue;
                    }
                    let m = self.lo + (DVec3::new(x as f64, y as f64, z as f64) + 0.5) * self.cell - a;
                    let t = m.dot(u).clamp(0.0, long);
                    if (m - u * t).length_squared() > near * near {
                        continue;
                    }
                    self.pts[s..e].iter().for_each(|p| f(*p));
                }
            }
        }
    }

    /// How deep the part is in the cutting end of a tool, up to a height of it.
    pub fn deep(&self, c: &Cutter, tip: DVec3, a: DVec3, long: f64) -> f64 {
        let mut most = 0f64;
        self.along(tip, a, long, c.r, |p| {
            let q = p - tip;
            let u = q.dot(a);
            let e = (q - a * u).length();
            if u <= long && e < c.r {
                most = most.max((u - c.up(e)).min(c.r - e));
            }
        });
        most
    }

    /// The same of its shank and holder: a name if one is in the part.
    pub fn stem(&self, t: &Tool, tip: DVec3, a: DVec3, gap: f64) -> Option<(&'static str, f64)> {
        // (No further up than there is any part.)
        let far = 400.0;
        for (r, from, to, what) in [(t.shank / 2.0, t.flute, t.length, "shank"), (t.holder / 2.0, t.length, far, "holder")] {
            if what == "shank" && t.shank <= t.diameter + 1e-6 || r <= 0.0 || to <= from {
                continue;
            }
            let mut most = f64::MIN;
            self.along(tip + a * from, a, to - from, r + gap, |p| {
                let q = p - tip;
                let u = q.dot(a);
                if u > from && u < to {
                    most = most.max(r + gap - (q - a * u).length());
                }
            });
            if most > 0.0 {
                return Some((what, most));
            }
        }
        None
    }

    /// How far the tool has to be pushed along itself until the part is out of
    /// it: of a tool standing on the skin 0, less where it could go deeper.
    pub fn rest(&self, c: &Cutter, tip: DVec3, a: DVec3, down: f64, up: f64) -> Option<f64> {
        let mut most = f64::MIN;
        let o = tip - a * down;
        self.along(o, a, down + up, c.r, |p| {
            let q = p - tip;
            let u = q.dot(a);
            let e = (q - a * u).length();
            if e < c.r {
                most = most.max(u - c.up(e));
            }
        });
        (most > -down).then_some(most)
    }

    /// The nearest it comes to the side of a tool between two heights of it,
    /// and which way: more than 0 in the clear.
    fn beside(&self, tip: DVec3, a: DVec3, r: f64, from: f64, to: f64, side: DVec3) -> Option<f64> {
        let mut least = f64::MAX;
        self.along(tip + a * from, a, to - from, r * 2.0, |p| {
            let q = p - tip;
            let u = q.dot(a);
            let e = q - a * u;
            // (Only what lies toward the wall.)
            if u >= from && u <= to && e.dot(side) < 0.0 {
                // How far it could go toward the wall before it meets this.
                let x = -e.dot(side);
                let y2 = e.length_squared() - x * x;
                if y2 < r * r {
                    least = least.min(x - (r * r - y2).sqrt());
                }
            }
        });
        (least < f64::MAX).then_some(least)
    }
}

/// Where the skin of a stock is met by what stands about a tool.
pub fn ring(t: &Tool, tip: DVec3, a: DVec3) -> Vec<(DVec3, &'static str)> {
    let x = a.any_orthonormal_vector();
    let y = a.cross(x);
    let mut v = vec![];
    for (r, up, what) in [(t.shank / 2.0, t.flute, "shank"), (t.holder / 2.0, t.length, "holder"), (t.holder / 2.0, t.length + 10.0, "holder")] {
        if what == "shank" && t.shank <= t.diameter + 1e-6 {
            continue;
        }
        v.extend((0..24).map(|i| { let u = DVec2::from_angle(i as f64 / 24.0 * std::f64::consts::TAU) * r * 0.98; (tip + a * up + x * u.x + y * u.y, what) }));
    }
    v
}

/// A tool of round end leans along the shape it follows: its ball stays where
/// it is, only the rest of it turns about that.
pub(crate) fn lean(w: &mut Work, cloud: &Cloud) -> Result<(), String> {
    if w.tool.kind != ToolKind::BallEnd {
        return Err("Only a ball end mill can lean along a shape: its round end cuts the same whichever way it looks.".into());
    }
    let r = w.r;
    let most = w.op.lean.clamp(0.0, 89.0).to_radians();
    let off = w.op.lean_off.clamp(0.0, 60.0).to_radians().tan();
    let aside = DVec2::from_angle(w.op.angle.to_radians()).extend(0.0);
    // Ways between two rapids, close points.
    struct Run {
        at: Vec<(DVec3, For, f64)>,
    }
    let mut runs: Vec<Run> = vec![];
    let mut at: Option<DVec3> = None;
    let mut fresh = true;
    for s in std::mem::take(&mut w.pen.steps) {
        let Step::Go(m) = s else { continue };
        let from = at.unwrap_or(m.to);
        at = Some(m.to);
        if m.why == For::Rapid {
            fresh = true;
            continue;
        }
        if fresh && m.why == For::Plunge {
            // (It comes along itself in place of straight down.)
            continue;
        }
        if fresh {
            runs.push(Run { at: vec![(from, For::Lead, m.feed)] });
            fresh = false;
        }
        let l = &mut runs.last_mut().unwrap().at;
        let line = if let How::Arc { center, cw } = m.how { bent(from, m.to, center, cw, 0.004) } else { vec![m.to] };
        for p in line {
            let a = l[l.len() - 1].0;
            let k = (a.distance(p) / 0.8).ceil().max(1.0) as usize;
            l.extend((1..=k).map(|i| (a.lerp(p, i as f64 / k as f64), m.why, m.feed)));
        }
    }
    if runs.is_empty() {
        return Err(crate::EMPTY.into());
    }
    let (tool, part, cut) = (w.tool, w.part, w.cut);
    let kept = std::sync::atomic::AtomicUsize::new(0);
    let blocked = std::sync::atomic::AtomicUsize::new(0);
    let count = runs.len();
    let tell = w.tell;
    let bent = |a: DVec3| {
        // No further out of the upright than told.
        let b = a.z.clamp(-1.0, 1.0).acos();
        if b <= most { a } else { let f = a.truncate().normalize_or(DVec2::X) * most.sin(); f.extend(most.cos()) }
    };
    let made = many(count, |i| {
        if tell(0.95 + 0.04 * i as f64 / count as f64) {
            return vec![];
        }
        let l = &runs[i].at;
        let h = 0.08 * r;
        let k = l.len();
        // Square to the shape, as the ball meets it.
        let want: Vec<DVec3> = l.iter().map(|(p, _, _)| {
            let q = p.truncate();
            let z = |d: DVec2| part.drop(q + d, &cut);
            let up = match (z(DVec2::X * h), z(-DVec2::X * h), z(DVec2::Y * h), z(-DVec2::Y * h)) {
                (Some(a), Some(b), Some(c), Some(d)) => DVec3::new((b - a) / (2.0 * h), (d - c) / (2.0 * h), 1.0).normalize(),
                _ => DVec3::Z,
            };
            bent((up + aside * off).normalize())
        }).collect();
        let mut sum = vec![0.0];
        for e in l.windows(2) {
            sum.push(sum[sum.len() - 1] + e[0].0.distance(e[1].0));
        }
        // Evenly turning: the mean of what is asked for within its radius.
        let smooth = |v: &[DVec3], far: f64| -> Vec<DVec3> {
            let (mut a, mut b) = (0, 0);
            let mut s = DVec3::ZERO;
            (0..k).map(|i| {
                while b < k && sum[b] <= sum[i] + far { s += v[b]; b += 1 }
                while sum[a] < sum[i] - far { s -= v[a]; a += 1 }
                s.normalize_or(DVec3::Z)
            }).collect()
        };
        let mut axis = smooth(&smooth(&want, r), r * 0.5);
        let free = |i: usize, a: DVec3| cloud.stem(tool, l[i].0 + DVec3::Z * r - a * r, a, 0.3).is_none();
        // Where its shank or holder would meet the part it looks another way.
        let mut turned = false;
        for i in 0..k {
            if free(i, axis[i]) {
                continue;
            }
            turned = true;
            let b = axis[i].z.clamp(-1.0, 1.0).acos();
            let u = axis[i].truncate().normalize_or(DVec2::X);
            let mut ways: Vec<DVec3> = [0.75, 0.5, 0.25, 0.0].iter().map(|k| (u * (b * k).sin()).extend((b * k).cos())).collect();
            ways.extend((1..16).flat_map(|j| [0.35, 0.65, 1.0].map(|k| (DVec2::from_angle(j as f64 / 16.0 * std::f64::consts::TAU).rotate(u) * (most * k).sin()).extend((most * k).cos()))));
            ways.sort_by(|a, c| c.dot(axis[i]).total_cmp(&a.dot(axis[i])));
            match ways.into_iter().find(|a| free(i, *a)) {
                Some(a) => axis[i] = a,
                None => { blocked.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
            }
        }
        if turned {
            let s = smooth(&axis, r * 0.7);
            for i in 0..k {
                if free(i, s[i]) || !free(i, axis[i]) {
                    axis[i] = s[i];
                }
            }
        }
        kept.fetch_add(k, std::sync::atomic::Ordering::Relaxed);
        l.iter().zip(axis).map(|((p, why, feed), a)| (*p + DVec3::Z * r, a, *why, *feed)).collect::<Vec<_>>()
    });
    if tell(0.99) {
        return Err("Stopped.".into());
    }
    let b = blocked.into_inner();
    if b > 0 {
        w.note(format!("At {} % of the way no lean is free of its holder: a longer tool, or more lean.", (100 * b / kept.into_inner().max(1)).max(1)));
    }
    let tip = |c: DVec3, a: DVec3| c - a * r;
    for l in made.into_iter().filter(|l| l.len() > 1) {
        into(w, tip(l[0].0, l[0].1), l[0].1);
        for e in l.windows(2) {
            let ((c0, a0, _, _), (c1, a1, why, feed)) = (e[0], e[1]);
            let k = (a0.angle_between(a1).to_degrees() / 3.0).ceil().max(1.0) as usize;
            for j in 1..=k {
                let t = j as f64 / k as f64;
                let a = a0.lerp(a1, t).normalize();
                w.pen.steps.push(Step::Go(Move { to: tip(c0.lerp(c1, t), a), how: How::Lean(a), why, feed }));
            }
        }
        let (c, a, _, _) = l[l.len() - 1];
        out_of(w, tip(c, a), a);
    }
    Ok(())
}

/// To a place along the tool itself: over all things, quickly to where the
/// stock begins, and then at the feed.
fn into(w: &mut Work, p: DVec3, a: DVec3) {
    let over = w.pen.over;
    let up = |z: f64| p + a * ((z - p.z).max(0.0) / a.z.max(0.05));
    let high = up(over);
    let mut near = w.top.max(p.z) + 1.0;
    if let Some(l) = w.begun {
        let c = l.cell();
        // Down as far as nothing stands within its radius.
        while near > p.z + 1.0 {
            let z = (near - 1.0).max(p.z + 0.5);
            let q = up(z);
            if l.high(q.truncate(), w.r / a.z.max(0.2) + c) > z - 0.5 {
                break;
            }
            near = z;
        }
    }
    let (rapid, lean) = (|to: DVec3, how: How| Step::Go(Move { to, how, why: For::Rapid, feed: 0.0 }), How::Lean(a));
    w.pen.steps.push(rapid(high, lean));
    let near = up(near.min(over));
    if near.distance(high) > 1e-6 {
        w.pen.steps.push(rapid(near, lean));
    }
    w.pen.steps.push(Step::Go(Move { to: p, how: lean, why: For::Plunge, feed: w.pen.plunge }));
    w.pen.at = Some(p);
}

fn out_of(w: &mut Work, p: DVec3, a: DVec3) {
    let to = p + a * ((w.pen.over - p.z).max(0.0) / a.z.max(0.05));
    w.pen.steps.push(Step::Go(Move { to, how: How::Lean(a), why: For::Rapid, feed: 0.0 }));
    w.pen.at = Some(to);
}

/// Where faces are at a height: lines, with their material on the right.
fn slice(tris: &[[DVec3; 3]], z: f64) -> Vec<Vec<DVec3>> {
    let mut bits: Vec<[DVec3; 2]> = vec![];
    for t in tris {
        let mut p = vec![];
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            if (a.z > z) != (b.z > z) {
                let (a, b) = if (a.x, a.y, a.z) < (b.x, b.y, b.z) { (a, b) } else { (b, a) };
                p.push(a.lerp(b, (z - a.z) / (b.z - a.z)));
            }
        }
        let [a, b] = p[..] else { continue };
        let out = (t[1] - t[0]).cross(t[2] - t[0]);
        if a.distance_squared(b) < 1e-14 {
            continue;
        }
        // Its outside on the left.
        let d = b - a;
        bits.push(if d.truncate().perp_dot(out.truncate()) > 0.0 { [a, b] } else { [b, a] });
    }
    let near = |a: DVec3, b: DVec3| a.distance_squared(b) < 1e-8;
    let mut out: Vec<Vec<DVec3>> = vec![];
    while let Some([a, b]) = bits.pop() {
        let mut l = std::collections::VecDeque::from([a, b]);
        loop {
            let (s, e) = (l[0], l[l.len() - 1]);
            if l.len() > 2 && near(s, e) {
                break;
            }
            if let Some(i) = bits.iter().position(|x| near(x[0], e)) {
                l.push_back(bits.swap_remove(i)[1]);
            } else if let Some(i) = bits.iter().position(|x| near(x[1], s)) {
                l.push_front(bits.swap_remove(i)[0]);
            } else {
                break;
            }
        }
        out.push(l.into());
    }
    out.sort_by(|a, b| { let s = |l: &[DVec3]| l.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>(); s(b).total_cmp(&s(a)) });
    out
}

/// So many points at even distances along a line for the middle of the tool,
/// and which way it goes at each.
fn sampled(l: &[DVec2], each: f64) -> Vec<(DVec2, DVec2)> {
    let mut out: Vec<(DVec2, DVec2)> = vec![];
    for (i, e) in l.windows(2).enumerate() {
        let u = (e[1] - e[0]).normalize_or_zero();
        let k = (e[0].distance(e[1]) / each).ceil().max(1.0) as usize;
        if i == 0 {
            out.push((e[0], u));
        } else if let Some(last) = out.last_mut() {
            last.1 = (last.1 + u).normalize_or(u);
        }
        out.extend((1..=k).map(|j| (e[0].lerp(e[1], j as f64 / k as f64), u)));
    }
    out
}

/// Which place of the one line goes with which of the other: those that go
/// the same way, in order.
fn paired(a: &[(DVec2, DVec2)], b: &[(DVec2, DVec2)]) -> Vec<(usize, usize)> {
    let (m, k) = (a.len(), b.len());
    let cost = |i: usize, j: usize| {
        let d = b[j].0 - a[i].0;
        // They lie across from each other, not further along.
        (1.0 - a[i].1.dot(b[j].1)) * 40.0 + (d.dot(a[i].1).powi(2) + d.dot(b[j].1).powi(2)) * 0.5
    };
    let mut best = vec![f32::MAX; m * k];
    let mut from = vec![0u8; m * k];
    for i in 0..m {
        for j in 0..k {
            let c = cost(i, j) as f32;
            let mut x = (f32::MAX, 0u8);
            if i == 0 && j == 0 {
                x = (0.0, 0);
            }
            if i > 0 && j > 0 { x = (best[(i - 1) * k + j - 1], 1) }
            // (Standing still on one of them costs a little.)
            if i > 0 && best[(i - 1) * k + j] + 0.02 < x.0 { x = (best[(i - 1) * k + j] + 0.02, 2) }
            if j > 0 && best[i * k + j - 1] + 0.02 < x.0 { x = (best[i * k + j - 1] + 0.02, 3) }
            best[i * k + j] = x.0 + c;
            from[i * k + j] = x.1;
        }
    }
    let (mut i, mut j) = (m - 1, k - 1);
    let mut out = vec![(i, j)];
    while i + j > 0 {
        match from[i * k + j] {
            1 => { i -= 1; j -= 1 }
            2 => i -= 1,
            _ => j -= 1,
        }
        out.push((i, j));
    }
    out.reverse();
    out
}

/// Leaning walls with the side of the tool.
pub(crate) fn swarf(w: &mut Work) -> Result<(), String> {
    let tris: Vec<[DVec3; 3]> = w.sight.walls.concat();
    if tris.is_empty() {
        return Err("Select the leaning walls that the side of the tool is to finish.".into());
    }
    if let Some(t) = tris.iter().find(|t| { let c = (t[1] - t[0]).cross(t[2] - t[0]); c.z.abs() > 0.94 * c.length() && c.length() > 1e-6 }) {
        let _ = t;
        return Err("One of the faces is too flat for the side of a tool: it leans 70 degrees or more. Finish it with Parallel or Constant Stepover.".into());
    }
    let (lo, hi) = tris.iter().flatten().fold((f64::MAX, f64::MIN), |s, p| (s.0.min(p.z), s.1.max(p.z)));
    let high = hi - lo;
    if high < 0.05 {
        return Err("Those walls have no height.".into());
    }
    if high > w.tool.length {
        return Err(format!("The walls are {} mm high, but the tool stands out only {} mm.", n(high), n(w.tool.length)));
    }
    if high > w.tool.flute {
        w.note(format!("The walls are {} mm high, more than its {} mm of cutting edge.", n(high), n(w.tool.flute)));
    }
    // (The walls alone: a floor at their foot is met by its end, not its side.)
    let cloud = &Cloud::new(&Shape::new(tris.clone()), None);
    let e = (high * 0.002).max(1e-3);
    let (below, above) = (slice(&tris, lo + e), slice(&tris, hi - e));
    if below.is_empty() || below.len() != above.len() {
        return Err("Those walls do not reach from one height to another everywhere. Select walls that begin and end level.".into());
    }
    let r = w.r + w.op.leave;
    let ring = |l: &[DVec3]| l.len() > 3 && l[0].distance(l[l.len() - 1]) < 1e-3;
    let mut left: Vec<Vec<DVec3>> = above;
    for l0 in below {
        // The one over it.
        let mid = |l: &[DVec3]| l.iter().sum::<DVec3>() / l.len() as f64;
        let i = (0..left.len()).min_by(|a, b| mid(&left[*a]).distance(mid(&l0)).total_cmp(&mid(&left[*b]).distance(mid(&l0)))).unwrap();
        let l1 = left.swap_remove(i);
        if ring(&l0) != ring(&l1) {
            return Err("A wall is closed at one end and open at the other.".into());
        }
        let closed = ring(&l0);
        // Beside them, for the middle of the tool: more where the wall leans,
        // for a leaning tool is wider there.
        let lean = tris.iter().map(|t| { let c = (t[1] - t[0]).cross(t[2] - t[0]); c.z.abs() / c.length().max(1e-12) }).fold(0.0, f64::max);
        let far = r / (1.0 - lean * lean).max(0.05).sqrt();
        let beside = |l: &[DVec3]| -> Vec<DVec2> {
            let flat: Vec<DVec2> = l.iter().map(|p| p.truncate()).collect();
            if !closed {
                // (Its outside lies on the left.)
                return crate::flat::beside_line(&flat, far, false);
            }
            let inside = crate::area::turn(flat[..flat.len() - 1].iter().copied()) > 0.0;
            let mut own = flat[..flat.len() - 1].to_vec();
            if !inside {
                own.reverse();
            }
            // A ring that goes anticlockwise has its outside within.
            let a = Area::of(&[own]);
            let s = if inside { a.grow(-far) } else { a.grow(far) };
            let Some(mut m) = s.loops().filter(|l| crate::area::turn(l.iter().copied()) > 0.0).max_by(|a, b| crate::area::turn(a.iter().copied()).total_cmp(&crate::area::turn(b.iter().copied()))) else { return vec![] };
            if !inside {
                m.reverse();
            }
            m
        };
        let (mut a, mut b) = (beside(&l0), beside(&l1));
        if a.len() < 2 || b.len() < 2 {
            return Err(format!("A {} mm tool does not fit in there.", n(w.tool.diameter)));
        }
        if closed {
            // Both begun in the middle of the longest side of the one.
            let k = a.len();
            let i = (0..k).max_by(|x, y| a[*x].distance(a[(x + 1) % k]).total_cmp(&a[*y].distance(a[(y + 1) % k]))).unwrap();
            let (m, u) = ((a[i] + a[(i + 1) % k]) / 2.0, (a[(i + 1) % k] - a[i]).normalize_or_zero());
            a = std::iter::once(m).chain((1..=k).map(|j| a[(i + j) % k])).chain([m]).collect();
            let k = b.len();
            let mut best: Option<(f64, usize, DVec2)> = None;
            for j in 0..k {
                let (p, q) = (b[j], b[(j + 1) % k]);
                let x = crate::area::onto([p, q], m);
                let v = (q - p).normalize_or_zero();
                let c = x.distance(m) + (1.0 - u.dot(v)) * 50.0;
                if best.is_none_or(|b| c < b.0) {
                    best = Some((c, j, x));
                }
            }
            let (_, j, x) = best.unwrap();
            b = std::iter::once(x).chain((1..=k).map(|i| b[(j + i) % k])).chain([x]).collect();
        }
        // The free side lies on the left: climbing.
        if !w.op.climb {
            a.reverse();
            b.reverse();
        }
        let side = if w.op.climb { 1.0 } else { -1.0 };
        let long = |l: &[DVec2]| l.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
        let each = (long(&a).max(long(&b)) / 1500.0).max(0.4);
        let (sa, sb) = (sampled(&a, each), sampled(&b, each));
        if (w.tell)(0.3) {
            return Err("Stopped.".into());
        }
        let pairs = paired(&sa, &sb);
        // Each pose: from the lower place to the upper, then as near to the wall
        // as it goes at both ends.
        let (z0, z1) = (lo + e, hi - e);
        let mut worst = 0f64;
        let mut poses = many(pairs.len(), |i| {
            let (p, q) = (sa[pairs[i].0], sb[pairs[i].1]);
            let u = (p.1 + q.1).normalize_or(p.1);
            let out = (u.perp() * side).extend(0.0);
            let (mut a, mut b) = (p.0.extend(z0), q.0.extend(z1));
            for _ in 0..5 {
                let d = (b - a).normalize();
                let long = (b - a).length();
                // Square to the tool, away from the wall.
                let s = (out - d * out.dot(d)).normalize();
                let near = |x: f64, y: f64| cloud.beside(a, d, r, x * long, y * long, s).map(|g| g - 0.0);
                let (g0, g1) = (near(0.02, 0.35), near(0.65, 0.98));
                let limit = |g: Option<f64>| g.map_or(0.0, |g| if g > 1.0 { 0.0 } else { g });
                a -= s * limit(g0);
                b -= s * limit(g1);
            }
            (a, b)
        });
        // Once more evenly: a place that was pushed alone is taken along.
        for _ in 0..2 {
            let was = poses.clone();
            for i in 1..poses.len() - 1 {
                poses[i].0 = (was[i - 1].0 + was[i].0 * 2.0 + was[i + 1].0) / 4.0;
                poses[i].1 = (was[i - 1].1 + was[i].1 * 2.0 + was[i + 1].1) / 4.0;
            }
        }
        for (a, b) in &poses {
            worst = worst.max((*b - *a).normalize().z.clamp(-1.0, 1.0).acos());
        }
        w.note(format!("The tool leans up to {} degrees.", n((worst.to_degrees() * 10.0).round() / 10.0)));
        // Its end: down to the foot of the walls with its lowest edge.
        let foot = lo - w.op.through + w.op.leave_floor;
        let levels = crate::flat::steps(hi, foot, w.op.step_down);
        let reach = if w.cut.is_flat() { w.r } else { w.r - w.tool.corner.min(w.r) };
        let pose = |(a, b): &(DVec3, DVec3), z: f64| {
            let d = (*b - *a).normalize();
            let dip = (1.0 - d.z * d.z).max(0.0).sqrt() * reach;
            (*a + d * ((z + dip - a.z) / d.z), d)
        };
        let feed = w.pen.feed;
        for (_, z) in levels {
            let l: Vec<(DVec3, DVec3)> = poses.iter().map(|p| pose(p, z)).collect();
            // On and off beside the wall.
            let aside = |i: usize, j: usize, k: f64| {
                let u = (l[j].0 - l[i].0).truncate().normalize_or(DVec2::X);
                let (p, d) = l[i];
                (p + (u.perp() * side * k).extend(0.0) * (w.op.lead + 0.5), d)
            };
            let m = l.len();
            let (on, off) = (aside(0, 1, 1.0), { let u = (l[m - 1].0 - l[m - 2].0).truncate().normalize_or(DVec2::X); let (p, d) = l[m - 1]; (p + (u.perp() * side).extend(0.0) * (w.op.lead + 0.5), d) });
            into(w, on.0, on.1);
            let go = |w: &mut Work, (p, d): (DVec3, DVec3), why: For| w.pen.steps.push(Step::Go(Move { to: p, how: How::Lean(d), why, feed }));
            go(w, l[0], For::Lead);
            for p in &l[1..] {
                go(w, *p, For::Cut);
            }
            go(w, off, For::Lead);
            out_of(w, off.0, off.1);
        }
    }
    Ok(())
}
