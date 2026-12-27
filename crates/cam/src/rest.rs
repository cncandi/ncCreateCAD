//! What earlier operations left: only that is cut by the next one.
//!
//! Two things are asked. The stock as heights ([`Left`]) knows of all that
//! stands somewhere, but not of skins thinner than its cells. So the ways cut
//! before are kept too ([`Cuts`]), and tell exactly whether a place just
//! inside a wall has been reached.

use crate::Work;
use crate::area::{Area, Rim};
use crate::check::{Bit, Left};
use crate::path::For;
use crate::shape::Cutter;
use glam::DVec2;

/// All that was cut before in this setup, to be asked at single places.
#[derive(Default)]
pub struct Cuts {
    layers: Vec<Layer>,
}

struct Layer {
    cut: Cutter,
    bits: Vec<Bit>,
    lo: DVec2,
    cell: f64,
    n: [usize; 2],
    cells: Vec<Vec<u32>>,
}

impl Cuts {
    pub fn add(&mut self, bits: Vec<Bit>, cut: Cutter) {
        if bits.is_empty() {
            return;
        }
        let (lo, hi) = bits.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), b| (l.min(b.from.min(b.to).truncate()), h.max(b.from.max(b.to).truncate())));
        let (lo, hi) = (lo - cut.r, hi + cut.r);
        let cell = (cut.r * 1.5).max((hi - lo).max_element() / 300.0).max(0.05);
        let n = [((hi.x - lo.x) / cell) as usize + 1, ((hi.y - lo.y) / cell) as usize + 1];
        let mut cells = vec![vec![]; n[0] * n[1]];
        for (i, b) in bits.iter().enumerate() {
            let at = |p: DVec2| { let q = ((p - lo) / cell).max(DVec2::ZERO); [(q.x as usize).min(n[0] - 1), (q.y as usize).min(n[1] - 1)] };
            let (p, q) = (b.from.truncate(), b.to.truncate());
            let (u, v) = (at(p.min(q) - cut.r), at(p.max(q) + cut.r));
            let d = q - p;
            for y in u[1]..=v[1] {
                for x in u[0]..=v[0] {
                    // (A long slanting one is not in all of its box.)
                    let m = lo + (DVec2::new(x as f64, y as f64) + 0.5) * cell;
                    let t = ((m - p).dot(d) / d.length_squared().max(1e-300)).clamp(0.0, 1.0);
                    if (p + d * t).distance(m) <= cut.r + cell * 0.75 {
                        cells[y * n[0] + x].push(i as u32);
                    }
                }
            }
        }
        self.layers.push(Layer { cut, bits, lo, cell, n, cells });
    }

    /// Is all over a height gone there?
    pub fn gone(&self, p: DVec2, z: f64) -> bool {
        self.layers.iter().rev().any(|l| {
            let q = (p - l.lo) / l.cell;
            if q.x < 0.0 || q.y < 0.0 || q.x as usize >= l.n[0] || q.y as usize >= l.n[1] {
                return false;
            }
            l.cells[q.y as usize * l.n[0] + q.x as usize].iter().any(|i| {
                let b = &l.bits[*i as usize];
                if b.from.z.min(b.to.z) > z {
                    return false;
                }
                let (a, d) = (b.from.truncate(), (b.to - b.from).truncate());
                let l2 = d.length_squared();
                let t = if l2 < 1e-18 { if b.to.z < b.from.z { 1.0 } else { 0.0 } } else { ((p - a).dot(d) / l2).clamp(0.0, 1.0) };
                let e = (a + d * t).distance(p);
                e <= l.cut.r && b.from.z + (b.to.z - b.from.z) * t + l.cut.up(e) <= z
            })
        })
    }
}

/// How high something may stand and is still taken for gone.
const HAIR: f64 = 0.02;
/// How far inside its reach a tool is asked for.
const IN: f64 = 0.03;

/// What there is to do at one height.
#[derive(Clone, Default)]
pub struct Want {
    /// Where the middle of the tool is to clear.
    pub area: Area,
    /// Where there is material.
    pub stock: Area,
    /// Along walls where only a skin is left: a ring ends where it begins.
    pub ways: Vec<Vec<DVec2>>,
}

impl Want {
    pub fn empty(&self) -> bool {
        self.area.empty() && self.ways.is_empty()
    }

