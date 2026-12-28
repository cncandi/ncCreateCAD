//! What the paths do to the stock, tried move by move, apart from how they
//! were made: tools that run into the part, rapids and holders through
//! material, and what is left over.

use crate::path::{For, How, Path, bent};
use crate::round::Roll;
use crate::shape::{Cutter, Shape};
use crate::{Block, Job, many, n};
use glam::{DVec2, DVec3};
use mendy_document::cam::{OpKind, SetupKind, ToolKind};

/// One straight piece of all that is done.
#[derive(Clone, Copy, Debug)]
pub struct Bit {
    pub from: DVec3,
    pub to: DVec3,
    /// Which way the tool goes up, at both ends.
    pub up: [DVec3; 2],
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
        let mut up = DVec3::Z;
        let first = p.steps.iter().find_map(|s| match s {
            crate::path::Step::Go(m) => Some(m.to),
            crate::path::Step::Hole(h) => Some(h.at.extend(h.from.max(0.0))),
            crate::path::Step::Wear(_) => None,
        }).unwrap_or_default();
        let mut steps = p.steps.iter().enumerate().flat_map(|(k, s)| std::iter::repeat_n(k as u32, match s { crate::path::Step::Hole(h) => crate::path::drilled(h, 0.0).len(), crate::path::Step::Go(_) => 1, crate::path::Step::Wear(_) => 0 }));
        for (from, m) in p.moves(first) {
            let step = steps.next().unwrap_or(0);
            let from = at.unwrap_or(from);
            let was = up;
            up = if let How::Lean(a) = m.how { a } else { DVec3::Z };
            let ups = [if at.is_none() { up } else { was }, up];
            let mut push = |from: DVec3, to: DVec3| out.push(Bit { from, to, up: ups, why: m.why, feed: m.feed, path: i as u32, step });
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

/// How long a piece of a way truly is.
pub fn long(roll: &Option<Roll>, b: &Bit) -> f64 {
    roll.map_or(b.from.distance(b.to), |r| r.long(b.from, b.to))
}

/// Minutes each path takes.
pub fn minutes(job: &Job, paths: &[Path], bits: &[Bit]) -> Vec<f64> {
    let rapid = job.cam.machine.rapid.max(1.0);
    let mut v = vec![0.0; paths.len()];
    for b in bits {
        v[b.path as usize] += long(&job.roll, b) / if b.why == For::Rapid || b.feed <= 0.0 { rapid } else { b.feed.min(job.cam.machine.max_feed.max(1.0)) };
    }
    for (p, v) in paths.iter().zip(&mut v) {
        *v += p.steps.iter().map(|s| if let crate::path::Step::Hole(h) = s { h.dwell / 60.0 } else { 0.0 }).sum::<f64>();
    }
    v
}

/// The stock as heights over a grid; or as radii along a bar.
#[derive(Clone)]
pub enum Left {
    Mill {
        lo: DVec2,
        cell: f64,
        n: [usize; 2],
        z: Vec<f32>,
        bottom: f32,
        /// It turns about an axis, and is laid out flat.
        roll: Option<Roll>,
    },
    Bar { lo: f64, cell: f64, out: Vec<f32>, inn: Vec<f32> },
}

const NONE: f32 = f32::NEG_INFINITY;

impl Left {
    pub fn new(job: &Job, fine: usize) -> Left {
        let whole = Left::whole(job, fine);
        let Some(before) = &job.before else { return whole };
        // What there is of each column, seen from above; whatever is free
        // under it is taken for full.
        let to = |p: DVec3| before.now.back(p);
        let was = &before.left;
        let to = |p: DVec3| before.was.to(to(p));
        match whole {
            Left::Mill { lo, cell, n, mut z, bottom, roll } => {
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
                Left::Mill { lo, cell, n, z, bottom, roll }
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
            Left::Mill { lo, cell, n, z, bottom, .. } => {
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
            Left::Bar { lo, cell, out, inn } => *lo + *cell * (0..out.len()).rev().find(|i| out[*i] > inn[*i] + 1e-3).map_or(0, |i| i + 1) as f64,
        }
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
        Left::Mill { lo, cell, n, z, bottom: b.lo.z as f32, roll: job.roll }
    }

    /// Take away what a tool goes through on a piece of its way.
    pub fn take(&mut self, b: &Bit, c: &Cutter, lathe: Option<(ToolKind, f64)>) -> f64 {
        let round = matches!(self, Left::Mill { roll: Some(_), .. });
        if round || b.up != [DVec3::Z; 2] { self.swung(b, c) } else { self.cut(b.from, b.to, c, lathe) }
    }

    /// By a tool that leans, or over a part that turns: what stands under it,
    /// seen along each column, is gone up to its top. What it cuts from beneath
    /// something else is not shown.
    fn swung(&mut self, b: &Bit, c: &Cutter) -> f64 {
        let Left::Mill { lo, cell, n, z, bottom, roll } = self else { return 0.0 };
        let (lo, cell, n, bottom, roll) = (*lo, *cell, *n, *bottom, *roll);
        let highest = z.iter().step_by((z.len() / 4000).max(1)).copied().fold(bottom, f32::max) as f64 + 2.0;
        let way = roll.map_or(b.from.distance(b.to), |r| r.long(b.from, b.to));
        let turn = b.up[0].angle_between(b.up[1]) * 30.0;
        let m = ((way.max(turn) / (cell * 0.6).max(c.r * 0.1)).ceil() as usize).clamp(1, 100_000);
        // At each place its end, the way it leans, and the columns it may be in.
        let at = |v: f64, lo: f64| ((v - lo) / cell).ceil().max(0.0) as usize;
        let end = |v: f64, lo: f64, n: usize| (((v - lo) / cell).floor() + 1.0).clamp(0.0, n as f64) as usize;
        let mut places: Vec<(DVec3, DVec3, [usize; 4])> = vec![];
        // (Where it begins the piece before it ended.)
        for i in (b.step > 0) as usize..=m {
            let t = i as f64 / m as f64;
            let p = b.from.lerp(b.to, t);
            if p.z > highest {
                continue;
            }
            // (About its end, and along it to the top.)
            let (tip, up, low, high);
            match roll {
                Some(r) => {
                    (tip, up) = (r.back(p), r.up(p.y));
                    let h = p.z + r.zero;
                    // As far round as its end still reaches material: past that
                    // it is beside the tool, or above all that is left.
                    let a = if h > 1e-3 { (c.r / h).atan().min((h / (highest + r.zero)).clamp(-1.0, 1.0).acos()) } else { std::f64::consts::PI } * r.r + cell;
                    (low, high) = (p.truncate() - DVec2::new(c.r, a), p.truncate() + DVec2::new(c.r, a));
                }
                None => {
                    (tip, up) = (p, b.up[0].lerp(b.up[1], t).normalize_or(DVec3::Z));
                    let far = up.truncate() / up.z.max(0.02) * (highest - p.z).max(0.0);
                    let e = p.truncate() + far;
                    let more = DVec2::splat(c.r);
                    (low, high) = (p.truncate().min(e) - more, p.truncate().max(e) + more);
                }
            }
            let turns = roll.map_or(0, |_| 1i32);
            for k in -turns..=turns {
                let by = DVec2::Y * k as f64 * roll.map_or(0.0, |r| r.turn());
                let (low, high) = (low + by, high + by);
                let r = [at(low.x, lo.x), end(high.x, lo.x, n[0]), at(low.y, lo.y), end(high.y, lo.y, n[1])];
                if r[0] < r[1] && r[2] < r[3] {
                    places.push((tip, up, r));
                }
            }
        }
        let zero = roll.map_or(0.0, |r| r.zero);
        // Row by row, each on its own.
        let row = |(y, z): (usize, &mut [f32])| -> f64 {
            let yy = lo.y + y as f64 * cell;
            let d = roll.map_or(DVec3::Z, |r| r.up(yy));
            let mut hit = 0f64;
            for (tip, up, r) in places.iter().filter(|p| (p.2[2]..p.2[3]).contains(&y)) {
                for (x, h) in z.iter_mut().enumerate().take(r[1]).skip(r[0]) {
                    if *h == NONE || *h <= bottom {
                        continue;
                    }
                    let xx = lo.x + x as f64 * cell;
                    let o = if roll.is_some() { DVec3::X * xx } else { DVec3::new(xx, yy, 0.0) };
                    let Some((from, to)) = crate::tilt::span(c, *tip, *up, o, d) else { continue };
                    let (from, to) = (from - zero, to - zero);
                    let now = *h as f64;
                    if from < now && now <= to + 0.02 && to > bottom as f64 {
                        hit = hit.max(now - from);
                        *h = (from as f32).max(bottom);
                    }
                }
            }
            hit
        };
        let (y0, y1) = places.iter().fold((usize::MAX, 0), |s, p| (s.0.min(p.2[2]), s.1.max(p.2[3])));
        if y0 >= y1 {
            return 0.0;
        }
        let z = &mut z[y0 * n[0]..y1 * n[0]];
        #[cfg(not(target_arch = "wasm32"))]
        if places.iter().map(|p| (p.2[1] - p.2[0]) * (p.2[3] - p.2[2])).sum::<usize>() > 4000 {
            use rayon::prelude::*;
            return z.par_chunks_mut(n[0]).enumerate().with_min_len(4).map(|(y, z)| row((y + y0, z))).reduce(|| 0.0, f64::max);
        }
        z.chunks_mut(n[0]).enumerate().map(|(y, z)| row((y + y0, z))).fold(0.0, f64::max)
    }

    /// Is there material at a place, given as the part truly stands?
    fn stands_at(&self, p: DVec3) -> Option<f64> {
        let Left::Mill { lo, cell, n, z, bottom, roll } = self else { return None };
        let p = roll.map_or(p, |r| r.to(p));
        let q = ((p.truncate() - *lo) / *cell).round();
        if q.x < 0.0 || q.y < 0.0 || q.x as usize >= n[0] || q.y as usize >= n[1] {
            return None;
        }
        let h = z[q.y as usize * n[0] + q.x as usize];
        (h > *bottom && h as f64 > p.z + 0.05).then_some(h as f64 - p.z)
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
                        // The lowest is within for a round end.
                        let v = if !level && l2 >= 1e-18 && !c.is_flat() {
                            let along = q.dot(d) / l2;
                            let w = ((r2 - (q - d * along).length_squared()).max(0.0) / l2).sqrt();
                            let (mut s0, mut s1) = ((along - w).max(0.0), (along + w).min(1.0));
                            let h = |t: f64| a.z + (b.z - a.z) * t + c.up((q - d * t).length().min(c.r));
                            let (h0, h1) = (h(s0), h(s1));
                            for _ in 0..14 {
                                let (u, v) = (s0 + (s1 - s0) * 0.382, s0 + (s1 - s0) * 0.618);
                                if h(u) < h(v) { s1 = v } else { s0 = u }
                            }
                            h((s0 + s1) / 2.0).min(h0).min(h1)
                        } else if level { a.z + c.up(e.sqrt()) } else if l2 < 1e-18 { a.z.min(b.z) + c.up(e.sqrt()) } else {
                            // As low as it was while over it.
                            let along = q.dot(d) / l2;
                            let w = ((r2 - (q - d * along).length_squared()).max(0.0) / l2).sqrt();
                            let end = if b.z < a.z { (along + w).clamp(0.0, 1.0) } else { (along - w).clamp(0.0, 1.0) };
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

    pub fn cell(&self) -> f64 {
        match self { Left::Mill { cell, .. } | Left::Bar { cell, .. } => *cell }
    }

    /// Of a bar: the furthest from the chuck, over a height, that it is still
    /// thicker than that.
    pub fn thicker(&self, r: f64, over: f64) -> Option<f64> {
        let Left::Bar { lo, cell, out, inn } = self else { return None };
        (0..out.len()).rev().map(|i| (i, lo + (i as f64 + 0.5) * cell)).take_while(|x| x.1 > over).find(|x| out[x.0] > inn[x.0] && out[x.0] as f64 > r).map(|x| x.1)
    }

    /// Is its hole narrower than that somewhere over a height?
    pub fn closer(&self, r: f64, over: f64) -> bool {
        let Left::Bar { lo, cell, out, inn } = self else { return false };
        (0..out.len()).rev().take_while(|i| lo + (*i as f64 + 0.5) * cell > over).any(|i| out[i] > inn[i] && (inn[i] as f64) < r)
    }

    /// How much of its length stands further than that over a line (z, r) that
    /// goes toward the chuck.
    pub fn over_line(&self, line: &[DVec2], most: f64) -> f64 {
        let Left::Bar { lo, cell, out, inn } = self else { return 0.0 };
        let (mut all, mut some) = (0.0, 0.0);
        for i in 0..out.len() {
            let z = lo + (i as f64 + 0.5) * cell;
            if let Some(w) = line.windows(2).find(|w| w[0].x >= z && w[1].x <= z && w[0].x > w[1].x) {
                all += 1.0;
                let r = w[0].y + (w[1].y - w[0].y) * (w[0].x - z) / (w[0].x - w[1].x);
                some += f64::from(out[i] > inn[i] && out[i] as f64 > r + most);
            }
        }
        if all > 0.0 { some / all } else { 0.0 }
    }

    /// Where it is higher than that, of an area: the cells whose middles are
    /// in it.
    pub fn within(&self, a: &crate::area::Area, than: f64) -> crate::area::Area {
        let Left::Mill { lo, cell, n, z, .. } = self else { return Default::default() };
        let Some((from, to)) = a.bounds() else { return Default::default() };
        let loops: Vec<Vec<DVec2>> = a.loops().collect();
        let row = |y: f64| (((y - lo.y) / cell).max(0.0) as usize).min(n[1]);
        // The edges by the rows they cross.
        let (y0, y1) = (row(from.y), (row(to.y) + 2).min(n[1]));
        let mut cross: Vec<Vec<f64>> = vec![vec![]; y1.saturating_sub(y0)];
        for l in &loops {
            for i in 0..l.len() {
                let (p, q) = (l[i], l[(i + 1) % l.len()]);
                for y in row(p.y.min(q.y)).max(y0)..(row(p.y.max(q.y)) + 2).min(y1) {
                    let h = lo.y + y as f64 * cell + 1.7e-9;
                    if (p.y > h) != (q.y > h) {
                        cross[y - y0].push(p.x + (h - p.y) / (q.y - p.y) * (q.x - p.x));
                    }
                }
            }
        }
        let mut out = vec![];
        for (k, mut x) in cross.into_iter().enumerate() {
            let y = y0 + k;
            x.sort_by(f64::total_cmp);
            for s in x.chunks_exact(2) {
                let (mut i, end) = ((((s[0] - lo.x) / cell).ceil().max(0.0) as usize), ((s[1] - lo.x) / cell).floor());
                if end < 0.0 {
                    continue;
                }
                let end = (end as usize + 1).min(n[0]);
                while i < end {
                    let from = i;
                    while i < end && z[y * n[0] + i] as f64 > than {
                        i += 1;
                    }
                    if i > from {
                        let (a, b) = (*lo + (DVec2::new(from as f64, y as f64) - 0.5) * *cell, *lo + (DVec2::new(i as f64, y as f64) + DVec2::new(-0.5, 0.5)) * *cell);
                        out.push(vec![a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)]);
                    }
                    i += 1;
                }
            }
        }
        if out.is_empty() { Default::default() } else { crate::area::Area::joined(&out).grow(*cell * 0.05) }
    }

    /// The highest within reach of an area.
    pub fn over_area(&self, a: &crate::area::Area, r: f64) -> f64 {
        let Left::Mill { lo, cell, n, z, bottom, .. } = self else { return f64::MIN };
        let rim = a.grow(r).rim();
        many(n[1], |y| (0..n[0]).filter(|x| rim.has(*lo + DVec2::new(*x as f64, y as f64) * *cell)).map(|x| z[y * n[0] + x]).fold(*bottom, f32::max)).into_iter().fold(*bottom, f32::max) as f64
    }

    /// The highest under a disc.
    pub(crate) fn high(&self, p: DVec2, r: f64) -> f64 {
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
            Left::Mill { lo, cell, n, z, bottom, .. } => {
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
            Left::Mill { lo, cell, n, z, bottom, .. } => many(n[1], |y| (0..n[0]).map(|x| {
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
        left.take(b, c, *l);
    }
}

/// The first part (0 to 1) of one more piece.
pub fn begin(job: &Job, paths: &[Path], b: &Bit, left: &mut Left, part: f64) {
    let (c, l) = cutter(job, &paths[b.path as usize]);
    let part = part.clamp(0.0, 1.0);
    left.take(&Bit { to: b.from.lerp(b.to, part), up: [b.up[0], b.up[0].lerp(b.up[1], part).normalize_or(DVec3::Z)], ..*b }, &c, l);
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
        let falls = b.up == [DVec3::Z; 2] && b.from.z - b.to.z > 0.6 && b.from.truncate().distance(b.to.truncate()) < 1e-6;
        if falls && matches!(paths[k].steps[b.step as usize], Step::Go(_)) && matches!(b.why, For::Rapid | For::Plunge) {
            let h = left.high(b.from.truncate(), c[k].0.r + cell).max(job.block.lo.z);
            let z = (h + 0.5).min(b.from.z);
            // (One that has it right already stays as it is.)
            if b.why == For::Rapid && h > b.to.z + 0.02 || b.why == For::Plunge && b.from.z > h.max(b.to.z) + 1.5 {
                at[k].push((b.step, z.max(b.to.z + 0.5)));
            }
        }
        left.take(b, &c[k].0, c[k].1);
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

/// How deep a tool goes into the part where it leans or the part turns, held
/// against points of its skin.
fn truly(job: &Job, p: &Path, bits: &[Bit], k: usize, cut: &Cutter, slack: f64) -> Option<(usize, f64, DVec3)> {
    let cloud = job.cloud();
    let t = job.cam.tool(p.tool)?;
    let mine: Vec<&Bit> = bits.iter().filter(|b| b.path == k as u32).collect();
    let slack = slack.max(if p.kind == OpKind::Drill { 0.12 } else { 0.0 }) + 0.02;
    let found = many(mine.len(), |i| {
        let b = mine[i];
        let m = (long(&job.roll, b) / 0.5).ceil().clamp(1.0, 5000.0) as usize;
        let mut worst: Option<(f64, DVec3)> = None;
        for j in 1..=m {
            let s = j as f64 / m as f64;
            let q = b.from.lerp(b.to, s);
            let (tip, up) = job.roll.map_or((q, b.up[0].lerp(b.up[1], s).normalize_or(DVec3::Z)), |r| (r.back(q), r.up(q.y)));
            let long = t.flute.max(1.0);
            let deep = cloud.deep(cut, tip, up, long);
            let deep = if deep > slack { deep } else { cloud.stem(t, tip, up, -slack).map_or(0.0, |s| s.1) };
            if deep > 0.0 && worst.is_none_or(|w| deep > w.0) {
                worst = Some((deep, q));
            }
        }
        worst
    });
    found.into_iter().flatten().max_by(|a, b| a.0.total_cmp(&b.0)).map(|(d, at)| (k, d, at))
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
    let mut last_ring = None;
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
        let hit = left.take(b, cut, *l);
        let swings = job.roll.is_some() || b.up != [DVec3::Z; 2];
        cuts[k] = cuts[k].max(hit);
        // Against what holds it.
        if b.up != [DVec3::Z; 2] && !job.holds.is_empty() {
            let m = (b.from.distance(b.to) / 1.0).ceil().max(1.0) as usize;
            if let Some((p, (s, what))) = (0..=m).map(|j| j as f64 / m as f64).find_map(|t| { let p = b.from.lerp(b.to, t); Some((p, stems[k].leaning(&job.holds, p, b.up[0].lerp(b.up[1], t).normalize_or(DVec3::Z))?)) }) {
                add(k, p, format!("The {what} of tool {} runs into {} as it leans.", t.number, s.name), true, &mut found);
            }
        } else if !lathe && b.from.z.min(b.to.z) < highest {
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
        if swings {
            // Its shank and holder, at places about them.
            if last_ring.is_none_or(|p: DVec3| p.distance_squared(b.to) > 0.25) {
                last_ring = Some(b.to);
                let (tip, up) = job.roll.map_or((b.to, b.up[1]), |r| (r.back(b.to), r.up(b.to.y)));
                if let Some((deep, what)) = crate::tilt::ring(t, tip, up).into_iter().find_map(|(p, what)| Some((left.stands_at(p)?, what))) {
                    add(k, b.to, format!("The {what} of tool {} runs into material, {} mm deep. Use a longer tool, or clear more around it.", t.number, n((deep * 100.0).round() / 100.0)), true, &mut found);
                }
            }
        } else if !lathe && !matches!(paths[k].kind, OpKind::ThreadMill) {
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
                OpKind::Engrave | OpKind::VCarve | OpKind::Chamfer | OpKind::Project => return None,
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
            if job.roll.is_some() || p.leans() {
                return truly(job, p, &bits, k, &c[k].0, more.max(slack));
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
