//! What the paths do to the stock, tried move by move, apart from how they
//! were made: tools that run into the part, rapids and holders through
//! material, and what is left over.

use crate::path::{For, How, Path, bent};
use crate::shape::{Cutter, Shape};
use crate::{Block, Job, many, n};
use glam::{DVec2, DVec3};
use mendy_document::cam::{OpKind, SetupKind, ToolKind};

/// One straight piece of all that is done.
#[derive(Clone, Copy, Debug)]
pub struct Bit {
    pub from: DVec3,
    pub to: DVec3,
    pub why: For,
    pub feed: f64,
    /// Which of the paths, and which of its steps.
    pub path: u32,
    pub step: u32,
}

/// All moves as straight pieces, one path after the other.
pub fn bits(paths: &[Path]) -> Vec<Bit> {
    let mut out = vec![];
    for (i, p) in paths.iter().enumerate() {
        // (Where it comes from is not known: the first move is only a place.)
        let mut at: Option<DVec3> = None;
        let first = p.steps.iter().map(|s| match s {
            crate::path::Step::Go(m) => m.to,
            crate::path::Step::Hole(h) => h.at.extend(h.from.max(0.0)),
        }).next().unwrap_or_default();
        let mut steps = p.steps.iter().enumerate().flat_map(|(k, s)| std::iter::repeat_n(k as u32, if let crate::path::Step::Hole(h) = s { crate::path::drilled(h, 0.0).len() } else { 1 }));
        for (from, m) in p.moves(first) {
            let step = steps.next().unwrap_or(0);
            let from = at.unwrap_or(from);
            let mut push = |from: DVec3, to: DVec3| out.push(Bit { from, to, why: m.why, feed: m.feed, path: i as u32, step });
            if let How::Arc { center, cw } = m.how {
                let mut a = from;
                for b in bent(from, m.to, center, cw, 0.004) {
                    push(a, b);
                    a = b;
                }
            } else {
                push(from, m.to);
            }
            at = Some(m.to);
        }
    }
    out
}

/// Minutes each path takes.
pub fn minutes(job: &Job, paths: &[Path], bits: &[Bit]) -> Vec<f64> {
    let rapid = job.cam.machine.rapid.max(1.0);
    let mut v = vec![0.0; paths.len()];
    for b in bits {
        v[b.path as usize] += b.from.distance(b.to) / if b.why == For::Rapid || b.feed <= 0.0 { rapid } else { b.feed.min(job.cam.machine.max_feed.max(1.0)) };
    }
    for (p, v) in paths.iter().zip(&mut v) {
        *v += p.steps.iter().map(|s| if let crate::path::Step::Hole(h) = s { h.dwell / 60.0 } else { 0.0 }).sum::<f64>();
    }
    v
}

/// The stock as heights over a grid; or as radii along a bar.
#[derive(Clone)]
pub enum Left {
    Mill { lo: DVec2, cell: f64, n: [usize; 2], z: Vec<f32>, bottom: f32 },
    Bar { lo: f64, cell: f64, out: Vec<f32>, inn: Vec<f32> },
}

const NONE: f32 = f32::NEG_INFINITY;

