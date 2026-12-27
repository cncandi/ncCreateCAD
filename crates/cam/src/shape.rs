//! The part as the spindle sees it: how low a tool can go at a place, and
//! what lies above a height.

use crate::area::Area;
use crate::many;
use glam::{DVec2, DVec3};
use mendy_document::cam::{Tool, ToolKind};

/// What a turning tool cuts, by its height over its lowest point at a
/// distance from its middle: flat, then a round corner, then a slope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cutter {
    pub r: f64,
    /// Up to here it is flat.
    flat: f64,
    corner: f64,
    /// Up for each mm outward (cones).
    slope: f64,
}

impl Cutter {
    pub fn flat(r: f64) -> Cutter {
        Cutter { r, flat: r, corner: 0.0, slope: 0.0 }
    }

    pub fn ball(r: f64) -> Cutter {
        Cutter { r, flat: 0.0, corner: r, slope: 0.0 }
    }

    pub fn of(t: &Tool) -> Cutter {
        let r = t.diameter / 2.0;
        match t.kind {
            ToolKind::BallEnd => Cutter::ball(r),
            ToolKind::BullNose | ToolKind::FaceMill => { let c = t.corner.clamp(0.0, r); Cutter { r, flat: r - c, corner: c, slope: 0.0 } }
            ToolKind::Drill | ToolKind::SpotDrill | ToolKind::VBit => {
                let slope = 1.0 / (t.angle.clamp(1.0, 179.9) / 2.0).to_radians().tan();
                Cutter { r, flat: (t.tip / 2.0).clamp(0.0, r), corner: 0.0, slope }
            }
            _ => Cutter::flat(r),
        }
    }

    /// How high it is over its lowest point.
    pub fn up(&self, d: f64) -> f64 {
        let x = d - self.flat;
        if x <= 0.0 { 0.0 } else if self.corner > 0.0 { self.corner - (self.corner * self.corner - x * x).max(0.0).sqrt() } else { x * self.slope }
    }

    /// The same end on a thinner tool.
    pub fn thinner(self, r: f64) -> Cutter {
        let flat = if self.corner > 0.0 { (self.flat - (self.r - r)).max(0.0) } else { self.flat.min(r) };
        Cutter { r, flat, ..self }
    }

    /// What lies deeper in it than `e`: standing `e` higher, it touches
    /// where the whole tool cuts in by more than that.
    pub fn within(self, e: f64) -> Cutter {
        let r = self.r - e;
        if self.corner > e { Cutter { r, corner: self.corner - e, ..self } } else { Cutter { r, flat: if self.corner > 0.0 { r } else { self.flat.min(r) }, corner: 0.0, ..self } }
    }

    pub fn is_ball(&self) -> bool {
        self.flat == 0.0 && self.corner == self.r
    }

    /// Of its flat end only: how wide it is at the bottom.
    pub fn is_flat(&self) -> bool {
        self.flat == self.r
    }
}

/// Triangles sorted into the cells of a grid seen from above.
pub struct Shape {
    pub tris: Vec<[DVec3; 3]>,
    pub lo: DVec3,
    pub hi: DVec3,
    cell: f64,
    n: [usize; 2],
    cells: Vec<Vec<u32>>,
    /// The highest in each.
    high: Vec<f64>,
}

