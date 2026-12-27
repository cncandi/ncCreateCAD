//! Parts of the plane with holes in them: joined, cut, made larger and
//! smaller. All ways of flat cuts come out of these.

use glam::DVec2;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::mesh::float::outline::offset::OutlineOffset;
use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};

type Loop = Vec<[f64; 2]>;

/// Shapes, each an outline (counterclockwise) and its holes (clockwise).
#[derive(Clone, Debug, Default)]
pub struct Area(pub Vec<Vec<Loop>>);

/// Without points that all but coincide, whose edges point anywhere, and
/// without spikes: lines out and back again.
fn plain(l: &mut Loop) {
    let p = |a: [f64; 2]| DVec2::from_array(a);
    let mut out: Loop = Vec::with_capacity(l.len());
    // (Begun where there is no spike.)
    let from = (0..l.len()).min_by(|a, b| l[*a].partial_cmp(&l[*b]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0);
    let k = l.len();
    for i in 0..k {
        let q = l[(from + i) % k];
        loop {
            let Some(b) = out.last().copied() else { break };
            if p(b).distance_squared(p(q)) < 4e-8 {
                break;
            }
            let Some(a) = out.len().checked_sub(2).map(|i| out[i]) else { break };
            let (u, v) = (p(b) - p(a), p(q) - p(b));
            let short = u.length().min(v.length());
            if u.dot(v) < 0.0 && u.perp_dot(v).abs() < 1e-4 * u.length().max(v.length()) * (short / 0.1).min(1.0) {
                out.pop();
            } else {
                break;
            }
        }
        if out.last().is_none_or(|b| p(*b).distance_squared(p(q)) >= 4e-8) {
            out.push(q);
        }
    }
    while out.len() > 1 && p(out[0]).distance_squared(p(out[out.len() - 1])) < 4e-8 {
        out.pop();
    }
    *l = out;
}

impl Area {
    /// What lies within an odd number of the loops.
    pub fn of(loops: &[Vec<DVec2>]) -> Area {
        Self::read(loops, FillRule::EvenOdd)
    }

    /// What lies within any of them, all going the same way about.
    pub fn joined(loops: &[Vec<DVec2>]) -> Area {
        Self::read(loops, FillRule::NonZero)
    }

    fn read(loops: &[Vec<DVec2>], rule: FillRule) -> Area {
        let l: Vec<Loop> = loops.iter().filter(|l| l.len() > 2).map(|l| l.iter().map(|p| [p.x, p.y]).collect()).collect();
        if l.is_empty() {
            return Area::default();
        }
        let none: Vec<Loop> = vec![];
        Area(l.overlay(&none, OverlayRule::Subject, rule)).clean()
    }

    pub fn rect(lo: DVec2, hi: DVec2) -> Area {
        Area(vec![vec![vec![[lo.x, lo.y], [hi.x, lo.y], [hi.x, hi.y], [lo.x, hi.y]]]])
    }

    pub fn disc(c: DVec2, r: f64) -> Area {
        let n = 128;
        Area(vec![vec![(0..n).map(|i| { let a = i as f64 / n as f64 * std::f64::consts::TAU; [c.x + r * a.cos(), c.y + r * a.sin()] }).collect()]])
    }

    /// All within `r` of a line.
    pub fn along(line: &[DVec2], r: f64) -> Area {
        let mut all = vec![];
        for w in line.windows(2) {
            let u = (w[1] - w[0]).normalize_or(DVec2::X);
            let a = u.to_angle();
            let n = 24;
            let half = |c: DVec2, from: f64| (0..=n).map(move |i| c + DVec2::from_angle(from + std::f64::consts::PI * i as f64 / n as f64) * r);
            all.push(half(w[1], a - std::f64::consts::FRAC_PI_2).chain(half(w[0], a + std::f64::consts::FRAC_PI_2)).collect::<Vec<_>>());
        }
        Area::joined(&all)
    }

    pub fn empty(&self) -> bool {
        self.0.is_empty()
    }

    fn with(&self, o: &Area, rule: OverlayRule) -> Area {
        Area(self.0.overlay(&o.0, rule, FillRule::NonZero)).clean()
    }

    pub fn union(&self, o: &Area) -> Area {
        if self.empty() { o.clone() } else if o.empty() { self.clone() } else { self.with(o, OverlayRule::Union) }
    }

    pub fn minus(&self, o: &Area) -> Area {
        if self.empty() || o.empty() { self.clone() } else { self.with(o, OverlayRule::Difference) }
    }

    pub fn and(&self, o: &Area) -> Area {
        if self.empty() || o.empty() { Area::default() } else { self.with(o, OverlayRule::Intersect) }
    }

    /// Larger by `d` all round, or smaller: what is within, or not within,
    /// `d` of its rim.
    pub fn grow(&self, d: f64) -> Area {
        if self.empty() || d.abs() < 1e-9 {
            return self.clone();
        }
        // (Arcs of some hundred pieces, in a hair's width of round.)
        let style = OutlineStyle::new(d).line_join(LineJoin::Round((8.0 * 0.001 / d.abs()).sqrt().clamp(0.02, 0.25)));
        Area(self.0.outline(&style)).clean()
    }

    /// Without loops, and without spikes, thinner than a hair: joining and growing leave them at
    /// points that all but coincide, and a tool must not be sent there.
    fn clean(mut self) -> Area {
        let real = |l: &Loop| {
            let p = |i: usize| DVec2::from_array(l[i % l.len()]);
            let round: f64 = (0..l.len()).map(|i| p(i).distance(p(i + 1))).sum();
            l.len() > 2 && turn((0..l.len()).map(p)).abs() > 2e-4 * round
        };
        for s in &mut self.0 {
            s.iter_mut().for_each(plain);
        }
        self.0.retain(|s| s.first().is_some_and(real));
        for s in &mut self.0 {
            let mut first = true;
            s.retain(|l| std::mem::take(&mut first) || real(l));
        }
        self
    }

    pub fn loops(&self) -> impl Iterator<Item = Vec<DVec2>> + '_ {
        self.0.iter().flatten().map(|l| l.iter().map(|p| DVec2::new(p[0], p[1])).collect())
    }

    /// Without holes.
    pub fn filled(&self) -> Area {
        Area(self.0.iter().filter_map(|s| s.first().map(|o| vec![o.clone()])).collect())
    }

    pub fn size(&self) -> f64 {
        self.0.iter().flatten().map(|l| turn(l.iter().map(|p| DVec2::new(p[0], p[1])))).sum()
    }

    pub fn bounds(&self) -> Option<(DVec2, DVec2)> {
        let mut p = self.0.iter().flatten().flatten().map(|p| DVec2::new(p[0], p[1]));
        let f = p.next()?;
        Some(p.fold((f, f), |s, p| (s.0.min(p), s.1.max(p))))
    }

    /// Many places can be asked about quickly.
    pub fn rim(&self) -> Rim {
        Rim::new(self)
    }
}