impl Left {
    pub fn new(job: &Job, fine: usize) -> Left {
        let whole = Left::whole(job, fine);
        let Some((was, f)) = &job.before else { return whole };
        // What there is of each column, seen from above; whatever is free
        // under it is taken for full.
        let to = |p: DVec3| f.to(p);
        match whole {
            Left::Mill { lo, cell, n, mut z, bottom } => {
                let (high, low) = (job.block.hi.z, job.block.lo.z);
                let step = (cell / 2.0).clamp(0.05, 0.5);
                let k = ((high - low) / step).ceil() as usize;
                let rows = many(n[1], |y| (0..n[0]).map(|x| {
                    if z[y * n[0] + x] == NONE {
                        return NONE;
                    }
                    let q = lo + DVec2::new(x as f64, y as f64) * cell;
                    // (The outermost lines of it lie on its sides.)
                    let mid = (job.block.lo + job.block.hi).truncate() / 2.0;
                    let q = q.clamp(job.block.lo.truncate(), job.block.hi.truncate());
                    let q = q - (q - mid) * 1e-6;
                    let at = |z: f64| was.holds(to(q.extend(z)));
                    let top = high - 1e-6;
                    if at(top) {
                        return high as f32;
                    }
                    let Some(i) = (1..=k).find(|i| at((top - *i as f64 * step).max(low + 1e-6))) else { return bottom };
                    let (mut free, mut full) = (top - (i - 1) as f64 * step, (top - i as f64 * step).max(low + 1e-6));
                    for _ in 0..12 {
                        let m = (free + full) / 2.0;
                        if at(m) { full = m } else { free = m }
                    }
                    free as f32
                }).collect::<Vec<f32>>());
                z = rows.concat();
                Left::Mill { lo, cell, n, z, bottom }
            }
            Left::Bar { lo, cell, out, inn } => {
                // As thick as it is anywhere around.
                let r = out[0] as f64;
                let rows = many(out.len(), |i| {
                    let z = (lo + i as f64 * cell).clamp(job.block.lo.z + 1e-6, job.block.hi.z - 1e-6);
                    (0..=200).rev().map(|k| r * k as f64 / 200.0).find(|r| (0..72).any(|a| was.holds(to((DVec2::from_angle(a as f64 / 72.0 * std::f64::consts::TAU) * *r * 0.99999).extend(z))))).map_or(0.0, |x| (x + r / 200.0).min(r) as f32)
                });
                Left::Bar { lo, cell, out: rows, inn }
            }
        }
    }

    /// Is there material?
    fn holds(&self, p: DVec3) -> bool {
        match self {
            Left::Mill { lo, cell, n, z, bottom } => {
                let q = ((p.truncate() - *lo) / *cell).round();
                if q.x < 0.0 || q.y < 0.0 || q.x as usize >= n[0] || q.y as usize >= n[1] {
                    return false;
                }
                let h = z[q.y as usize * n[0] + q.x as usize];
                h > *bottom && p.z >= *bottom as f64 && p.z <= h as f64
            }
            Left::Bar { lo, cell, out, inn } => {
                let i = ((p.z - *lo) / *cell).round();
                if i < 0.0 || i as usize >= out.len() {
                    return false;
                }
                let r = p.truncate().length();
                r <= out[i as usize] as f64 && r >= inn[i as usize] as f64
            }
        }
    }

    /// The highest place of it.
    pub fn top(&self) -> f64 {
        match self {
            Left::Mill { z, bottom, .. } => z.iter().copied().fold(*bottom, f32::max) as f64,
            Left::Bar { lo, cell, out, .. } => *lo + *cell * out.len() as f64,
        }
    }

