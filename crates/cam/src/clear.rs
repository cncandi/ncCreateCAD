//! Areas cleared at one height: in rings, in lines, or adaptively, and how
//! the tool gets down to them.

use crate::Tell;
use crate::area::{Area, Rim, thin};
use crate::path::{For, Pen};
use glam::DVec2;
use mendy_document::cam::{Entry, Pattern};

/// A way at one height.
#[derive(Clone, Debug)]
pub struct Strip {
    pub pts: Vec<DVec2>,
    pub closed: bool,
    /// To get there: the way before it is cut away already.
    pub link: bool,
    /// It has to go down here itself, in a helix of this radius.
    pub helix: f64,
}

impl Strip {
    pub fn new(pts: Vec<DVec2>, closed: bool) -> Strip {
        Strip { pts, closed, link: false, helix: 0.0 }
    }
}

#[derive(Clone, Copy)]
pub struct How {
    pub r: f64,
    /// Between the ways, mm.
    pub over: f64,
    pub pattern: Pattern,
    pub climb: bool,
    pub entry: Entry,
    /// Rise by way.
    pub ramp: f64,
    /// Degrees.
    pub angle: f64,
    pub tol: f64,
}

/// The ways that clear all within `r` of an area for the tool's middle.
/// `block`: where there is material at all.
pub fn strips(a: &Area, h: &How, block: &Area, tell: Tell) -> Result<Vec<Strip>, String> {
    let mut out = match h.pattern {
        Pattern::Offset => {
            let mut v = vec![];
            for s in &a.0 {
                rings(&Area(vec![s.clone()]), h, 0, &mut v);
            }
            v
        }
        Pattern::Zigzag => {
            let mut v = zigzag(a, h);
            v.extend(a.loops().map(|l| Strip::new(l, true)));
            v
        }
        Pattern::Adaptive => {
            let mut v = crate::adaptive::ways(a, h, block, tell)?;
            v.extend(a.loops().map(|l| Strip::new(l, true)));
            v
        }
    };
    out.retain(|s| s.pts.len() > 1);
    for s in &mut out {
        if s.closed {
            // (They come with what is cut on their right: climbing.)
            if !h.climb {
                s.pts.reverse();
            }
            s.pts = rounded_off(&s.pts, h.tol * 0.3);
        }
    }
    Ok(out)
}

/// A closed line without points that do nothing.
fn rounded_off(l: &[DVec2], tol: f64) -> Vec<DVec2> {
    if l.len() < 8 {
        return l.to_vec();
    }
    let half = l.len() / 2;
    let mut a = thin(&l[..=half], tol);
    let b: Vec<DVec2> = l[half..].iter().copied().chain([l[0]]).collect();
    let b = thin(&b, tol);
    a.extend(&b[1..b.len() - 1]);
    a
}

/// From the middle of a shape out to its rim.
fn rings(a: &Area, h: &How, deep: usize, out: &mut Vec<Strip>) {
    let inner = a.grow(-h.over);
    if deep < 5000 {
        for s in &inner.0 {
            rings(&Area(vec![s.clone()]), h, deep + 1, out);
        }
    }
    // What neither ring gets to: corners, and the last bit in the middle.
    let r = h.r * 0.98;
    let left = a.grow(-r).minus(&inner.grow(r));
    for s in left.0 {
        let s = Area(vec![s]);
        if s.size() > 1e-3 * h.r * h.r {
            out.extend(s.loops().map(|l| Strip::new(l, true)));
        }
    }
    out.extend(a.loops().map(|l| Strip::new(l, true)));
}