    pub fn like(&self, o: &Want, small: f64) -> bool {
        let same = |a: &Area, b: &Area| (a.size() - b.size()).abs() < small && a.minus(b).size() < small && b.minus(a).size() < small;
        same(&self.area, &o.area) && same(&self.stock, &o.stock) && self.ways == o.ways
    }
}

impl Work<'_> {
    /// Is there still material over a height at a place, as thin as it may be?
    fn stands(&self, left: &Left, p: DVec2, toward: DVec2, z: f64) -> bool {
        // (What a setup before left is only known to its cells.)
        self.block.has(p) && !self.cuts.gone(p, z + HAIR) && (!self.carried || left.high(p - toward * left.cell(), left.cell()) > z + HAIR)
    }

    /// Of the places `a` for the tool's middle at a height, those where
    /// something over `floor` is left; and the walls that still have a skin.
    pub fn wanted(&self, a: &Area, floor: &Area, walls: Option<&Rim>, z: f64) -> Want {
        let Some(left) = self.begun else { return Want { area: a.clone(), stock: self.block.area(), ways: vec![] } };
        if a.empty() {
            return Want::default();
        }
        let cell = left.cell();
        // Skins are left to the ways along the walls.
        let skin = (self.skin - self.op.leave).clamp(0.0, 0.35 * self.r);
        let near = 0.05 + if walls.is_some() { skin } else { 0.0 };
        let mut stock = left.within(&a.grow(self.r - near).and(floor), z + HAIR);
        stock.0.retain(|s| Area(vec![s.clone()]).size() > 1.5 * cell * cell);
        let need = |stock: &Area| {
            if stock.empty() {
                return Area::default();
            }
            let soft = self.r * 0.5;
            let n = stock.grow(self.r * 0.98 + cell * 0.5 + soft).grow(-soft).and(a);
            if a.minus(&n).size() < 0.01 * a.size() { a.clone() } else { n }
        };
        let mut area = need(&stock);
        let whole = !area.empty() && area.size() >= a.size() * (1.0 - 1e-9);
        let mut ways = vec![];
        if let (Some(walls), false) = (walls, whole) {
            let mut rim = area.grow(0.01).rim();
            let mut more: Vec<Vec<DVec2>> = vec![];
            for l in a.loops() {
                for s in self.skins(left, &l, walls, z) {
                    let there = |r: &Rim| s.iter().filter(|p| r.has(**p)).count();
                    let long: f64 = s.windows(2).map(|w| w[0].distance(w[1])).sum();
                    let k = if area.empty() { 0 } else { there(&rim) };
                    if k * 10 >= s.len() * 9 {
                        continue;
                    }
                    if k > 0 && long < 3.0 * self.r {
                        // The end of something larger.
                        more.push(s);
                    } else {
                        ways.push(s);
                    }
                }
            }
            if !more.is_empty() {
                for s in more {
                    area = area.union(&Area::along(&s, self.r * 0.3).and(a));
                }
                rim = area.grow(0.01).rim();
                ways.retain(|s| s.iter().filter(|p| rim.has(**p)).count() * 10 < s.len() * 9);
            }
        }
        // (Without the points it was asked at.)
        let ways = ways.iter().map(|l| crate::area::thin(l, 1e-4)).collect();
        Want { area, stock, ways }
    }

    /// The pieces of a closed way along which its wall has a skin.
    fn skins(&self, left: &Left, l: &[DVec2], walls: &Rim, z: f64) -> Vec<Vec<DVec2>> {
        let step = (self.r * 0.2).clamp(0.15, 1.0);
        let mut pts: Vec<DVec2> = vec![];
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            let k = (a.distance(b) / step).ceil().max(1.0) as usize;
            pts.extend((0..k).map(|j| a.lerp(b, j as f64 / k as f64)));
        }
        let n = pts.len();
        if n < 3 {
            return vec![];
        }
        let on: Vec<bool> = pts.iter().map(|p| self.skin_at(left, *p, walls, z)).collect();
        if on.iter().filter(|x| **x).count() * 20 >= n * 17 {
            let first = pts[0];
            pts.push(first);
            return vec![pts];
        }
        let Some(from) = (0..n).find(|i| !on[*i]) else { return vec![] };
        // Runs of them, joined over small gaps, and a little longer.
        let gap = (self.r / step).ceil() as usize;
        let mut runs: Vec<[usize; 2]> = vec![];
        for i in 1..n {
            if on[(from + i) % n] {
                match runs.last_mut().filter(|r| i - r[1] <= gap) {
                    Some(r) => r[1] = i,
                    None => runs.push([i, i]),
                }
            }
        }
        let more = (gap / 2).max(1);
        runs.into_iter().map(|[a, b]| (a.saturating_sub(more)..=(b + more).min(n)).map(|i| pts[(from + i) % n]).collect::<Vec<_>>()).filter(|s: &Vec<DVec2>| s.len() > 1).collect()
    }

    fn skin_at(&self, left: &Left, p: DVec2, walls: &Rim, z: f64) -> bool {
        let Some((d, w)) = walls.nearest(p, self.r + self.op.leave.max(0.0) + 0.05) else { return false };
        d > 1e-6 && { let u = (w - p) / d; self.stands(left, p + u * (self.r - IN), u, z) }
    }

    /// Does a way at a height meet anything? With a wall on one side, what is
    /// left of it counts too, as thin as it is.
    pub fn meets(&self, l: &[DVec2], walls: Option<&Rim>, z: f64) -> bool {
        let Some(left) = self.begun else { return true };
        if !left.within(&Area::along(l, self.r - 0.05), z + HAIR).empty() {
            return true;
        }
        let step = (self.r * 0.3).clamp(0.2, 1.0);
        l.windows(2).any(|e| {
            let u = (e[1] - e[0]).normalize_or_zero();
            let k = (e[0].distance(e[1]) / step).ceil().max(1.0) as usize;
            (0..k).map(|i| e[0].lerp(e[1], (i as f64 + 0.5) / k as f64)).any(|p| match walls {
                Some(w) => self.skin_at(left, p, w, z),
                None => [u.perp(), -u.perp()].iter().any(|s| self.stands(left, p + *s * (self.r - IN), *s, z)),
            })
        })
    }

    /// Of the levels for a way, those from the first to the last at which it
    /// meets something.
    pub fn levels(&self, l: &[DVec2], walls: Option<&Rim>, all: &[(f64, f64)]) -> Vec<(f64, f64)> {
        let is: Vec<bool> = all.iter().map(|s| self.meets(l, walls, s.1)).collect();
        let (Some(a), Some(b)) = (is.iter().position(|x| *x), is.iter().rposition(|x| *x)) else { return vec![] };
        all[a..=b].to_vec()
    }

    /// Along the walls at one height, for the skin that is left on them.
    pub fn skim(&mut self, ways: &[Vec<DVec2>], rim: &Rim, stock: &Rim, from: f64, z: f64) {
        for l in ways {
            let l: Vec<DVec2> = if self.op.climb { l.clone() } else { l.iter().rev().copied().collect() };
            let ring = l[0].distance(l[l.len() - 1]) < 1e-9;
            // From beside it, where there is room.
            let beside = |p: DVec2, q: DVec2| {
                let u = (q - p).normalize_or_zero();
                let s = if self.op.climb { u.perp() } else { -u.perp() };
                [0.6, 0.3, 0.15].iter().map(|k| p + s * self.r * *k).find(|x| rim.has(*x) && rim.sees(*x, p))
            };
            let on = beside(l[0], l[1]);
            let start = on.unwrap_or(l[0]);
            let high = (from + 0.5).min(self.pen.over);
            self.pen.hop(start);
            self.pen.rapid(start.extend(high));
            if stock.has(start) || stock.nearest(start, self.r).is_some() {
                self.pen.line(l[0].extend(high), For::Lead);
                let rise = self.how().ramp;
                crate::clear::ramp(&mut self.pen, &l, ring, high, z, rise);
            } else {
                self.pen.line(start.extend(z), For::Plunge);
                self.pen.line(l[0].extend(z), For::Lead);
            }
            self.pen.along(&l.iter().map(|p| p.extend(z)).collect::<Vec<_>>(), For::Cut);
            let k = l.len();
            let off = if ring { on } else { beside(l[k - 1], l[k - 1] * 2.0 - l[k - 2]) };
            if let Some(p) = off {
                self.pen.line(p.extend(z), For::Lead);
            }
            self.pen.up();
        }
    }
}