    /// Where it is higher than that.
    pub fn higher(&self, than: f64) -> crate::area::Area {
        let Left::Mill { lo, cell, n, z, .. } = self else { return Default::default() };
        let mut l = vec![];
        for y in 0..n[1] {
            let mut x = 0;
            while x < n[0] {
                let from = x;
                while x < n[0] && z[y * n[0] + x] as f64 > than {
                    x += 1;
                }
                if x > from {
                    let (a, b) = (*lo + (DVec2::new(from as f64, y as f64) - 0.5) * *cell, *lo + (DVec2::new(x as f64, y as f64) + DVec2::new(-0.5, 0.5)) * *cell);
                    l.push(vec![a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)]);
                }
                x += 1;
            }
        }
        // (Rows that touch become one.)
        crate::area::Area::joined(&l).grow(*cell * 0.05)
    }

    /// The block as it was at first.
    fn whole(job: &Job, fine: usize) -> Left {
        let b = &job.block;
        if job.cam.setups[job.setup].kind == SetupKind::Lathe {
            let k = 2000;
            let cell = (b.hi.z - b.lo.z) / k as f64;
            return Left::Bar { lo: b.lo.z, cell, out: vec![b.bar.map_or(b.hi.x, |b| b.1) as f32; k], inn: vec![0.0; k] };
        }
        let size = (b.hi - b.lo).truncate();
        // Some cells across the thinnest tool.
        let used = |t: u32| job.cam.setups[job.setup].ops.iter().any(|o| o.tool == t && !o.suppressed);
        let thin = job.cam.tools.iter().filter(|t| used(t.number)).map(|t| t.diameter).fold(6.0, f64::min);
        let cell = (thin / 10.0).min(size.max_element() / 300.0).max((size.x * size.y / fine as f64).sqrt()).max(0.01);
        let n = [(size.x / cell).ceil() as usize + 1, (size.y / cell).ceil() as usize + 1];
        let lo = b.lo.truncate();
        let z = (0..n[0] * n[1]).map(|i| if within(b, lo + DVec2::new((i % n[0]) as f64, (i / n[0]) as f64) * cell) { b.hi.z as f32 } else { NONE }).collect();
        Left::Mill { lo, cell, n, z, bottom: b.lo.z as f32 }
    }

    /// Take away what a tool goes through. How deep a rapid went into it.
    pub fn cut(&mut self, a: DVec3, b: DVec3, c: &Cutter, lathe: Option<(ToolKind, f64)>) -> f64 {
        let mut hit = 0f64;
        match self {
            Left::Mill { lo, cell, n, z, .. } => {
                let (low, high) = (a.min(b) - c.r, a.max(b) + c.r);
                let at = |v: f64, lo: f64, n: usize| ((v - lo) / *cell).clamp(0.0, n as f64) as usize;
                let (x0, x1) = (at(low.x, lo.x, n[0]), (at(high.x, lo.x, n[0]) + 1).min(n[0]));
                let (y0, y1) = (at(low.y, lo.y, n[1]), (at(high.y, lo.y, n[1]) + 1).min(n[1]));
                let (p, d) = (a.truncate(), (b - a).truncate());
                let l2 = d.length_squared();
                let level = (a.z - b.z).abs() < 1e-9;
                let r2 = c.r * c.r;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let h = &mut z[y * n[0] + x];
                        if *h == NONE {
                            continue;
                        }
                        let q = *lo + DVec2::new(x as f64, y as f64) * *cell - p;
                        let t = if l2 < 1e-18 { 1.0 } else { (q.dot(d) / l2).clamp(0.0, 1.0) };
                        let e = (q - d * t).length_squared();
                        if e > r2 {
                            continue;
                        }
                        let v = if level { a.z + c.up(e.sqrt()) } else if l2 < 1e-18 { a.z.min(b.z) + c.up(e.sqrt()) } else {
                            // As low as it was while over it.
                            let w = ((r2 - e) / l2).sqrt();
                            let end = if b.z < a.z { (t + w).min(1.0) } else { (t - w).max(0.0) };
                            [t, end, (t + end) / 2.0].iter().map(|t| a.z + (b.z - a.z) * t + c.up((q - d * *t).length().min(c.r))).fold(f64::MAX, f64::min)
                        } as f32;
                        if v < *h {
                            hit = hit.max((*h - v) as f64);
                            *h = v;
                        }
                    }
                }
            }
            Left::Bar { lo, cell, out, inn } => {
                let (kind, nose) = lathe.unwrap_or((ToolKind::Turning, 0.0));
                let long = a.distance(b);
                let k = ((long / *cell).ceil() as usize).clamp(1, 20_000);
                let count = out.len();
                for i in 0..=k {
                    let p = a.lerp(b, i as f64 / k as f64);
                    let (wide, back) = match kind { ToolKind::Grooving => (c.r * 2.0, 0.0), _ if kind.lathe() => (nose * 2.0, 0.0), _ => (0.0, 0.0) };
                    let span = |lo_z: f64, hi_z: f64| { let f = |z: f64| ((z - *lo) / *cell).round().max(0.0) as usize; (f(lo_z).min(count), (f(hi_z) + 1).min(count)) };
                    if !kind.lathe() {
                        // A drill along the axis.
                        let (s, e) = span(p.z, *lo + *cell * count as f64);
                        for j in s..e {
                            let up = *lo + j as f64 * *cell - p.z;
                            // (As wide as its point is there.)
                            let r = (0..=20).map(|m| c.r * m as f64 / 20.0).filter(|r| c.up(*r) <= up + 1e-9).fold(0.0, f64::max) as f32;
                            if r > inn[j] {
                                if inn[j] < out[j] { hit = hit.max((r - inn[j]) as f64) }
                                inn[j] = r;
                            }
                        }
                        continue;
                    }
                    let (s, e) = span(p.z - back, p.z + wide);
                    for j in s..e {
                        let zj = *lo + j as f64 * *cell;
                        // How far its round nose stands back here.
                        let up = if kind == ToolKind::Grooving || nose <= 0.0 { 0.0 } else { let d = (zj - p.z - nose).abs().min(nose); nose - (nose * nose - d * d).sqrt() };
                        if kind == ToolKind::Boring {
                            let v = (p.x - up) as f32;
                            if v > inn[j] {
                                if inn[j] < out[j] { hit = hit.max((v.min(out[j]) - inn[j]) as f64) }
                                inn[j] = v;
                            }
                        } else {
                            let v = (p.x + up).max(0.0) as f32;
                            if v < out[j] {
                                if out[j] > inn[j] { hit = hit.max((out[j] - v.max(inn[j])) as f64) }
                                out[j] = v;
                            }
                        }
                    }
                }
            }
        }
        hit
    }

    /// The highest under a disc.
    fn high(&self, p: DVec2, r: f64) -> f64 {
        let Left::Mill { lo, cell, n, z, .. } = self else { return f64::MIN };
        let a = ((p - r - *lo) / *cell).ceil().max(DVec2::ZERO);
        let b = ((p + r - *lo) / *cell).floor();
        if b.x < 0.0 || b.y < 0.0 {
            return f64::MIN;
        }
        let mut most = NONE;
        for y in a.y as usize..=(b.y as usize).min(n[1] - 1) {
            for x in a.x as usize..=(b.x as usize).min(n[0] - 1) {
                let q = *lo + DVec2::new(x as f64, y as f64) * *cell;
                if q.distance_squared(p) <= r * r {
                    most = most.max(z[y * n[0] + x]);
                }
            }
        }
        most as f64
    }

    /// As a skin of triangles in the setup's space, with how much stands over
    /// the part at each corner (less than 0: cut into it).
    pub fn skin(&self, over: Option<&[f32]>) -> Skin {
        let mut s = Skin::default();
        match self {
            Left::Mill { lo, cell, n, z, bottom } => {
                let gone = |i: usize| z[i] <= *bottom + 1e-4;
                let mut id = vec![u32::MAX; z.len()];
                let at = |i: usize, h: f32| DVec3::new(lo.x + (i % n[0]) as f64 * cell, lo.y + (i / n[0]) as f64 * cell, h as f64);
                let mut quad = |s: &mut Skin, c: [usize; 4]| {
                    let v = c.map(|i| {
                        if id[i] == u32::MAX {
                            id[i] = s.points.len() as u32;
                            s.points.push(at(i, z[i].max(*bottom)));
                            s.over.push(over.map_or(0.0, |o| o[i]));
                        }
                        id[i]
                    });
                    s.tris.extend([[v[0], v[1], v[2]], [v[0], v[2], v[3]]]);
                };
                let there = |x: usize, y: usize| {
                    let c = [y * n[0] + x, y * n[0] + x + 1, (y + 1) * n[0] + x + 1, (y + 1) * n[0] + x];
                    c.iter().filter(|i| !gone(**i)).count() >= 2 && c.iter().all(|i| z[*i] != NONE)
                };
                for y in 0..n[1] - 1 {
                    for x in 0..n[0] - 1 {
                        if !there(x, y) {
                            continue;
                        }
                        quad(&mut s, [y * n[0] + x, y * n[0] + x + 1, (y + 1) * n[0] + x + 1, (y + 1) * n[0] + x]);
                        // Its outside walls, down to the bottom.
                        let i = y * n[0] + x;
                        for (open, a, b) in [(y == 0 || !there(x, y - 1), i, i + 1), (x + 2 >= n[0] || !there(x + 1, y), i + 1, i + 1 + n[0]), (y + 2 >= n[1] || !there(x, y + 1), i + 1 + n[0], i + n[0]), (x == 0 || !there(x - 1, y), i + n[0], i)] {
                            if open {
                                let k = s.points.len() as u32;
                                s.points.extend([at(a, *bottom), at(b, *bottom), at(b, z[b].max(*bottom)), at(a, z[a].max(*bottom))]);
                                s.over.extend([0.0; 4]);
                                s.tris.extend([[k, k + 1, k + 2], [k, k + 2, k + 3]]);
                            }
                        }
                        let k = s.points.len() as u32;
                        let c = [i, i + n[0], i + n[0] + 1, i + 1];
                        s.points.extend(c.map(|i| at(i, *bottom)));
                        s.over.extend([0.0; 4]);
                        s.tris.extend([[k, k + 1, k + 2], [k, k + 2, k + 3]]);
                    }
                }
            }
            Left::Bar { lo, cell, out, inn } => {
                let turns = 72usize;
                // Only where it changes.
                let mut keep: Vec<usize> = vec![];
                for i in 0..out.len() {
                    let same = i > 0 && i + 1 < out.len() && [&out, &inn].iter().all(|v| (v[i - 1] - v[i]).abs() < 1e-3 && (v[i + 1] - v[i]).abs() < 1e-3);
                    if !same || i % 100 == 0 {
                        keep.push(i);
                    }
                }
                let ring = |s: &mut Skin, r: f32, z: f64, o: f32| {
                    let k = s.points.len() as u32;
                    s.points.extend((0..turns).map(|t| { let a = t as f64 / turns as f64 * std::f64::consts::TAU; DVec3::new(r as f64 * a.cos(), r as f64 * a.sin(), z) }));
                    s.over.extend(vec![o; turns]);
                    k
                };
                let band = |s: &mut Skin, a: u32, b: u32, flip: bool| for t in 0..turns as u32 {
                    let u = (t + 1) % turns as u32;
                    let q = [a + t, a + u, b + u, b + t];
                    s.tris.extend(if flip { [[q[0], q[2], q[1]], [q[0], q[3], q[2]]] } else { [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] });
                };
                for w in keep.windows(2) {
                    let solid = |i: usize| out[i] > inn[i] + 1e-4;
                    if !solid(w[0]) || !solid(w[1]) {
                        continue;
                    }
                    let z = w.iter().map(|i| lo + *i as f64 * cell).collect::<Vec<_>>();
                    let o = |i: usize| over.map_or(0.0, |v| v[i]);
                    let (a, b) = (ring(&mut s, out[w[0]], z[0], o(w[0])), ring(&mut s, out[w[1]], z[1], o(w[1])));
                    band(&mut s, a, b, false);
                    let (c, d) = (ring(&mut s, inn[w[0]], z[0], 0.0), ring(&mut s, inn[w[1]], z[1], 0.0));
                    band(&mut s, c, d, true);
                    let end = |i: usize| i == 0 || i + 1 >= out.len();
                    if end(w[0]) || !solid(w[0] - 1) { band(&mut s, c, a, false) }
                    if end(w[1]) || !solid(w[1] + 1) { band(&mut s, d, b, true) }
                }
            }
        }
        s
    }

    /// How much stands over the part, by cell.
    pub fn over(&self, part: &Shape) -> Vec<f32> {
        match self {
            Left::Mill { lo, cell, n, z, bottom } => many(n[1], |y| (0..n[0]).map(|x| {
                let h = z[y * n[0] + x];
                let top = part.top(*lo + DVec2::new(x as f64, y as f64) * *cell).map_or(*bottom, |t| t as f32);
                if h == NONE { 0.0 } else { h.max(*bottom) - top.max(*bottom) }
            }).collect::<Vec<f32>>()).concat(),
            Left::Bar { lo, cell, out, .. } => {
                let line = crate::lathe::profile(part);
                (0..out.len()).map(|i| {
                    let z = lo + i as f64 * cell;
                    line.windows(2).find(|w| w[0].0 >= z && w[1].0 <= z && w[0].0 > w[1].0).map_or(0.0, |w| {
                        let t = (w[0].0 - z) / (w[0].0 - w[1].0);
                        out[i] - (w[0].1 + (w[1].1 - w[0].1) * t) as f32
                    })
                }).collect()
            }
        }
    }
}

