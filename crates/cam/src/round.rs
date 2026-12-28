//! A part in a rotary axis, cut all round: laid out flat. X stays, Y is the
//! way round at one radius, Z the height over the axis. All that is planned
//! for a flat part is planned there, and tried out as it truly is.

use crate::area::Area;
use crate::path::{For, Hole, How, Move, Step, bent};
use crate::{Block, Job, Sight, check};
use glam::DVec3;
use mendy_document::cam::OpKind;
use std::f64::consts::{PI, TAU};

/// The axis is X; upright is +Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roll {
    /// Y counts along a circle of this radius.
    pub r: f64,
    /// The height of Z = 0 over the axis.
    pub zero: f64,
}

impl Roll {
    pub fn to(&self, p: DVec3) -> DVec3 {
        DVec3::new(p.x, p.y.atan2(p.z) * self.r, p.y.hypot(p.z) - self.zero)
    }
    pub fn back(&self, p: DVec3) -> DVec3 {
        let (s, c) = (p.y / self.r).sin_cos();
        let h = p.z + self.zero;
        DVec3::new(p.x, h * s, h * c)
    }
    /// The way the tool looks at a place, from its end up.
    pub fn up(&self, y: f64) -> DVec3 {
        let (s, c) = (y / self.r).sin_cos();
        DVec3::new(0.0, s, c)
    }
    /// How long a straight move truly is.
    pub fn long(&self, a: DVec3, b: DVec3) -> f64 {
        let h = (a.z + b.z) / 2.0 + self.zero;
        DVec3::new(b.x - a.x, (b.y - a.y) / self.r * h, b.z - a.z).length()
    }
    pub fn turn(&self) -> f64 {
        TAU * self.r
    }
    fn scaled(&self, k: f64) -> Roll {
        Roll { r: self.r * k, ..*self }
    }
}

/// What goes all round is cut so far past where it began.
pub const OVER: f64 = 0.5;

/// The full turn and that bit more, as wide as `x`.
pub fn sheet(roll: &Roll, x: [f64; 2]) -> Area {
    let y = PI * roll.r + OVER;
    Area::rect(glam::DVec2::new(x[0], -y), glam::DVec2::new(x[1], y))
}

/// Triangles about the axis laid out flat, so fine that they lie on the
/// shape, all round and as far on as a tool may reach.
pub fn unrolled(tris: &[[DVec3; 3]], roll: &Roll) -> Vec<[DVec3; 3]> {
    let mut out = vec![];
    let far = PI * roll.r * 1.3 + 5.0;
    // (Ends of a shaft stand upright in it: their rims are those of others.)
    let end = |t: &[DVec3; 3]| { let n = (t[1] - t[0]).cross(t[2] - t[0]); n.x.abs() > 0.99999 * n.length() };
    let mut todo: Vec<([DVec3; 3], u8)> = tris.iter().filter(|t| !end(t)).map(|t| (*t, 0)).collect();
    while let Some((t, deep)) = todo.pop() {
        // Its longest side across the axis, as an angle.
        let wide = |a: DVec3, b: DVec3| {
            let (p, q) = (a.truncate_x(), b.truncate_x());
            let mid = ((p + q) / 2.0).length().max(1e-9);
            // How far the middle of the side is off the arc.
            ((p.length() + q.length()) / 2.0 - mid).abs().max((p.length() - q.length()).abs() * p.angle_to(q).abs() * 0.02 * f64::from(p.length() > 1e-6 && q.length() > 1e-6))
        };
        let e = [wide(t[0], t[1]), wide(t[1], t[2]), wide(t[2], t[0])];
        let i = (0..3).max_by(|a, b| e[*a].total_cmp(&e[*b])).unwrap();
        if e[i] > 0.003 && deep < 24 {
            let (a, b, c) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3]);
            let m = (a + b) / 2.0;
            todo.extend([([a, m, c], deep + 1), ([m, b, c], deep + 1)]);
            continue;
        }
        let mut p = t.map(|p| roll.to(p));
        // (One on the axis has no place of its own.)
        let on = t.map(|p| p.truncate_x().length() < 1e-6);
        let base = (0..3).find(|i| !on[*i]).unwrap_or(0);
        for i in 0..3 {
            if on[i] {
                p[i].y = p[base].y;
            }
            let d = p[i].y - p[base].y;
            p[i].y -= (d / roll.turn()).round() * roll.turn();
        }
        for k in -1..=1 {
            let q = p.map(|p| p + DVec3::Y * k as f64 * roll.turn());
            if q.iter().any(|p| p.y > -far) && q.iter().any(|p| p.y < far) {
                out.push(q);
            }
        }
    }
    out
}

