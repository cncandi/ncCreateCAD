//! Vises, clamps and chucks: where they stand, the ways of the tools led
//! around them, and whether anything touches them.

use crate::area::{Area, onto};
use crate::path::{For, How, Move, Step, bent};
use crate::shape::Cutter;
use crate::{Block, Frame};
use glam::{DVec2, DVec3};
use mendy_document::cam::{Hold, HoldKind, SetupKind, Tool};
use std::f64::consts::TAU;

/// One upright piece of it, round about its outline (convex, anticlockwise).
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub ring: Vec<DVec2>,
    pub lo: f64,
    pub hi: f64,
    /// How wide it is at its low end, of its width (the point of a center).
    pub low: f64,
    /// Whose it is: the number of the hold, and its name.
    pub of: usize,
    pub name: String,
}

fn round(c: DVec2, r: f64) -> Vec<DVec2> {
    (0..40).map(|i| c + DVec2::from_angle(i as f64 / 40.0 * TAU) * r).collect()
}

/// A box from `a` (its middle line's end) along `u`, so long and wide.
fn bar(a: DVec2, u: DVec2, long: f64, wide: f64) -> Vec<DVec2> {
    let v = u.perp() * wide / 2.0;
    vec![a - v, a - v + u * long, a + v + u * long, a + v]
}

/// The pieces of what holds a block.
pub fn solids(holds: &[Hold], b: &Block, kind: SetupKind) -> Vec<Solid> {
    let mut out = vec![];
    let mid = (b.lo + b.hi).truncate() / 2.0;
    for (of, h) in holds.iter().enumerate().filter(|h| !h.1.suppressed) {
        let mut put = |ring: Vec<DVec2>, lo: f64, hi: f64, low: f64| {
            if hi > lo {
                out.push(Solid { ring, lo, hi, low, of, name: h.name.clone() });
            }
        };
        let at = mid + DVec2::from(h.at);
        let u = DVec2::from_angle(h.turned.to_radians());
        let top = b.hi.z - h.down;
        let (wide, long, thick) = (h.wide.max(0.1), h.long.max(0.1), h.thick.max(0.1));
        match h.kind {
            HoldKind::Vise => {
                let (lo, hi) = if h.part { b.part } else { (b.lo, b.hi) };
                let c = (lo + hi).truncate() / 2.0;
                let push = u.perp();
                let half = match b.bar.filter(|_| !h.part) { Some((_, r)) => r, None => { let s = (hi - lo).truncate() / 2.0; s.x * push.x.abs() + s.y * push.y.abs() } };
                let (z, high) = (lo.z + h.grip, h.high.max(h.grip).max(0.1));
                let along = u * (h.at[0] - wide / 2.0);
                for s in [1.0, -1.0] {
                    // (Its middle line, from one end of the jaw to the other.)
                    put(bar(c + push * s * (half + thick / 2.0) + along, u, wide, thick), z - high, z, 1.0);
                }
                put(bar(c + along, u, wide, 2.0 * (half + thick)), z - high - 0.6 * high, z - high, 1.0);
            }
            HoldKind::Clamp => {
                put(bar(at, u, long, wide), top, top + thick, 1.0);
                put(round(at + u * long * 0.45, (wide * 0.28).clamp(3.0, 12.0)), top + thick, top + thick + h.high.max(0.0), 1.0);
                // What it stands on at its other end, if that is beside the block.
                let end = bar(at + u * (long - 0.2 * long), u, 0.2 * long, wide);
                if end.iter().all(|p| !b.has(*p)) {
                    put(end, b.lo.z, top, 1.0);
                }
            }
            HoldKind::Screw => put(round(at, wide / 2.0), top, top + thick, 1.0),
            HoldKind::Block => put(bar(at - u * long / 2.0, u, long, wide), top - thick, top, 1.0),
            HoldKind::Chuck => {
                let r = b.bar.map_or(b.hi.x, |b| b.1);
                for i in 0..3 {
                    let u = DVec2::from_angle(i as f64 / 3.0 * TAU);
                    put(bar(u * r, u, thick, (r * 0.7).clamp(8.0, 30.0)), b.lo.z, b.lo.z + h.grip, 1.0);
                }
                put(round(DVec2::ZERO, (wide / 2.0).max(r + thick * 0.5)), b.lo.z - long, b.lo.z, 1.0);
            }
            HoldKind::Tailstock => {
                let tip = wide * 0.866;
                put(round(DVec2::ZERO, wide / 2.0), b.hi.z, b.hi.z + tip, 0.05);
                put(round(DVec2::ZERO, wide / 2.0), b.hi.z + tip, b.hi.z + tip + long, 1.0);
            }
        }
    }
    debug_assert!(kind == SetupKind::Lathe || !holds.iter().any(|h| HoldKind::LATHE.contains(&h.kind)));
    out
}