/// What a tool on a lathe meets of the chuck and the tailstock.
fn jaws<'a>(job: &'a Job, kind: ToolKind, b: &Bit) -> Option<&'a str> {
    let r = job.block.bar.map_or(job.block.hi.x, |b| b.1);
    let inside = !kind.lathe() || kind == ToolKind::Boring;
    let (near, back) = (b.from.x.min(b.to.x), b.from.z.min(b.to.z));
    job.holds.iter().find(|h| {
        if h.lo >= job.block.hi.z - 1e-6 {
            // The center: nothing gets to the middle of the free end.
            let far = b.from.z.max(b.to.z);
            let wide = h.ring.iter().map(|p| p.length()).fold(0.0, f64::max);
            return far > h.lo + 0.01 && { let z = far.min(h.hi); let w = wide * (h.low + (1.0 - h.low) * (z - h.lo) / (h.hi - h.lo)); near < w - 0.01 };
        }
        // (A drill goes through the hollow chuck; behind the jaws there is
        // nothing to turn.)
        let out = h.ring.iter().map(|p| p.length()).fold(r, f64::max);
        !inside && back < h.hi - 0.01 && near < out
    }).map(|h| h.name.as_str())
}

fn within(b: &Block, p: DVec2) -> bool {
    b.has(p - (p - (b.lo + b.hi).truncate() / 2.0) * 1e-9)
}

