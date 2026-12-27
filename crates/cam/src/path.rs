//! What a tool does, step by step, in the setup's own space: the way for
//! every machine, to be looked at, tried on the stock and written out.

use crate::area::thin3;
use glam::{DVec2, DVec3};
use mendy_document::cam::{Coolant, OpKind};

/// What a move is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// Over everything, as fast as it goes.
    Rapid,
    /// Down into the material.
    Plunge,
    /// On to the cut and off it.
    Lead,
    Cut,
    /// From one cut to the next, through what is cut away already.
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Line,
    /// About a centre, seen from above; as long as less than a whole turn, or
    /// a whole one when it ends where it began. Z changes evenly.
    Arc { center: DVec2, cw: bool },
    /// So far along for each turn of the spindle (lathe threads).
    Thread(f64),
    /// A line, while the tool turns evenly: at its end it goes up this way.
    Lean(DVec3),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub to: DVec3,
    pub how: How,
    pub why: For,
    /// mm/min; 0 for rapids.
    pub feed: f64,
}

/// A hole, made as the machine knows best.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hole {
    pub at: DVec2,
    /// Where it begins to feed, and how deep it goes.
    pub from: f64,
    pub to: f64,
    pub peck: f64,
    pub dwell: f64,
    pub feed: f64,
    /// Tapped with this pitch; reamed holes are left at the feed.
    pub tap: Option<(f64, bool)>,
    pub ream: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Go(Move),
    Hole(Hole),
    /// From the next move on the control corrects the wear of the tool, with
    /// the tool on the left (true) or right of its way; None: no longer.
    Wear(Option<bool>),
}

#[derive(Clone, Debug)]
pub struct Path {
    pub name: String,
    pub kind: OpKind,
    /// Which operation of the setup.
    pub op: usize,
    pub tool: u32,
    pub rpm: f64,
    pub ccw: bool,
    pub coolant: Coolant,
    pub steps: Vec<Step>,
    /// What one should know about it.
    pub notes: Vec<String>,
}

impl Path {
    /// Does the tool lean on the way?
    pub fn leans(&self) -> bool {
        self.steps.iter().any(|s| matches!(s, Step::Go(Move { how: How::Lean(_), .. })))
    }

    /// All as plain moves, holes too, from where the tool is.
    pub fn moves(&self, mut at: DVec3) -> Vec<(DVec3, Move)> {
        let mut out = vec![];
        for s in &self.steps {
            match s {
                Step::Go(m) => {
                    out.push((at, *m));
                    at = m.to;
                }
                Step::Hole(h) => for m in drilled(h, at.z) {
                    out.push((at, m));
                    at = m.to;
                },
                Step::Wear(_) => {}
            }
        }
        out
    }
}

/// A hole as single moves, with the tool over it at `over`.
pub fn drilled(h: &Hole, over: f64) -> Vec<Move> {
    let go = |z: f64, why: For, feed: f64| Move { to: h.at.extend(z), how: How::Line, why, feed };
    let mut v = vec![go(over, For::Rapid, 0.0), go(h.from, For::Rapid, 0.0)];
    if h.tap.is_some() || h.ream {
        v.extend([go(h.to, For::Plunge, h.feed), go(h.from, For::Link, h.feed)]);
    } else if h.peck > 0.0 && h.peck < h.from - h.to {
        let mut z = h.from;
        while z > h.to + 1e-9 {
            if z < h.from {
                v.push(go((z + 0.5).min(h.from), For::Rapid, 0.0));
            }
            z = (z - h.peck).max(h.to);
            v.push(go(z, For::Plunge, h.feed));
            v.push(go(h.from, For::Rapid, 0.0));
        }
    } else {
        v.push(go(h.to, For::Plunge, h.feed));
    }
    v.push(go(over, For::Rapid, 0.0));
    v
}

/// Puts a path together: feeds, going over things, arcs.
pub struct Pen {
    pub steps: Vec<Step>,
    pub at: Option<DVec3>,
    /// Over all things.
    pub over: f64,
    pub feed: f64,
    pub plunge: f64,
    pub tol: f64,
}