trait Across {
    fn truncate_x(self) -> glam::DVec2;
}
impl Across for DVec3 {
    fn truncate_x(self) -> glam::DVec2 {
        glam::DVec2::new(self.y, self.z)
    }
}

/// A face's triangles laid out as one piece: cut open where it is not. True
/// if it goes all round.
pub fn face(tris: &[[DVec3; 3]], roll: &Roll) -> (Vec<[DVec3; 3]>, bool) {
    let all = unrolled(tris, roll);
    let turn = roll.turn();
    // Which of its places round about are taken.
    let k = 720;
    let mut taken = vec![false; k];
    let at = |y: f64| ((y / turn + 0.5) * k as f64).floor() as i64;
    for t in &all {
        let (a, b) = t.iter().fold((f64::MAX, f64::MIN), |s, p| (s.0.min(p.y), s.1.max(p.y)));
        for i in at(a + 1e-9)..=at(b - 1e-9).min(at(a + 1e-9) + k as i64) {
            taken[i.rem_euclid(k as i64) as usize] = true;
        }
    }
    if taken.iter().all(|t| *t) {
        return (all, true);
    }
    // Cut in the middle of the widest gap.
    let mut best = (0, 0);
    let mut run = 0;
    for i in 0..2 * k {
        run = if taken[i % k] { 0 } else { run + 1 };
        if run > best.0 && run <= k {
            best = (run, i);
        }
    }
    let gap = ((best.1 as f64 + 1.0 - best.0 as f64 / 2.0) / k as f64 - 0.5) * turn;
    let mid = |t: &[DVec3; 3]| (t[0].y + t[1].y + t[2].y) / 3.0;
    let moved: Vec<[DVec3; 3]> = all.iter().filter(|t| (-turn / 2.0..turn / 2.0).contains(&mid(t))).map(|t| {
        let by = -((mid(t) - gap) / turn).floor() * turn;
        t.map(|p| p + DVec3::Y * by)
    }).collect();
    // The turn in which its middle is nearest to the top.
    let (a, b) = moved.iter().flatten().fold((f64::MAX, f64::MIN), |s, p| (s.0.min(p.y), s.1.max(p.y)));
    let by = -((a + b) / 2.0 / turn).round() * turn;
    (moved.into_iter().map(|t| t.map(|p| p + DVec3::Y * by)).collect(), false)
}

/// What a face covers, seen from the axis' outside.
pub fn seen(tris: &[[DVec3; 3]], roll: &Roll) -> Area {
    let (l, whole) = face(tris, roll);
    let flat: Vec<Vec<glam::DVec2>> = l.iter().filter_map(|t| {
        let mut l = t.map(|p| p.truncate()).to_vec();
        let a = (l[1] - l[0]).perp_dot(l[2] - l[0]);
        if a < 0.0 {
            l.reverse();
        }
        (a.abs() > 1e-9).then_some(l)
    }).collect();
    let a = Area::joined(&flat).grow(5e-4).grow(-5e-4);
    match a.bounds() {
        Some((lo, hi)) if whole => a.and(&sheet(roll, [lo.x - 1.0, hi.x + 1.0])),
        _ => a,
    }
}

/// A line about the axis, laid out without a jump.
pub fn line(l: &[DVec3], roll: &Roll) -> Vec<DVec3> {
    let mut out: Vec<DVec3> = vec![];
    for (i, p) in l.iter().enumerate() {
        let k = i.checked_sub(1).map_or(1, |j| {
            let (a, b) = (l[j].truncate_x(), p.truncate_x());
            let t = if a.length() < 1e-9 || b.length() < 1e-9 { 0.0 } else { a.angle_to(b).abs() };
            (t / 0.02).ceil().max(1.0) as usize
        });
        for j in 1..=k {
            let q = if i == 0 { *p } else { l[i - 1].lerp(*p, j as f64 / k as f64) };
            let mut q = roll.to(q);
            if let Some(a) = out.last() {
                q.y -= ((q.y - a.y) / roll.turn()).round() * roll.turn();
            }
            out.push(q);
        }
    }
    let m = out.iter().map(|p| p.y).sum::<f64>() / out.len().max(1) as f64;
    let by = -(m / roll.turn()).round() * roll.turn();
    out.iter_mut().for_each(|p| p.y += by);
    out
}

fn stretch(a: &Area, k: f64) -> Area {
    Area(a.0.iter().map(|s| s.iter().map(|l| l.iter().map(|p| [p[0], p[1] * k]).collect()).collect()).collect())
}