/// Lines side by side, there and back.
fn zigzag(a: &Area, h: &How) -> Vec<Strip> {
    let rot = DVec2::from_angle(-h.angle.to_radians());
    let back = DVec2::from_angle(h.angle.to_radians());
    let turned = Area(a.0.iter().map(|s| s.iter().map(|l| l.iter().map(|p| { let q = rot.rotate(DVec2::new(p[0], p[1])); [q.x, q.y] }).collect()).collect()).collect());
    let rim = turned.rim();
    let mut left: Vec<[DVec2; 2]> = rows(&turned, h.over);
    let mut out: Vec<Strip> = vec![];
    let mut at: Option<DVec2> = None;
    while !left.is_empty() {
        // The nearest end, those that can be gone to straight first.
        let far = |p: DVec2| at.map_or(p.y * 1e3 + p.x, |a| a.distance(p));
        let ends = left.iter().enumerate().flat_map(|(i, s)| [(i, false, s[0]), (i, true, s[1])]);
        let near = ends.clone().filter(|e| at.is_some_and(|a| a.distance(e.2) < 6.0 * h.over.max(h.r) && rim.sees(a, e.2))).min_by(|a, b| far(a.2).total_cmp(&far(b.2)));
        let go = near.is_some();
        let (i, flip, _) = near.or_else(|| ends.min_by(|a, b| far(a.2).total_cmp(&far(b.2)))).unwrap();
        let mut s = left.swap_remove(i);
        if flip {
            s.reverse();
        }
        at = Some(s[1]);
        match out.last_mut().filter(|_| go) {
            Some(l) => l.pts.extend(s),
            None => out.push(Strip::new(s.to_vec(), false)),
        }
    }
    for s in &mut out {
        s.pts.iter_mut().for_each(|p| *p = back.rotate(*p));
    }
    out
}

/// Where level lines, `over` apart, are within an area.
pub fn rows(a: &Area, over: f64) -> Vec<[DVec2; 2]> {
    let Some((lo, hi)) = a.bounds() else { return vec![] };
    let n = ((hi.y - lo.y) / over).ceil().max(1.0) as usize;
    let mut out = vec![];
    let loops: Vec<Vec<DVec2>> = a.loops().collect();
    for k in 0..=n {
        // (A hair within the first and the last.)
        let y = lo.y + (hi.y - lo.y) * (k as f64 / n as f64).clamp(1e-6, 1.0 - 1e-6) + 1.234e-9;
        let mut x: Vec<f64> = loops.iter().flat_map(|l| (0..l.len()).filter_map(|i| {
            let (p, q) = (l[i], l[(i + 1) % l.len()]);
            ((p.y > y) != (q.y > y)).then(|| p.x + (y - p.y) / (q.y - p.y) * (q.x - p.x))
        })).collect();
        x.sort_by(f64::total_cmp);
        out.extend(x.chunks_exact(2).map(|x| [DVec2::new(x[0], y), DVec2::new(x[1], y)]));
    }
    out
}

/// A closed line begun at the point nearest to a place.
pub fn begun(l: &[DVec2], near: DVec2) -> Vec<DVec2> {
    let i = (0..l.len()).min_by(|a, b| l[*a].distance(near).total_cmp(&l[*b].distance(near))).unwrap_or(0);
    l[i..].iter().chain(&l[..i]).copied().collect()
}

/// Cut one level: from `top`, where it is free, down to `z`.
pub fn level(pen: &mut Pen, strips: &[Strip], rim: &Rim, block: &Rim, h: &How, top: f64, z: f64) {
    // Loops one after the other, the nearest of those that are as far in.
    let mut fresh = true;
    for s in strips {
        let at = pen.at.map(|p| p.truncate());
        if s.link {
            // Over what is gone, a little off the floor.
            if let Some(a) = pen.at.filter(|_| !fresh) {
                let lift = (z + 0.2).min(top.max(z));
                pen.line(a.truncate().extend(lift), For::Link);
                for p in &s.pts {
                    pen.line(p.extend(lift), For::Link);
                }
                continue;
            }
        }
        let pts = if s.closed { begun(&s.pts, at.unwrap_or(s.pts[0])) } else { s.pts.clone() };
        let first = pts[0];
        let near = !fresh && at.is_some_and(|a| pen.at.unwrap().z <= z + 0.21 && (a.distance(first) < 1e-6 || s.helix == 0.0 && a.distance(first) < 4.0 * h.r.max(h.over) + 1.0 && rim.sees(a, first)));
        let ring: Vec<DVec2> = if s.closed { pts.iter().copied().chain([first]).collect() } else { pts.clone() };
        if near {
            pen.line(first.extend(z), For::Cut);
        } else {
            enter(pen, &ring, s, rim, block, h, top, z);
        }
        pen.along(&ring.iter().map(|p| p.extend(z)).collect::<Vec<_>>(), For::Cut);
        fresh = false;
    }
}