/// Twice... the area a closed line goes round, less than 0 when clockwise.
pub fn turn(l: impl Iterator<Item = DVec2> + Clone) -> f64 {
    let n = l.clone().skip(1).chain(l.clone().take(1));
    l.zip(n).map(|(a, b)| a.perp_dot(b)).sum::<f64>() / 2.0
}

/// The edges of an area in the rows of a grid.
pub struct Rim {
    edges: Vec<[DVec2; 2]>,
    lo: DVec2,
    cell: f64,
    n: [usize; 2],
    cells: Vec<Vec<u32>>,
    rows: Vec<Vec<u32>>,
}

impl Rim {
    fn new(a: &Area) -> Rim {
        let mut edges = vec![];
        for l in a.loops() {
            for i in 0..l.len() {
                edges.push([l[i], l[(i + 1) % l.len()]]);
            }
        }
        let (lo, hi) = a.bounds().unwrap_or_default();
        let size = hi - lo;
        let cell = (size.max_element() / (edges.len() as f64).sqrt().clamp(4.0, 200.0)).max(1e-6);
        let n = [(size.x / cell) as usize + 1, (size.y / cell) as usize + 1];
        let (mut cells, mut rows) = (vec![vec![]; n[0] * n[1]], vec![vec![]; n[1]]);
        for (i, [p, q]) in edges.iter().enumerate() {
            let at = |v: DVec2| [(((v.x - lo.x) / cell) as usize).min(n[0] - 1), (((v.y - lo.y) / cell) as usize).min(n[1] - 1)];
            let (a, b) = (at(p.min(*q)), at(p.max(*q)));
            for (y, row) in rows.iter_mut().enumerate().take(b[1] + 1).skip(a[1]) {
                row.push(i as u32);
                for x in a[0]..=b[0] {
                    cells[y * n[0] + x].push(i as u32);
                }
            }
        }
        Rim { edges, lo, cell, n, cells, rows }
    }