impl Sight {
    fn stretched(&self, k: f64) -> Sight {
        let y = |p: DVec3| DVec3::new(p.x, p.y * k, p.z);
        Sight {
            floors: self.floors.iter().map(|(a, z)| (stretch(a, k), *z)).collect(),
            faces: stretch(&self.faces, k),
            lines: self.lines.iter().map(|l| l.iter().map(|p| y(*p)).collect()).collect(),
            bores: self.bores.iter().map(|b| crate::Bore { at: glam::DVec2::new(b.at.x, b.at.y * k), ..*b }).collect(),
            spans: self.spans.clone(),
            some: self.some,
            contain: self.contain.as_ref().map(|a| stretch(a, k)),
            avoid: self.avoid.as_ref().map(|a| stretch(a, k)),
            walls: vec![],
        }
    }
}

/// The lowest place of the part that the end of a tool meets.
fn reached(job: &Job, op: &mendy_document::cam::Op, x: [f64; 2]) -> Option<f64> {
    let roll = job.roll?;
    let r = job.cam.tool(op.tool).map_or(1.0, |t| t.diameter / 2.0);
    let c = crate::shape::Cutter::flat(r * 0.8);
    let (n, m) = (80, 90);
    crate::many(m, |k| (0..=n).filter_map(|i| job.part.drop(glam::DVec2::new(x[0] + (x[1] - x[0]) * i as f64 / n as f64, roll.turn() * (k as f64 / m as f64 - 0.5)), &c)).fold(f64::MAX, f64::min)).into_iter().min_by(f64::total_cmp).filter(|z| *z < f64::MAX)
}

/// The height at which an operation has to be true to size: a circle there is
/// laid out as long as it is. Above it the tool then leaves a little on the
/// walls, for it does not turn with them; below it would cut into them.
pub fn floor_of(job: &Job, i: usize) -> f64 {
    let s = &job.sights[i];
    let op = &job.cam.setups[job.setup].ops[i];
    let roll = job.roll.unwrap();
    // Straight into it from outside, a hole is only itself where it opens.
    if op.kind == OpKind::Drill {
        return roll.r;
    }
    let low = |z: f64| z + roll.zero;
    let deep = op.depth.unwrap_or(0.0);
    let floors = s.floors.iter().map(|f| f.1 - deep);
    let lines = s.lines.iter().flatten().map(|p| p.z - deep);
    let mut least = floors.chain(lines).map(low).fold(f64::MAX, f64::min);
    if least == f64::MAX {
        // What of the part looks up: not deeper than its lowest place there,
        // and only where the tool gets to.
        least = if s.faces.empty() { let (lo, hi) = job.block.part; low(op.depth.map_or_else(|| if op.kind == OpKind::Face { hi.z } else { reached(job, op, [lo.x, hi.x]).unwrap_or(hi.z) }, |d| hi.z - d)) } else {
            let r = s.faces.rim();
            low(job.part.tris.iter().flatten().filter(|p| r.has(p.truncate())).map(|p| p.z).fold(f64::MAX, f64::min) - deep)
        };
    }
    let most = roll.r;
    let thin = job.cam.tool(op.tool).map_or(1.0, |t| t.diameter / 2.0);
    if least == f64::MAX { most } else { least.clamp((thin * 1.5).min(most).max(most * 0.1), most) }
}

/// Back from the layout of one operation to that of the setup: arcs as short
/// lines, and all that touches the shape truly on it.
pub(crate) fn settle(job: &Job, op: &mendy_document::cam::Op, steps: &mut Vec<Step>, k: f64) {
    let roll = job.roll.unwrap();
    let tool = job.cam.tool(op.tool).cloned().unwrap_or_default();
    let cut = crate::shape::Cutter::of(&tool);
    // Only what follows the shape, or clears it: letters and holes go into it.
    let follow = op.kind.follows() || op.kind == OpKind::Pencil;
    let clear = follow || op.kind == OpKind::Rough;
    let each = (roll.r * 0.02).clamp(0.05, 1.0);
    let mut at: Option<DVec3> = None;
    let mut out: Vec<Step> = vec![];
    let back = |p: DVec3| DVec3::new(p.x, p.y / k, p.z);
    for s in steps.iter() {
        match *s {
            Step::Go(m) => {
                let from = at.unwrap_or(m.to);
                at = Some(m.to);
                let line = if let How::Arc { center, cw } = m.how { bent(from, m.to, center, cw, 0.003) } else { vec![m.to] };
                let mut a = from;
                for p in line {
                    // Truly round, not across the arc.
                    let n = if clear && m.why != For::Rapid { (a.distance(p) / each).ceil().max(1.0) as usize } else { 1 };
                    out.extend((1..=n).map(|i| Step::Go(Move { to: back(a.lerp(p, i as f64 / n as f64)), how: How::Line, ..m })));
                    a = p;
                }
            }
            Step::Hole(h) => {
                at = Some(h.at.extend(job.over()));
                let p = glam::DVec2::new(h.at.x, h.at.y / k);
                let mut to = h.to;
                // The floor of a hole about the axis is seen by nobody from
                // above: held against the true shape.
                if op.depth.is_none() && matches!(tool.kind, mendy_document::cam::ToolKind::Drill | mendy_document::cam::ToolKind::Reamer) {
                    let r = job.sights.iter().flat_map(|s| &s.bores).filter(|b| b.at.distance(p) < 1e-3).map(|b| b.r).fold(cut.r, f64::min);
                    let up = job.cloud().rest(&cut.thinner((r * 0.95).max(0.01)), roll.back(p.extend(to)), roll.up(p.y), 0.0, h.from - to);
                    if let Some(d) = up.filter(|d| *d > 0.0) {
                        to += d + op.leave_floor;
                    }
                }
                out.push(Step::Hole(Hole { at: p, to, ..h }));
            }
            Step::Wear(_) => {}
        }
    }
    if clear {
        let cloud = job.cloud();
        let new = crate::many(out.len(), |i| {
            let Step::Go(m) = out[i] else { return out[i] };
            if m.why == For::Rapid || m.to.z > job.block.hi.z {
                return out[i];
            }
            let p = m.to;
            let z = cloud.rest(&cut, roll.back(p), roll.up(p.y), cut.r * 0.5 + 1.0, job.block.hi.z - p.z + 1.0).map(|d| p.z + d + op.leave);
            let z = match z {
                Some(z) if z > p.z => z,
                // It may go down as far as it is laid out wrong.
                Some(z) if follow && p.z - z < cut.r * 0.4 && m.why == For::Cut => z,
                _ => p.z,
            };
            Step::Go(Move { to: p.truncate().extend(z), ..m })
        });
        out = straight(new);
    }
    *steps = out;
}