impl Pen {
    pub fn new(over: f64, feed: f64, plunge: f64, tol: f64) -> Pen {
        Pen { steps: vec![], at: None, over, feed, plunge, tol: tol.clamp(0.001, 0.2) }
    }

    fn push(&mut self, to: DVec3, how: How, why: For, feed: f64) {
        if self.at.is_some_and(|a| a.distance(to) < 1e-6) && how == How::Line {
            return;
        }
        self.steps.push(Step::Go(Move { to, how, why, feed: if why == For::Rapid { 0.0 } else { feed } }));
        self.at = Some(to);
    }

    pub fn rapid(&mut self, to: DVec3) {
        self.push(to, How::Line, For::Rapid, 0.0);
    }

    pub fn line(&mut self, to: DVec3, why: For) {
        let feed = if why == For::Plunge { self.plunge } else if why == For::Link { self.feed * 1.5 } else { self.feed };
        self.push(to, How::Line, why, feed);
    }

    pub fn arc(&mut self, to: DVec3, center: DVec2, cw: bool, why: For) {
        self.push(to, How::Arc { center, cw }, why, if why == For::Plunge { self.plunge } else { self.feed });
    }

    pub fn thread(&mut self, to: DVec3, pitch: f64, feed: f64) {
        self.push(to, How::Thread(pitch), For::Cut, feed);
    }

    /// Up, and over to a place.
    pub fn hop(&mut self, to: DVec2) {
        self.up();
        self.rapid(to.extend(self.over));
    }

    pub fn up(&mut self) {
        if let Some(a) = self.at.filter(|a| a.z < self.over - 1e-9) {
            self.rapid(a.truncate().extend(self.over));
        }
    }

    pub fn hole(&mut self, h: Hole) {
        self.steps.push(Step::Hole(h));
        self.at = Some(h.at.extend(self.over));
    }

    /// Along points it is at the first of (or goes to in a line), as lines
    /// and arcs.
    pub fn along(&mut self, l: &[DVec3], why: For) {
        for (to, how) in arcs(l, self.tol) {
            match how {
                How::Arc { center, cw } => self.arc(to, center, cw, why),
                _ => self.line(to, why),
            }
        }
    }
}

/// Points as lines, and arcs where they lie on one at a single height.
pub fn arcs(l: &[DVec3], tol: f64) -> Vec<(DVec3, How)> {
    let mut out = vec![];
    let l = &same_out(l);
    let mut i = 0;
    if let Some(f) = l.first() {
        out.push((*f, How::Line));
    }
    while i + 1 < l.len() {
        let mut best = None;
        if i + 3 < l.len() && (l[i + 1].z - l[i].z).abs() < 1e-9 {
            // As far as the same circle goes, first in leaps.
            let (mut j, mut step) = (i + 3, 1);
            while j < l.len() {
                match circle(&l[i..=j], tol) {
                    Some(c) => {
                        best = Some((j, c));
                        step *= 2;
                        if j + 1 == l.len() {
                            break;
                        }
                        j = (j + step).min(l.len() - 1);
                    }
                    None => {
                        let Some((good, _)) = best else { break };
                        if j <= good + 1 {
                            break;
                        }
                        j = good + (j - good) / 2;
                        step = 1;
                    }
                }
            }
        }
        match best {
            Some((j, (center, cw))) => {
                out.push((l[j], How::Arc { center, cw }));
                i = j;
            }
            None => {
                out.push((l[i + 1], How::Line));
                i += 1;
            }
        }
    }
    // Straight runs without the points between.
    let mut kept: Vec<(DVec3, How)> = vec![];
    let mut run: Vec<DVec3> = vec![];
    let flush = |run: &mut Vec<DVec3>, kept: &mut Vec<(DVec3, How)>| {
        let t = thin3(run, tol * 0.5);
        let skip = usize::from(!kept.is_empty());
        kept.extend(t.into_iter().skip(skip).map(|p| (p, How::Line)));
        run.clear();
    };
    for (p, h) in out {
        if h == How::Line {
            run.push(p);
        } else {
            flush(&mut run, &mut kept);
            kept.push((p, h));
            run.push(p);
        }
    }
    flush(&mut run, &mut kept);
    kept
}