impl Solid {
    fn corners(&self) -> Vec<DVec3> {
        let c = self.ring.iter().sum::<DVec2>() / self.ring.len() as f64;
        self.ring.iter().map(|p| (c + (*p - c) * self.low).extend(self.lo)).chain(self.ring.iter().map(|p| p.extend(self.hi))).collect()
    }

    /// As it stands after a table has turned it: from one setup's space in
    /// another's. What is slanted there takes the room of an upright piece
    /// around it.
    pub fn turned(&self, from: &Frame, to: &Frame) -> Solid {
        let p: Vec<DVec3> = self.corners().into_iter().map(|p| to.to(from.back(p))).collect();
        let z = |f: fn(f64, f64) -> f64, s: f64| p.iter().map(|p| p.z).fold(s, f);
        Solid { ring: hull(p.iter().map(|p| p.truncate()).collect()), lo: z(f64::min, f64::MAX), hi: z(f64::max, f64::MIN), low: 1.0, ..self.clone() }
    }

    /// How far a place is from its side; 0 in it.
    pub fn from(&self, p: DVec2) -> f64 {
        let k = self.ring.len();
        let e = |i: usize| [self.ring[i], self.ring[(i + 1) % k]];
        if (0..k).all(|i| { let [a, b] = e(i); (b - a).perp_dot(p - a) >= 0.0 }) {
            return 0.0;
        }
        (0..k).map(|i| onto(e(i), p).distance(p)).fold(f64::MAX, f64::min)
    }

    /// Its skin, to be drawn.
    pub fn skin(&self) -> Vec<[DVec3; 3]> {
        let (c, k) = (self.corners(), self.ring.len());
        let mut t = vec![];
        for i in 0..k {
            let j = (i + 1) % k;
            t.extend([[c[i], c[j], c[k + j]], [c[i], c[k + j], c[k + i]]]);
            if i > 0 && j > 0 {
                t.extend([[c[0], c[j], c[i]], [c[k], c[k + i], c[k + j]]]);
            }
        }
        t
    }
}

fn hull(mut p: Vec<DVec2>) -> Vec<DVec2> {
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup_by(|a, b| a.distance(*b) < 1e-9);
    let half = |l: &mut dyn Iterator<Item = &DVec2>| {
        let mut h: Vec<DVec2> = vec![];
        for q in l {
            while h.len() > 1 && (h[h.len() - 1] - h[h.len() - 2]).perp_dot(*q - h[h.len() - 2]) <= 1e-12 {
                h.pop();
            }
            h.push(*q);
        }
        h.pop();
        h
    };
    let mut a = half(&mut p.iter());
    a.extend(half(&mut p.iter().rev()));
    a
}

/// A tool as it stands in the spindle: how thick it is from which height on.
#[derive(Clone, Copy, Debug)]
pub struct Stem {
    cut: Cutter,
    shank: (f64, f64),
    holder: (f64, f64),
}

impl Stem {
    pub fn of(t: &Tool) -> Stem {
        Stem { cut: Cutter::of(t), shank: (t.shank / 2.0, t.flute), holder: (t.holder / 2.0, t.length) }
    }

    /// The thickest of it that is lower than `z` over its end, and what that is.
    fn thick(&self, z: f64) -> Option<(f64, &'static str)> {
        if z <= 1e-6 {
            return None;
        }
        // (The end itself: as wide as it is there.)
        let r = if self.cut.is_flat() || self.cut.up(self.cut.r) <= z { self.cut.r } else { (0..=16).map(|i| self.cut.r * i as f64 / 16.0).rfind(|r| self.cut.up(*r) <= z).unwrap_or(0.0) + self.cut.r / 16.0 };
        let mut most = (r, "tool");
        for ((r, from), what) in [(self.shank, "shank"), (self.holder, "holder")] {
            if from < z && r > most.0 + 1e-6 {
                most = (r, what);
            }
        }
        Some(most)
    }

    /// What touches which piece, with the tool's end there; `gap` around it.
    pub fn hits<'a>(&self, l: &'a [Solid], p: DVec3, gap: f64) -> Option<(&'a Solid, &'static str)> {
        l.iter().find_map(|s| {
            let (r, what) = self.thick(s.hi - p.z)?;
            (s.from(p.truncate()) < r + gap).then_some((s, what))
        })
    }

    /// The same of one that leans, asked at places about it.
    pub fn leaning<'a>(&self, l: &'a [Solid], p: DVec3, a: DVec3) -> Option<(&'a Solid, &'static str)> {
        let x = a.any_orthonormal_vector();
        let y = a.cross(x);
        let highest = l.iter().map(|s| s.hi).fold(f64::MIN, f64::max);
        for (r, from, to, what) in [(self.cut.r, 0.0, self.shank.1.max(1.0), "tool"), (self.shank.0, self.shank.1, self.holder.1, "shank"), (self.holder.0, self.holder.1, self.holder.1 + 60.0, "holder")] {
            let k = ((to - from) / 3.0).ceil().max(1.0) as usize;
            for j in 0..=k {
                let c = p + a * (from + (to - from) * j as f64 / k as f64);
                if c.z - r > highest {
                    break;
                }
                for i in 0..16 {
                    let u = DVec2::from_angle(i as f64 / 16.0 * TAU) * r;
                    let q = c + x * u.x + y * u.y;
                    if let Some(s) = l.iter().find(|s| q.z > s.lo && q.z < s.hi && s.from(q.truncate()) <= 0.0) {
                        return Some((s, what));
                    }
                }
            }
        }
        None
    }

    /// Where its middle must not go at a height.
    pub fn out(&self, l: &[Solid], z: f64, gap: f64) -> Area {
        l.iter().filter_map(|s| Some(Area::of(&[s.ring.clone()]).grow(self.thick(s.hi - z)?.0 + gap))).fold(Area::default(), |a, b| a.union(&b))
    }
}