/// Short pieces that lie in one line, as one.
fn straight(steps: Vec<Step>) -> Vec<Step> {
    let end = |s: &Step| if let Step::Go(m) = s { Some(*m) } else { None };
    let mut out: Vec<Step> = Vec::with_capacity(steps.len() / 4 + 1);
    let mut i = 0;
    while i < steps.len() {
        let (Some(m), Some(a)) = (end(&steps[i]), out.last().and_then(end)) else {
            out.push(steps[i]);
            i += 1;
            continue;
        };
        // As far on as all between stays by the line, longer by turns.
        let fits = |k: usize| {
            let Some(b) = end(&steps[k]) else { return false };
            let d = b.to - a.to;
            let l = d.length_squared();
            l > 1e-12 && (i..k).all(|j| end(&steps[j]).is_some_and(|q| {
                let t = (q.to - a.to).dot(d) / l;
                (0.0..=1.0).contains(&t) && (a.to + d * t).distance_squared(q.to) < 0.002 * 0.002
            }))
        };
        let same = |k: usize| end(&steps[k]).is_some_and(|q| q.why == m.why && q.feed == m.feed && matches!(q.how, How::Line));
        let mut k = i;
        if matches!(m.how, How::Line) && m.why != For::Rapid {
            while k + 1 < steps.len() && k - i < 400 && same(k + 1) && fits(k + 1) {
                k += 1;
            }
        }
        out.push(steps[k]);
        i = k + 1;
    }
    out
}

impl Job {
    /// The same with Y as long as it is at another radius.
    pub(crate) fn stretched(&self, k: f64) -> Job {
        let b = |b: &Block| { let y = |p: DVec3| DVec3::new(p.x, p.y * k, p.z); Block { lo: y(b.lo), hi: y(b.hi), bar: None, part: (y(b.part.0), y(b.part.1)) } };
        Job {
            cam: self.cam.clone(),
            setup: self.setup,
            part: crate::shape::Shape::new(self.part.tris.iter().map(|t| t.map(|p| DVec3::new(p.x, p.y * k, p.z))).collect()),
            block: b(&self.block),
            sights: self.sights.iter().map(|s| s.stretched(k)).collect(),
            holds: vec![],
            before: None,
            roll: self.roll.map(|r| r.scaled(k)),
            cloud: Default::default(),
        }
    }
}

impl check::Left {
    /// The same stock with Y as long as it is at another radius.
    pub(crate) fn stretched(&self, k: f64) -> check::Left {
        let check::Left::Mill { lo, cell, n, z, bottom, roll } = self else { return self.clone() };
        let rows = ((n[1] - 1) as f64 * k).ceil() as usize + 1;
        let new = (0..rows).flat_map(|y| { let from = ((y as f64 / k).round() as usize).min(n[1] - 1); z[from * n[0]..(from + 1) * n[0]].iter().copied() }).collect();
        check::Left::Mill { lo: glam::DVec2::new(lo.x, lo.y * k), cell: *cell, n: [n[0], rows], z: new, bottom: *bottom, roll: roll.map(|r| r.scaled(k)) }
    }
}