impl Shape {
    pub fn new(tris: Vec<[DVec3; 3]>) -> Shape {
        let (lo, hi) = tris.iter().flatten().fold((DVec3::MAX, DVec3::MIN), |s, p| (s.0.min(*p), s.1.max(*p)));
        let (lo, hi) = if tris.is_empty() { (DVec3::ZERO, DVec3::ZERO) } else { (lo, hi) };
        let size = (hi - lo).truncate();
        let cell = (size.max_element() / (tris.len() as f64 / 2.0).sqrt().clamp(8.0, 300.0)).max(1e-3);
        let n = [(size.x / cell) as usize + 1, (size.y / cell) as usize + 1];
        let mut cells = vec![vec![]; n[0] * n[1]];
        let mut high = vec![f64::NEG_INFINITY; n[0] * n[1]];
        for (i, t) in tris.iter().enumerate() {
            // (What looks down is never met from above but at its edges,
            // which its neighbours have too.)
            if (t[1] - t[0]).cross(t[2] - t[0]).z < 0.0 {
                continue;
            }
            let a = t[0].min(t[1]).min(t[2]);
            let b = t[0].max(t[1]).max(t[2]);
            let at = |v: f64, lo: f64, n: usize| (((v - lo) / cell) as usize).min(n - 1);
            for y in at(a.y, lo.y, n[1])..=at(b.y, lo.y, n[1]) {
                for x in at(a.x, lo.x, n[0])..=at(b.x, lo.x, n[0]) {
                    cells[y * n[0] + x].push(i as u32);
                    high[y * n[0] + x] = high[y * n[0] + x].max(b.z);
                }
            }
        }
        Shape { tris, lo, hi, cell, n, cells, high }
    }

    /// How low the tool's end can go with its middle at a place; None where
    /// it meets nothing.
    pub fn drop(&self, p: DVec2, c: &Cutter) -> Option<f64> {
        let at = |v: f64, lo: f64, n: usize| ((v - lo) / self.cell).floor().clamp(0.0, n as f64 - 1.0) as usize;
        if p.x + c.r < self.lo.x || p.y + c.r < self.lo.y || p.x - c.r > self.hi.x || p.y - c.r > self.hi.y {
            return None;
        }
        let mut best = f64::NEG_INFINITY;
        // What is under its middle first: most of the rest is too low then.
        let mid = [at(p.x, self.lo.x, self.n[0]), at(p.y, self.lo.y, self.n[1])];
        for i in &self.cells[mid[1] * self.n[0] + mid[0]] {
            touch(&self.tris[*i as usize], p, c, &mut best);
        }
        for y in at(p.y - c.r, self.lo.y, self.n[1])..=at(p.y + c.r, self.lo.y, self.n[1]) {
            for x in at(p.x - c.r, self.lo.x, self.n[0])..=at(p.x + c.r, self.lo.x, self.n[0]) {
                let a = self.lo.truncate() + DVec2::new(x as f64, y as f64) * self.cell - p;
                let near = a.max(-a - self.cell).max(DVec2::ZERO).length();
                let high = self.high[y * self.n[0] + x];
                if [x, y] == mid || near > c.r || high - c.up(near) <= best {
                    continue;
                }
                for i in &self.cells[y * self.n[0] + x] {
                    touch(&self.tris[*i as usize], p, c, &mut best);
                }
            }
        }
        best.is_finite().then_some(best)
    }

    /// The top of the part at a place.
    pub fn top(&self, p: DVec2) -> Option<f64> {
        self.drop(p, &Cutter::flat(0.0))
    }

    /// Where the part is, anywhere above a height, seen from above.
    pub fn above(&self, z: f64) -> Area {
        let z = z + 1e-4;
        let mut loops = vec![];
        for t in &self.tris {
            if t[0].z.max(t[1].z).max(t[2].z) <= z {
                continue;
            }
            let flat = |p: DVec3| p.truncate();
            if (flat(t[1]) - flat(t[0])).perp_dot(flat(t[2]) - flat(t[0])) <= 1e-9 {
                continue;
            }
            let mut l = vec![];
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                if a.z > z {
                    l.push(flat(a));
                }
                if (a.z > z) != (b.z > z) {
                    // (The same from either side of the edge.)
                    let (a, b) = if (a.x, a.y, a.z) < (b.x, b.y, b.z) { (a, b) } else { (b, a) };
                    l.push(flat(a).lerp(flat(b), (z - a.z) / (b.z - a.z)));
                }
            }
            loops.push(l);
        }
        // Hairlines between neighbours closed.
        Area::joined(&loops).grow(5e-4).grow(-5e-4)
    }

    /// Heights at which the part is flat and looks up, and how much of it.
    pub fn levels(&self) -> Vec<(f64, f64)> {
        let mut v: Vec<(f64, f64)> = vec![];
        for t in &self.tris {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            if n.z > 0.99999 * n.length() {
                match v.iter_mut().find(|l| (l.0 - t[0].z).abs() < 1e-3) {
                    Some(l) => l.1 += n.z / 2.0,
                    None => v.push((t[0].z, n.z / 2.0)),
                }
            }
        }
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v
    }
}