#[derive(Clone, Debug, Default)]
pub struct Skin {
    pub points: Vec<DVec3>,
    pub tris: Vec<[u32; 3]>,
    pub over: Vec<f32>,
}

/// Something that goes wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// Which of the paths.
    pub path: usize,
    pub at: DVec3,
    pub text: String,
    /// It must not be cut like this; else it is only to be known.
    pub bad: bool,
}

#[derive(Clone)]
pub struct Trial {
    pub bits: Vec<Bit>,
    pub minutes: Vec<f64>,
    pub problems: Vec<Problem>,
    pub left: Left,
    /// The stock now and then on the way: after so many of the pieces.
    pub marks: Vec<(usize, Left)>,
}

fn cutter(job: &Job, p: &Path) -> (Cutter, Option<(ToolKind, f64)>) {
    let t = job.cam.tool(p.tool).cloned().unwrap_or_default();
    (Cutter::of(&t), Some((t.kind, t.corner)))
}

/// The stock after so many of the pieces, going on from where it was.
pub fn advance(job: &Job, paths: &[Path], bits: &[Bit], left: &mut Left, from: usize, to: usize) {
    let c: Vec<_> = paths.iter().map(|p| cutter(job, p)).collect();
    for b in &bits[from.min(bits.len())..to.min(bits.len())] {
        let (c, l) = &c[b.path as usize];
        left.cut(b.from, b.to, c, *l);
    }
}