/// Down to the beginning of a way.
fn enter(pen: &mut Pen, way: &[DVec2], s: &Strip, rim: &Rim, block: &Rim, h: &How, top: f64, z: f64) {
    let first = way[0];
    let gap = 0.5;
    // Beside the block it goes straight down.
    let air = !block.has(first) && block.nearest(first, h.r).is_none();
    if air || top <= z + 1e-6 || h.entry == Entry::Plunge && s.helix == 0.0 {
        pen.hop(first);
        pen.rapid(first.extend((top + gap).min(pen.over)));
        pen.line(first.extend(z), For::Plunge);
        return;
    }
    // Is it free beside the material? Then down there, and in from the side.
    let free = |p: DVec2| !block.has(p) && block.nearest(p, h.r + 0.05).is_none() && rim.has(p) && rim.sees(p, first);
    if s.helix == 0.0 && let Some(p) = [0.5, 1.0, 1.5, 2.0, 3.0].iter().flat_map(|k| (0..16).map(move |i| first + DVec2::from_angle(i as f64 * std::f64::consts::PI / 8.0) * h.r * *k)).find(|p| free(*p)) {
        pen.hop(p);
        pen.rapid(p.extend((top + gap).min(pen.over)));
        pen.line(p.extend(z), For::Plunge);
        pen.line(first.extend(z), For::Lead);
        return;
    }
    let mut round = s.helix;
    if round == 0.0 && h.entry == Entry::Helix {
        round = rim.nearest(first, h.r).map_or(h.r * 0.8, |n| n.0 * 0.95).min(h.r * 0.8);
    }
    if round > h.r * 0.15 {
        // (The way goes on from the middle.)
        let p = |a: f64| first + DVec2::from_angle(a) * round;
        pen.hop(p(0.0));
        pen.rapid(p(0.0).extend((top + gap).min(pen.over)));
        let from = (top + gap).min(pen.over);
        let turns = ((from - z) / (std::f64::consts::TAU * round * h.ramp.max(0.005))).ceil().max(1.0) as usize;
        for i in 1..=turns {
            let zi = from + (z - from) * i as f64 / turns as f64;
            pen.arc(p(0.0).extend(zi), first, !h.climb, For::Plunge);
        }
        pen.arc(p(0.0).extend(z), first, !h.climb, For::Cut);
        pen.line(first.extend(z), For::Cut);
        return;
    }
    // Along the way itself, to and fro where it is open.
    pen.hop(first);
    pen.rapid(first.extend((top + gap).min(pen.over)));
    ramp(pen, way, s.closed, (top + gap).min(pen.over), z, h.ramp);
}

/// Down along a way, until `z` is reached at its first point.
pub fn ramp(pen: &mut Pen, way: &[DVec2], closed: bool, from: f64, z: f64, rise: f64) {
    let long: f64 = way.windows(2).map(|w| w[0].distance(w[1])).sum();
    if long < 1e-3 {
        pen.line(way[0].extend(z), For::Plunge);
        return;
    }
    let rise = rise.max(0.005);
    let need = (from - z) / rise;
    // A round trip each time.
    let trip: Vec<DVec2> = if closed { way.to_vec() } else {
        // (No further than needed.)
        let mut l = vec![way[0]];
        let mut sum = 0.0;
        for w in way.windows(2) {
            let d = w[0].distance(w[1]);
            if sum + d >= need / 2.0 {
                l.push(w[0].lerp(w[1], ((need / 2.0 - sum) / d.max(1e-9)).clamp(0.0, 1.0)));
                break;
            }
            l.push(w[1]);
            sum += d;
        }
        let back: Vec<DVec2> = l.iter().rev().skip(1).copied().collect();
        l.into_iter().chain(back).collect()
    };
    let once: f64 = trip.windows(2).map(|w| w[0].distance(w[1])).sum();
    let times = (need / once).ceil().max(1.0);
    let all = once * times;
    let mut s = 0.0;
    for _ in 0..times as usize {
        for w in trip.windows(2) {
            s += w[0].distance(w[1]);
            pen.line(w[1].extend(from + (z - from) * (s / all).min(1.0)), For::Plunge);
        }
    }
    pen.line(way[0].extend(z), For::Plunge);
}