/// How high one triangle holds a tool.
fn touch(t: &[DVec3; 3], p: DVec2, c: &Cutter, best: &mut f64) {
    if t[0].z.max(t[1].z).max(t[2].z) <= *best {
        return;
    }
    let q = t.map(|v| v.truncate() - p);
    let (lo, hi) = (q[0].min(q[1]).min(q[2]), q[0].max(q[1]).max(q[2]));
    let near = lo.max(-hi).max(DVec2::ZERO).length();
    if near > c.r || t[0].z.max(t[1].z).max(t[2].z) - c.up(near) <= *best {
        return;
    }
    // Its inside: where the tool leans on its slope.
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    if n.z > 1e-9 * n.length() {
        let g = -n.truncate() / n.z;
        let s = g.length();
        let u = if s > 1e-12 { g / s } else { DVec2::ZERO };
        let z0 = t[0].z - g.dot(q[0]);
        // Uphill as far as the plane rises faster than the tool.
        let d = if s <= 1e-12 { 0.0 } else if c.corner > 0.0 { c.flat + c.corner * s / (1.0 + s * s).sqrt() } else if s > c.slope { c.r } else { c.flat };
        let at = u * d;
        let e = |a: DVec2, b: DVec2| (b - a).perp_dot(at - a) >= -1e-12;
        if e(q[0], q[1]) && e(q[1], q[2]) && e(q[2], q[0]) {
            *best = best.max(z0 + s * d - c.up(d));
        }
    }
    for i in 0..3 {
        let (a, b) = (i, (i + 1) % 3);
        let (za, zb) = (t[a].z, t[b].z);
        if za.max(zb) <= *best {
            continue;
        }
        let d = q[b] - q[a];
        let l2 = d.length_squared();
        if l2 < 1e-18 {
            if q[a].length() <= c.r {
                *best = best.max(za.max(zb) - c.up(q[a].length()));
            }
            continue;
        }
        // The part of the edge under the tool.
        let m = -q[a].dot(d) / l2;
        let off = (q[a] + d * m).length_squared();
        if off > c.r * c.r {
            continue;
        }
        let w = ((c.r * c.r - off) / l2).sqrt();
        let (from, to) = ((m - w).max(0.0), (m + w).min(1.0));
        if from > to {
            continue;
        }
        // As high as it can come out here at all.
        let least = off.sqrt().max(0.0);
        if za.max(zb) - c.up(least) <= *best {
            continue;
        }
        let f = |k: f64| za + (zb - za) * k - c.up((q[a] + d * k).length().min(c.r));
        *best = best.max(f(from)).max(f(to));
        if c.is_flat() {
            continue;
        }
        // It rises to one place and falls from there: where the end of the
        // tool is as steep as the edge.
        let long = l2.sqrt();
        let rise = (zb - za) / long;
        let mut at = |s: f64| *best = best.max(f((m + s / long).clamp(from, to)));
        if c.corner > 0.0 && c.flat > 0.0 {
            // (A round corner about a flat end: looked for.)
            let (mut x, mut y) = (from, to);
            for _ in 0..40 {
                if (y - x) * long < 1e-5 {
                    break;
                }
                let (g, h) = (x + (y - x) * 0.382, x + (y - x) * 0.618);
                if f(g) < f(h) { x = g } else { y = h }
            }
            at(((x + y) / 2.0 - m) * long);
        } else if c.corner > 0.0 {
            at(rise * ((c.r * c.r - off).max(0.0) / (1.0 + rise * rise)).sqrt());
        } else {
            let edge = (c.flat * c.flat - off).max(0.0).sqrt();
            at(edge * rise.signum());
            if rise.abs() < c.slope {
                at((rise * (off / (c.slope * c.slope - rise * rise)).sqrt()).abs().max(edge) * rise.signum());
            }
        }
    }
}