fn same_out(l: &[DVec3]) -> Vec<DVec3> {
    let mut v: Vec<DVec3> = vec![];
    for p in l {
        if v.last().is_none_or(|q| q.distance(*p) > 1e-6) {
            v.push(*p);
        }
    }
    v
}

/// The circle all points and the lines between them lie on, less than 300
/// degrees of it.
fn circle(l: &[DVec3], tol: f64) -> Option<(DVec2, bool)> {
    let z = l[0].z;
    let (a, b, c) = (l[0].truncate(), l[l.len() / 2].truncate(), l[l.len() - 1].truncate());
    let (u, v) = (b - a, c - a);
    let d = 2.0 * u.perp_dot(v);
    if d.abs() < 1e-9 {
        return None;
    }
    let (uu, vv) = (u.length_squared(), v.length_squared());
    let m = a + DVec2::new(v.y * uu - u.y * vv, u.x * vv - v.x * uu) / d;
    let r = m.distance(a);
    if !(0.05..5000.0).contains(&r) {
        return None;
    }
    let cw = d < 0.0;
    let mut swept = 0.0;
    for w in l.windows(2) {
        let (p, q) = (w[0].truncate() - m, w[1].truncate() - m);
        // (On the circle itself; between them the line is a little inside.)
        let t = p.perp_dot(q).atan2(p.dot(q));
        if (w[1].z - z).abs() > 1e-9 || (q.length() - r).abs() > tol * 0.4 || ((p + q).length() / 2.0 - r).abs() > tol || (t < 0.0) != cw || t.abs() > 1.0 {
            return None;
        }
        swept += t.abs();
    }
    (swept < 5.2).then_some((m, cw))
}

/// Points along an arc, but the first.
pub fn bent(from: DVec3, to: DVec3, center: DVec2, cw: bool, tol: f64) -> Vec<DVec3> {
    let (p, q) = (from.truncate() - center, to.truncate() - center);
    let r = p.length();
    let mut t = p.perp_dot(q).atan2(p.dot(q));
    if cw && t >= -1e-9 {
        t -= std::f64::consts::TAU;
    } else if !cw && t <= 1e-9 {
        t += std::f64::consts::TAU;
    }
    let each = 2.0 * (1.0 - (tol / r.max(tol)).min(1.0)).acos();
    let n = ((t.abs() / each.max(0.002)).ceil() as usize).max(1);
    (1..=n).map(|i| {
        let k = i as f64 / n as f64;
        if i == n { to } else { (center + DVec2::from_angle(t * k).rotate(p)).extend(from.z + (to.z - from.z) * k) }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arcs_are_found_again() {
        // A slot: two straights and two half circles.
        let mut l = vec![];
        for i in 0..=60 { let a = i as f64 / 60.0 * std::f64::consts::PI - std::f64::consts::FRAC_PI_2; l.push(DVec3::new(20.0 + 5.0 * a.cos(), 5.0 * a.sin(), -1.0)); }
        for i in 0..=60 { let a = i as f64 / 60.0 * std::f64::consts::PI + std::f64::consts::FRAC_PI_2; l.push(DVec3::new(5.0 * a.cos(), 5.0 * a.sin(), -1.0)); }
        l.push(l[0]);
        let a = arcs(&l, 0.01);
        assert_eq!(a.len(), 5, "{a:?}");
        let How::Arc { center, cw } = a[1].1 else { panic!("{a:?}") };
        assert!(center.distance(DVec2::new(20.0, 0.0)) < 1e-6 && !cw);
        let b = bent(a[0].0, a[1].0, center, cw, 0.001);
        assert!(b.iter().any(|p| p.x > 24.99) && *b.last().unwrap() == a[1].0);
    }

    #[test]
    fn pecks() {
        let h = Hole { at: DVec2::ZERO, from: 1.0, to: -9.0, peck: 4.0, dwell: 0.0, feed: 100.0, tap: None, ream: false };
        let z: Vec<f64> = drilled(&h, 10.0).iter().filter(|m| m.why == For::Plunge).map(|m| m.to.z).collect();
        assert_eq!(z, [-3.0, -7.0, -9.0]);
    }
}