    pub fn has(&self, p: DVec2) -> bool {
        let y = (p.y - self.lo.y) / self.cell;
        if y < 0.0 || y as usize >= self.n[1] {
            return false;
        }
        let mut odd = false;
        for i in &self.rows[y as usize] {
            let [a, b] = self.edges[*i as usize];
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                odd = !odd;
            }
        }
        odd
    }

    /// The nearest point of the rim, if it is no further than `most`.
    pub fn nearest(&self, p: DVec2, most: f64) -> Option<(f64, DVec2)> {
        if self.edges.is_empty() {
            return None;
        }
        let mut best: Option<(f64, DVec2)> = None;
        let c = ((p - self.lo) / self.cell).floor();
        let rings = (most / self.cell).ceil() as i64 + 1;
        for r in 0..=rings {
            if best.is_some_and(|b| b.0 < (r - 1) as f64 * self.cell) {
                break;
            }
            let (cx, cy) = (c.x as i64, c.y as i64);
            for y in cy - r..=cy + r {
                if y < 0 || y >= self.n[1] as i64 {
                    continue;
                }
                let step = if y == cy - r || y == cy + r { 1 } else { (2 * r).max(1) };
                let mut x = cx - r;
                while x <= cx + r {
                    if x >= 0 && x < self.n[0] as i64 {
                        for i in &self.cells[y as usize * self.n[0] + x as usize] {
                            let q = onto(self.edges[*i as usize], p);
                            let d = q.distance(p);
                            if d <= most && best.is_none_or(|b| d < b.0) {
                                best = Some((d, q));
                            }
                        }
                    }
                    x += step;
                }
            }
        }
        best
    }

    /// Does a straight way stay within it?
    pub fn sees(&self, a: DVec2, b: DVec2) -> bool {
        let n = ((a.distance(b) / 0.25).ceil() as usize).clamp(1, 400);
        let ok = |p: DVec2| self.has(p) || self.nearest(p, 2e-3).is_some();
        (0..=n).all(|i| ok(a.lerp(b, i as f64 / n as f64)))
            && !self.cuts(a, b)
    }

    /// Does the way go right through an edge?
    fn cuts(&self, a: DVec2, b: DVec2) -> bool {
        let d = b - a;
        let l = d.length();
        if l < 1e-9 {
            return false;
        }
        let side = d.perp() / l;
        let (lo, hi) = (a.min(b), a.max(b));
        let at = |v: f64, lo: f64, n: usize| (((v - lo) / self.cell).max(0.0) as usize).min(n - 1);
        for y in at(lo.y, self.lo.y, self.n[1])..=at(hi.y, self.lo.y, self.n[1]) {
            for i in &self.rows[y] {
                let [p, q] = self.edges[*i as usize];
                let (s, t) = ((p - a).dot(side), (q - a).dot(side));
                if s.min(t) < -2e-3 && s.max(t) > 2e-3 {
                    let x = p.lerp(q, s / (s - t));
                    let k = (x - a).dot(d) / l;
                    if k > 2e-3 && k < l - 2e-3 {
                        return true;
                    }
                }
            }
        }
        false
    }
}

pub fn onto([a, b]: [DVec2; 2], p: DVec2) -> DVec2 {
    let d = b - a;
    a + d * ((p - a).dot(d) / d.length_squared().max(1e-300)).clamp(0.0, 1.0)
}

/// Points that do nothing left out.
pub fn thin(l: &[DVec2], tol: f64) -> Vec<DVec2> {
    let l3: Vec<glam::DVec3> = l.iter().map(|p| p.extend(0.0)).collect();
    thin3(&l3, tol).into_iter().map(|p| p.truncate()).collect()
}

pub fn thin3(l: &[glam::DVec3], tol: f64) -> Vec<glam::DVec3> {
    if l.len() < 3 {
        return l.to_vec();
    }
    let mut keep = vec![false; l.len()];
    keep[0] = true;
    keep[l.len() - 1] = true;
    let mut todo = vec![(0, l.len() - 1)];
    while let Some((a, b)) = todo.pop() {
        let d = l[b] - l[a];
        let far = (a + 1..b).map(|i| {
            let t = ((l[i] - l[a]).dot(d) / d.length_squared().max(1e-300)).clamp(0.0, 1.0);
            (i, l[i].distance(l[a] + d * t))
        }).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, e)) = far && e > tol {
            keep[i] = true;
            todo.extend([(a, i), (i, b)]);
        }
    }
    l.iter().zip(keep).filter(|x| x.1).map(|x| *x.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grown_and_shrunk() {
        let a = Area::rect(DVec2::ZERO, DVec2::new(100.0, 50.0));
        let big = a.grow(5.0).size();
        assert!((big - (5000.0 + 1500.0 + 25.0 * std::f64::consts::PI)).abs() < 0.05, "{big}");
        assert!((a.grow(-5.0).size() - 3600.0).abs() < 1e-3);
        assert!(a.grow(-26.0).empty());
        let b = a.minus(&Area::disc(DVec2::new(50.0, 25.0), 10.0));
        assert_eq!(b.0[0].len(), 2);
        let r = b.grow(-3.0).rim();
        assert!(r.has(DVec2::new(10.0, 10.0)) && !r.has(DVec2::new(50.0, 14.0)) && r.has(DVec2::new(50.0, 11.0)));
        assert!(r.sees(DVec2::new(10.0, 10.0), DVec2::new(90.0, 10.0)) && !r.sees(DVec2::new(10.0, 25.0), DVec2::new(90.0, 25.0)));
        assert!((r.nearest(DVec2::new(50.0, 25.0), 50.0).unwrap().0 - 13.0).abs() < 0.01);
    }
}