/// Heights at the points of a grid.
#[derive(Clone)]
pub struct Grid {
    pub lo: DVec2,
    pub cell: f64,
    pub n: [usize; 2],
    pub z: Vec<f64>,
}

impl Grid {
    /// `f` at each point, those of `lo` to `hi` and one more all round.
    pub fn new(lo: DVec2, hi: DVec2, cell: f64, f: impl Fn(DVec2) -> f64 + Sync) -> Grid {
        let lo = lo - cell;
        let n = [((hi.x - lo.x) / cell).ceil() as usize + 2, ((hi.y - lo.y) / cell).ceil() as usize + 2];
        let rows = many(n[1], |y| (0..n[0]).map(|x| f(lo + DVec2::new(x as f64, y as f64) * cell)).collect::<Vec<f64>>());
        Grid { lo, cell, n, z: rows.concat() }
    }

    pub fn at(&self, x: usize, y: usize) -> DVec2 {
        self.lo + DVec2::new(x as f64, y as f64) * self.cell
    }

    /// Lines about where the value is above `z`, those on their left. Where a
    /// line crosses the grid is found again by `inside`.
    pub fn lines(&self, z: f64, inside: &(dyn Fn(DVec2) -> bool + Sync)) -> Vec<(Vec<DVec2>, bool)> {
        let is = |x: usize, y: usize| self.z[y * self.n[0] + x] > z;
        let mut next: std::collections::HashMap<(usize, usize, bool), Vec<(usize, usize, bool)>> = Default::default();
        let cross = |x: usize, y: usize, up: bool| {
            let (a, b) = (self.at(x, y), if up { self.at(x, y + 1) } else { self.at(x + 1, y) });
            let (mut a, mut b) = if is(x, y) { (a, b) } else { (b, a) };
            for _ in 0..12 {
                let m = (a + b) / 2.0;
                if inside(m) { a = m } else { b = m }
            }
            b
        };
        let mut starts = vec![];
        for y in 0..self.n[1] - 1 {
            for x in 0..self.n[0] - 1 {
                let c = [is(x, y), is(x + 1, y), is(x + 1, y + 1), is(x, y + 1)];
                let e = [(x, y, false), (x + 1, y, true), (x, y + 1, false), (x, y, true)];
                // From where it goes out of the high side to where it comes in.
                let (mut into, mut out) = (vec![], vec![]);
                for i in 0..4 {
                    match (c[i], c[(i + 1) % 4]) {
                        (true, false) => out.push(i),
                        (false, true) => into.push(i),
                        _ => {}
                    }
                }
                for o in out {
                    // The next one round, so that corners that only touch stay apart.
                    if let Some(i) = (1..4).map(|k| (o + k) % 4).find(|i| into.contains(i)) {
                        next.entry(e[o]).or_default().push(e[i]);
                        starts.push(e[o]);
                    }
                }
            }
        }
        let mut lines = vec![];
        let had: std::collections::HashSet<_> = next.values().flatten().copied().collect();
        // Open ones first, from their ends.
        starts.sort_by_key(|s| had.contains(s));
        for s in starts {
            let mut l = vec![];
            let mut at = s;
            let mut closed = false;
            while let Some(to) = next.get_mut(&at).and_then(|v| v.pop()) {
                l.push(cross(at.0, at.1, at.2));
                at = to;
                if at == s {
                    closed = true;
                    break;
                }
            }
            if l.is_empty() {
                continue;
            }
            if !closed {
                l.push(cross(at.0, at.1, at.2));
            }
            // Between two of them the line is met again: a chord would cut the
            // corner off.
            let k = l.len();
            let mut fine = Vec::with_capacity(2 * k);
            for i in 0..k {
                let a = l[i];
                fine.push(a);
                if i + 1 == k && !closed {
                    break;
                }
                let b = l[(i + 1) % k];
                let long = a.distance(b);
                if long < 0.2 * self.cell {
                    continue;
                }
                // (What is inside lies on the left.)
                let (m, out) = ((a + b) / 2.0, -(b - a).perp() / long);
                let (mut x, mut y) = (-0.3 * long, 0.3 * long);
                if inside(m + out * x) && !inside(m + out * y) {
                    for _ in 0..12 {
                        let z = (x + y) / 2.0;
                        if inside(m + out * z) { x = z } else { y = z }
                    }
                    fine.push(m + out * y);
                }
            }
            lines.push((fine, closed));
        }
        lines
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A box with its walls, its outside out.
    pub fn block(lo: DVec3, hi: DVec3) -> Vec<[DVec3; 3]> {
        let p = |i: usize| DVec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]].iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
    }

    #[test]
    fn tools_on_a_step() {
        let mut t = block(DVec3::ZERO, DVec3::new(40.0, 40.0, 5.0));
        t.extend(block(DVec3::new(20.0, 0.0, 0.0), DVec3::new(40.0, 40.0, 10.0)));
        let s = Shape::new(t);
        let f = Cutter::flat(3.0);
        assert_eq!(s.drop(DVec2::new(10.0, 20.0), &f), Some(5.0));
        assert_eq!(s.drop(DVec2::new(18.0, 20.0), &f), Some(10.0));
        assert_eq!(s.drop(DVec2::new(60.0, 20.0), &f), None);
        // A ball beside the step: down on its side.
        let b = s.drop(DVec2::new(18.0, 20.0), &Cutter::ball(3.0)).unwrap();
        assert!((b - (10.0 - 3.0 + 5f64.sqrt())).abs() < 1e-6, "{b}");
        assert!((s.above(6.0).size() - 800.0).abs() < 0.01 && (s.above(2.0).size() - 1600.0).abs() < 0.01);
        assert_eq!(s.levels().iter().map(|l| l.0).collect::<Vec<_>>(), [10.0, 5.0]);
    }

    #[test]
    fn a_ball_on_a_slope() {
        let (a, b) = (DVec3::new(0.0, -50.0, 0.0), DVec3::new(100.0, -50.0, 100.0));
        let s = Shape::new(vec![[a, b, b + DVec3::Y * 100.0], [a, b + DVec3::Y * 100.0, a + DVec3::Y * 100.0]]);
        let z = s.drop(DVec2::new(50.0, 0.0), &Cutter::ball(5.0)).unwrap();
        assert!((z - (50.0 + 5.0 * 2f64.sqrt() - 5.0)).abs() < 1e-9, "{z}");
        let z = s.drop(DVec2::new(50.0, 0.0), &Cutter::flat(5.0)).unwrap();
        assert!((z - 55.0).abs() < 1e-9, "{z}");
    }

    #[test]
    fn lines_go_round() {
        let g = Grid::new(DVec2::splat(-10.0), DVec2::splat(10.0), 0.5, |p| 5.0 - p.length());
        let l = g.lines(0.0, &|p| p.length() < 5.0);
        assert_eq!(l.len(), 1);
        assert!(l[0].1 && l[0].0.iter().all(|p| (p.length() - 5.0).abs() < 1e-2));
        assert!(crate::area::turn(l[0].0.iter().copied()) > 0.0);
    }
}