/// What came of leading a path around things.
#[derive(Default)]
pub struct Around {
    /// Whose way it was in.
    pub names: Vec<String>,
    /// Holes that lie under something.
    pub holes: usize,
}

/// Where a way comes too near to something that holds the stock, the tool is
/// lifted over it, and let down again behind it.
pub fn around(steps: &mut Vec<Step>, l: &[Solid], stem: &Stem, gap: f64, over: f64, plunge: f64) -> Around {
    let mut found = Around::default();
    let highest = l.iter().map(|s| s.hi).fold(f64::MIN, f64::max);
    if l.is_empty() || !steps.iter().any(|s| match s { Step::Go(m) => m.to.z < highest, Step::Hole(h) => h.to < highest, Step::Wear(_) => false }) {
        return found;
    }
    let mut out: Vec<Step> = Vec::with_capacity(steps.len());
    let go = |to: DVec3, why: For, feed: f64| Step::Go(Move { to, how: How::Line, why, feed });
    // Where the tool should be, and whether it is over that instead.
    let mut at: Option<DVec3> = None;
    let mut up = false;
    let mut touch = |p: DVec3| match stem.hits(l, p, gap) {
        Some((s, _)) => {
            if !found.names.contains(&s.name) { found.names.push(s.name.clone()) }
            true
        }
        None => false,
    };
    let mut holes = 0;
    for s in steps.iter() {
        let m = match s {
            Step::Hole(h) => {
                if touch(h.at.extend(h.to)) {
                    holes += 1;
                } else {
                    out.push(*s);
                    up = false;
                }
                at = Some(h.at.extend(over));
                continue;
            }
            Step::Wear(_) => {
                out.push(*s);
                continue;
            }
            Step::Go(m) => m,
        };
        let Some(from) = at else {
            // (The first is a place over all.)
            up = touch(m.to);
            out.push(if up { go(m.to.truncate().extend(over), For::Rapid, 0.0) } else { *s });
            at = Some(m.to);
            continue;
        };
        at = Some(m.to);
        let low = from.z.min(m.to.z) < highest;
        let line = if let How::Arc { center, cw } = m.how { bent(from, m.to, center, cw, 0.005) } else { vec![m.to] };
        // Its places near each other, and which of them are too near.
        let mut way = vec![from];
        for p in &line {
            let a = *way.last().unwrap();
            let k = if low { (a.distance(*p) / 0.5).ceil().max(1.0) as usize } else { 1 };
            way.extend((1..=k).map(|i| a.lerp(*p, i as f64 / k as f64)));
        }
        let bad: Vec<bool> = way.iter().map(|p| p.z < highest && touch(*p)).collect();
        let down = |out: &mut Vec<Step>, p: DVec3| {
            out.push(go(p.truncate().extend(over), For::Rapid, 0.0));
            if p.z < over - 1e-9 {
                out.push(go(p, if m.why == For::Rapid { For::Rapid } else { For::Plunge }, if m.why == For::Rapid { 0.0 } else { plunge }));
            }
        };
        if bad.iter().all(|b| !b) {
            if up && m.why == For::Rapid {
                down(&mut out, m.to);
            } else {
                if up { down(&mut out, from) }
                out.push(*s);
            }
            up = false;
            continue;
        }
        let mut i = 0;
        while i < way.len() {
            if bad[i] {
                if !up {
                    let p = way[i.saturating_sub(1)];
                    out.push(go(p.truncate().extend(over), For::Rapid, 0.0));
                }
                up = true;
                i += 1;
                continue;
            }
            // As far as it goes on free.
            let end = (i..way.len()).take_while(|j| !bad[*j]).last().unwrap();
            if end > i {
                if up { down(&mut out, way[i]) }
                up = false;
                let to = if line.len() == 1 { i + (end - i).max(1) - 1 } else { i };
                out.extend(way[to + 1..=end].iter().map(|p| go(*p, m.why, m.feed)));
            }
            i = end + 1;
        }
    }
    if up && let Some(p) = at {
        out.push(go(p.truncate().extend(over), For::Rapid, 0.0));
    }
    found.holes = holes;
    *steps = out;
    found
}