/// The first part (0 to 1) of one more piece.
pub fn begin(job: &Job, paths: &[Path], b: &Bit, left: &mut Left, part: f64) {
    let (c, l) = cutter(job, &paths[b.path as usize]);
    left.cut(b.from, b.from.lerp(b.to, part.clamp(0.0, 1.0)), &c, l);
}

/// Straight ways down are divided where the stock begins, which is only known
/// here: above it in a hurry, from there on at the feed.
fn down(job: &Job, paths: &mut [Path], mut left: Left, tell: crate::Tell) -> Option<()> {
    use crate::path::{Move, Step};
    let all = bits(paths);
    let Left::Mill { cell, .. } = left else { return Some(()) };
    let c: Vec<_> = paths.iter().map(|p| cutter(job, p)).collect();
    let mut at: Vec<Vec<(u32, f64)>> = vec![vec![]; paths.len()];
    for (i, b) in all.iter().enumerate() {
        if i % 512 == 0 && tell(i as f64 / all.len() as f64) {
            return None;
        }
        let k = b.path as usize;
        let falls = b.from.z - b.to.z > 0.6 && b.from.truncate().distance(b.to.truncate()) < 1e-6;
        if falls && matches!(paths[k].steps[b.step as usize], Step::Go(_)) && matches!(b.why, For::Rapid | For::Plunge) {
            let h = left.high(b.from.truncate(), c[k].0.r + cell).max(job.block.lo.z);
            let z = (h + 0.5).min(b.from.z);
            // (One that has it right already stays as it is.)
            if b.why == For::Rapid && h > b.to.z + 0.02 || b.why == For::Plunge && b.from.z > h.max(b.to.z) + 1.5 {
                at[k].push((b.step, z.max(b.to.z + 0.5)));
            }
        }
        left.cut(b.from, b.to, &c[k].0, c[k].1);
    }
    for (p, at) in paths.iter_mut().zip(at) {
        let plunge = p.steps.iter().filter_map(|s| match s { Step::Go(m) if m.why == For::Plunge => Some(m.feed), _ => None }).next();
        for (k, z) in at.into_iter().rev() {
            let Step::Go(m) = p.steps[k as usize] else { continue };
            let feed = if m.feed > 0.0 { m.feed } else { plunge.unwrap_or_else(|| job.cam.tool(p.tool).map_or(100.0, |t| t.plunge)) };
            p.steps[k as usize] = Step::Go(Move { why: For::Plunge, feed, ..m });
            p.steps.insert(k as usize, Step::Go(Move { to: m.to.truncate().extend(z), how: How::Line, why: For::Rapid, feed: 0.0 }));
        }
    }
    Some(())
}

/// Try the paths out. What they do on their straight ways down may be put
/// right first; all else is only told.
pub fn run(job: &Job, paths: &mut [Path], fine: usize, tell: crate::Tell) -> Option<Trial> {
    let begun = Left::new(job, fine);
    down(job, paths, begun.clone(), &|f| tell(0.3 * f))?;
    let tell = &|f: f64| tell(0.3 + 0.7 * f);
    let paths = &*paths;
    let bits = bits(paths);
    let lathe = job.cam.setups[job.setup].kind == SetupKind::Lathe;
    let mut left = begun;
    let cell = match &left { Left::Mill { cell, .. } | Left::Bar { cell, .. } => *cell };
    let mut found: Vec<Problem> = vec![];
    // One of each kind for a path is enough.
    let add = |path: usize, at: DVec3, text: String, bad: bool, found: &mut Vec<Problem>| {
        let kind = |t: &str| t.split(',').next().unwrap_or("").to_string();
        if !found.iter().any(|p| p.path == path && kind(&p.text) == kind(&text)) {
            found.push(Problem { path, at, text, bad });
        }
    };
    let c: Vec<_> = paths.iter().map(|p| cutter(job, p)).collect();
    let mut marks = vec![(0, left.clone())];
    let apart = (bits.len() / 12).max(200);
    let stems: Vec<_> = paths.iter().map(|p| crate::hold::Stem::of(&job.cam.tool(p.tool).cloned().unwrap_or_default())).collect();
    let highest = job.holds.iter().map(|h| h.hi).fold(f64::MIN, f64::max);
    let mut cuts = vec![0f64; paths.len()];
    for (i, b) in bits.iter().enumerate() {
        if i > 0 && i % apart == 0 {
            marks.push((i, left.clone()));
        }
        if i % 512 == 0 && tell(0.6 * i as f64 / bits.len() as f64) {
            return None;
        }
        let k = b.path as usize;
        let t = job.cam.tool(paths[k].tool)?;
        let (cut, l) = &c[k];
        let hit = left.cut(b.from, b.to, cut, *l);
        cuts[k] = cuts[k].max(hit);
        // Against what holds it.
        if !lathe && b.from.z.min(b.to.z) < highest {
            let m = (b.from.distance(b.to) / 0.5).ceil().max(1.0) as usize;
            if let Some((p, (s, what))) = (0..=m).map(|j| b.from.lerp(b.to, j as f64 / m as f64)).find_map(|p| Some((p, stems[k].hits(&job.holds, p, -0.01)?))) {
                add(k, p, if what == "tool" { format!("Tool {} runs into {}.", t.number, s.name) } else { format!("The {what} of tool {} runs into {}.", t.number, s.name) }, true, &mut found);
            }
        }
        if lathe && let Some(s) = jaws(job, t.kind, b) {
            add(k, b.to, format!("The tool runs into {s}."), true, &mut found);
        }
        if b.why == For::Rapid && hit > 0.05 {
            add(k, b.to, format!("A rapid goes through material, {} mm deep.{}", n((hit * 100.0).round() / 100.0), if lathe { "" } else { " Clear it away first, or give the setup more height." }), true, &mut found);
        }
        if !lathe && !matches!(paths[k].kind, OpKind::ThreadMill) {
            // Its shank, where that is thicker, and its holder.
            for (r, up, what) in [(t.shank / 2.0, t.flute, "shank"), (t.holder / 2.0, t.length, "holder")] {
                if what == "shank" && t.shank <= t.diameter + 1e-6 || b.to.z.min(b.from.z) + up >= job.block.hi.z {
                    continue;
                }
                let k2 = (b.from.distance(b.to) / (r * 0.5).max(1.0)).ceil().max(1.0) as usize;
                for j in 0..=k2 {
                    let p = b.from.lerp(b.to, j as f64 / k2 as f64);
                    let h = left.high(p.truncate(), r - cell);
                    if h > p.z + up + 0.05 {
                        add(k, p, format!("The {what} of tool {} runs into material, {} mm deep. Use a longer tool, or clear more around it.", t.number, n(((h - p.z - up) * 100.0).round() / 100.0)), true, &mut found);
                        break;
                    }
                }
            }
        }
        if b.to.z < job.block.lo.z - 5.0 && !lathe {
            add(k, b.to, format!("It goes under the stock, {} mm deep: put something there that may be cut.", n(job.block.lo.z - b.to.z)), false, &mut found);
        }
    }
    for (k, c) in cuts.iter().enumerate() {
        if *c < 0.005 && !matches!(paths[k].kind, OpKind::ThreadMill | OpKind::TurnThread) {
            add(k, DVec3::ZERO, "It cuts nothing: what it would take is gone already. Suppress it to save the time.".into(), false, &mut found);
        }
    }
    // Against the part, at places close to each other.
    if lathe {
        let over = left.over(&job.part);
        if let Left::Bar { lo, cell, .. } = &left {
            // (Steps are met at one of two cells.)
            let bad = (1..over.len().max(2) - 1).filter(|i| [over[i - 1], over[*i], over[i + 1]].iter().all(|o| *o < -0.03)).min_by(|a, b| over[*a].total_cmp(&over[*b]));
            let threads = paths.iter().any(|p| p.kind == OpKind::TurnThread);
            if let (Some(i), false) = (bad, threads) {
                let z = lo + i as f64 * cell;
                add(paths.len().max(1) - 1, DVec3::new(0.0, 0.0, z), format!("The part is cut into, {} mm deep.", n((-over[i] * 100.0).round() as f64 / 100.0)), true, &mut found);
            }
        }
    } else {
        let hits = many(paths.len(), |k| {
            let p = &paths[k];
            let slack = 0.03 + job.cam.setups[job.setup].ops.get(p.op).map_or(0.01, |o| o.tolerance).clamp(0.0, 0.2);
            let (cut, _) = c[k];
            let more = match p.kind {
                // What these do is meant to go into it.
                OpKind::Engrave | OpKind::VCarve | OpKind::Chamfer => return None,
                OpKind::ThreadMill => slack + 2.0 * job.cam.tool(p.tool).map_or(1.0, |t| t.pitch.max(0.5)),
                OpKind::Drill => {
                    match job.cam.tool(p.tool).map(|t| (t.kind, t.pitch)) {
                        // With a depth of its own it is a countersink.
                        Some((ToolKind::SpotDrill, _)) if job.cam.setups[job.setup].ops.get(p.op).is_some_and(|o| o.depth.is_some()) => return None,
                        Some((ToolKind::Tap, pitch)) => slack + pitch,
                        _ => 0.06,
                    }
                }
                _ => slack,
            };
            if cut.r <= more {
                return None;
            }
            // (Let in a little: a wall beside it is not in it.)
            let cut = cut.within(more);
            let mut worst: Option<(f64, DVec3)> = None;
            let mut last = DVec3::MAX;
            for b in bits.iter().filter(|b| b.path == k as u32) {
                let m = (b.from.distance(b.to) / 0.4).ceil().clamp(1.0, 5000.0) as usize;
                for j in 1..=m {
                    let q = b.from.lerp(b.to, j as f64 / m as f64);
                    if q.distance_squared(last) < 0.04 && j < m {
                        continue;
                    }
                    last = q;
                    if q.z > job.part.hi.z {
                        continue;
                    }
                    if let Some(z) = job.part.drop(q.truncate(), &cut) {
                        let deep = z - q.z;
                        let may = if p.kind == OpKind::Drill { 0.12 } else { slack };
                        if deep > may && worst.is_none_or(|w| deep > w.0) {
                            worst = Some((deep, q));
                        }
                    }
                }
            }
            worst.map(|(d, at)| (k, d, at))
        });
        for (k, d, at) in hits.into_iter().flatten() {
            add(k, at, format!("The tool cuts into the part, {} mm deep.", n((d * 100.0).round() / 100.0)), true, &mut found);
        }
    }
    if tell(1.0) {
        return None;
    }
    let minutes = minutes(job, paths, &bits);
    Some(Trial { bits, minutes, problems: found, left, marks })
}
