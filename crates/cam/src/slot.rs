//! Slots, and what stands between two walls: cut in loops that always bite
//! the same, with a fast way back.

use crate::area::{Area, Rim};
use crate::clear::{self, strips};
use crate::flat::{around, beside_line, open_way, reach, steps};
use crate::path::For;
use crate::shape::Cutter;
use crate::{Work, n};
use glam::{DVec2, DVec3};
use mendy_document::cam::{Entry, OpKind, Pattern};
use std::f64::consts::{PI, TAU};

/// The middle of a slot from one end to the other, and half of its width at
/// each place, both for the middle of the tool.
struct Lane {
    mid: Vec<DVec2>,
    half: Vec<f64>,
    ring: bool,
    /// Its walls, in which the tool's middle must stay.
    inner: Area,
    top: f64,
    bottom: f64,
}

/// So many points at even distances, with both ends.
fn even(l: &[DVec2], count: usize) -> Vec<DVec2> {
    let mut sum = vec![0.0];
    for w in l.windows(2) {
        sum.push(sum[sum.len() - 1] + w[0].distance(w[1]));
    }
    let all = sum[sum.len() - 1];
    let mut i = 0;
    (0..count).map(|k| {
        let s = all * k as f64 / (count - 1).max(1) as f64;
        while i + 2 < l.len() && sum[i + 1] < s {
            i += 1;
        }
        let d = sum[i + 1] - sum[i];
        l[i].lerp(l[i + 1], if d > 0.0 { ((s - sum[i]) / d).clamp(0.0, 1.0) } else { 0.0 })
    }).collect()
}

fn long(l: &[DVec2]) -> f64 {
    l.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// So much less of a line at its end, as far as it is longer than that.
fn cut_back(l: &mut Vec<DVec2>, mut by: f64) {
    while l.len() > 1 {
        let k = l.len();
        let d = l[k - 1].distance(l[k - 2]);
        if d > by {
            let u = (l[k - 2] - l[k - 1]) / d;
            l[k - 1] += u * by;
            return;
        }
        if k == 2 {
            return;
        }
        by -= d;
        l.pop();
    }
}

/// The middle line of a floor that is as wide all along, and its width.
pub fn spine(a: &Area) -> Option<(Vec<DVec2>, f64)> {
    let (lo, hi) = a.bounds()?;
    let (mut x, mut y) = (0.0, (hi - lo).min_element() / 2.0 + 1e-3);
    for _ in 0..30 {
        let m = (x + y) / 2.0;
        if a.grow(-m).empty() { y = m } else { x = m }
    }
    let rho = x;
    let thin = a.grow(-rho * 0.985);
    let l = thin.loops().max_by(|a, b| long(a).total_cmp(&long(b)))?;
    let l: Vec<DVec2> = l.iter().chain(&l[..1]).copied().collect();
    let k = 240;
    let p = even(&l, k + 1);
    // Its two ends: from there both halves lie on each other.
    let at = |i: usize| p[i % k];
    let off = |i: usize| (0..=12).map(|j| { let d = j * k / 24; at(i + d).distance(at(i + k - d)) }).sum::<f64>();
    let i = (0..k).min_by(|a, b| off(*a).total_cmp(&off(*b)))?;
    let mid: Vec<DVec2> = (0..=k / 2).map(|d| (at(i + d) + at(i + k - d)) / 2.0).collect();
    let mut mid = crate::area::thin(&mid, 0.004);
    // (At a square end it runs into a corner of the thin area, and that went
    // on by so much too: its last bit is made straight.)
    for _ in 0..2 {
        mid.reverse();
        cut_back(&mut mid, 0.06 * rho);
        let k = mid.len();
        if k > 1 {
            let u = (mid[k - 1] - mid[k - 2]).normalize_or_zero();
            mid[k - 1] += u * 0.045 * rho;
        }
    }
    if long(&mid) < 0.3 * rho || a.minus(&Area::along(&mid, rho * 1.02)).size() > 0.3 * rho * rho * 4.0 {
        return None;
    }
    Some((mid, rho * 2.0))
}

/// How deep: as asked, or as the part is along a line.
fn floor(w: &Work, l: &[DVec2], z: f64, half: f64) -> Result<f64, String> {
    if let Some(d) = w.op.depth {
        return Ok(z - d);
    }
    let c = Cutter::flat((half * 0.9).max(0.05));
    let deep: Vec<Option<f64>> = even(l, 40).into_iter().map(|p| w.part.drop(p, &c)).collect();
    let most = deep.iter().flatten().copied().fold(f64::MIN, f64::max);
    if most >= z - 1e-3 {
        return Err("The part has no slot there. Give a depth, or select the floor of the slot.".into());
    }
    Ok(if most == f64::MIN { w.part.lo.z - w.op.through } else { most + w.op.leave_floor })
}

/// Longer at an end behind which no wall of the part stands.
fn longer(mid: &mut Vec<DVec2>, walls: &Rim, reach: f64, by: f64) {
    for _ in 0..2 {
        mid.reverse();
        let k = mid.len();
        let u = (mid[k - 1] - mid[k - 2]).normalize_or_zero();
        let end = mid[k - 1];
        if (1..=6).all(|i| { let p = end + u * reach * (i as f64 / 6.0) * 1.05; !walls.has(p) }) {
            mid.push(end + u * by);
        }
    }
}

fn lanes(w: &mut Work) -> Result<Vec<Lane>, String> {
    let mut out = vec![];
    let r = w.r + w.op.leave;
    let small = |wide: f64, w: &Work| format!("A {} mm tool does not fit in there: it is {} mm wide{}.", n(w.tool.diameter), n((wide * 100.0).round() / 100.0), if w.op.leave > 0.0 { ", less what is left on the walls" } else { "" });
    for (a, z) in w.sight.floors.clone() {
        let Some((mut mid, wide)) = spine(&a) else { return Err("That floor is no slot: it is not as wide all along. Use Pocket.".into()) };
        let walls = w.part.above(z);
        if wide / 2.0 - r < -0.01 {
            return Err(small(wide, w));
        }
        longer(&mut mid, &walls.rim(), wide / 2.0, wide / 2.0 + w.r + 1.0);
        let half = (wide / 2.0 - r).max(0.0);
        let inner = Area::along(&mid, half.max(1e-3)).minus(&walls.grow(r - 2e-3));
        out.push(Lane { half: vec![half; mid.len()], mid, ring: false, inner, top: w.top, bottom: z - w.op.depth.unwrap_or(0.0) + w.op.leave_floor });
    }
    let lines: Vec<Vec<DVec3>> = w.sight.lines.clone();
    let flat = |l: &[DVec3]| -> Vec<DVec2> { crate::area::thin(&l.iter().map(|p| p.truncate()).collect::<Vec<_>>(), 1e-4) };
    let high = |l: &[DVec3]| l.iter().map(|p| p.z).fold(f64::MIN, f64::max);
    if w.op.kind == OpKind::SlotMill {
        for l in &lines {
            let mut mid = flat(l);
            if mid.len() < 2 {
                continue;
            }
            let wide = if w.op.width > 0.0 { w.op.width } else { w.tool.diameter + 2.0 * w.op.leave };
            if wide / 2.0 - r < -0.01 {
                return Err(small(wide, w));
            }
            let ring = mid.len() > 3 && mid[0].distance(mid[mid.len() - 1]) < 1e-6;
            let bottom = floor(w, &mid, high(l), wide / 2.0)?;
            let half = (wide / 2.0 - r).max(0.0);
            let walls = w.part.above(bottom);
            if !ring {
                longer(&mut mid, &walls.rim(), wide / 2.0, w.r + 1.0);
            }
            let inner = Area::along(&mid, half.max(1e-3));
            let ok = inner.minus(&walls.grow(w.r - 0.02));
            if ok.size() < 0.97 * inner.size() {
                return Err("The part itself is in the way: this would cut into it. Model the slot in the part, or make this one narrower.".into());
            }
            out.push(Lane { half: vec![half; mid.len()], mid, ring, inner: ok, top: w.top, bottom });
        }
    } else if !lines.is_empty() {
        let open: Vec<&Vec<DVec3>> = lines.iter().filter(|l| l.len() > 1 && l[0].distance(l[l.len() - 1]) > 1e-6).collect();
        let (a, mut b, z) = match open[..] {
            [a, b] => (flat(a), flat(b), high(a).max(high(b))),
            [a] => {
                if w.op.width < w.tool.diameter + 2.0 * w.op.leave - 0.01 {
                    return Err(format!("One wall alone needs a width of cut of {} mm or more; or select the wall across from it too.", n(w.tool.diameter + 2.0 * w.op.leave)));
                }
                // On its side that is free.
                let (l, z) = (flat(a), high(a));
                let deep = w.op.depth.map_or(z - 0.05, |d| z - d);
                let walls = w.part.above(deep.min(z - 0.05)).rim();
                let into = |right: bool| { let s = beside_line(&l, w.r * 0.5, right); even(&s, 20).iter().filter(|p| walls.has(**p)).count() };
                let right = into(true) < into(false);
                let b = beside_line(&l, w.op.width, right);
                if b.len() < 2 {
                    return Err("That line bends too much for so wide a cut.".into());
                }
                (l, b, z)
            }
            _ => return Err("Select the lines of two walls (two open chains of edges or sketch lines), or of one with a width of cut.".into()),
        };
        if a[0].distance(b[0]) + a[a.len() - 1].distance(b[b.len() - 1]) > a[0].distance(b[b.len() - 1]) + a[a.len() - 1].distance(b[0]) {
            b.reverse();
        }
        let k = ((long(&a).max(long(&b)) / (0.25 * w.r)).ceil() as usize).clamp(8, 4000);
        let (a, b) = (even(&a, k), even(&b, k));
        let mut mid: Vec<DVec2> = a.iter().zip(&b).map(|(a, b)| (*a + *b) / 2.0).collect();
        // As near as either wall is: the lines may slant to each other.
        let far = |l: &[DVec2], p: DVec2| l.windows(2).map(|e| crate::area::onto([e[0], e[1]], p).distance(p)).fold(f64::MAX, f64::min);
        let mut half: Vec<f64> = crate::many(k, |i| far(&a, mid[i]).min(far(&b, mid[i])) - r);
        let least = half.iter().copied().fold(f64::MAX, f64::min);
        if least < 0.05 * w.r {
            return Err(small((least + r) * 2.0, w));
        }
        let bottom = floor(w, &mid, z, least + r)?;
        let walls = w.part.above(bottom);
        let was = (mid.len(), mid[0]);
        let more = half[0].max(half[k - 1]) + 2.0 * w.r + 1.0;
        longer(&mut mid, &walls.rim(), more, more);
        // (Which of its ends grew.)
        if mid[0] != was.1 {
            half.insert(0, half[0]);
        }
        if mid.len() > half.len() {
            half.push(half[half.len() - 1]);
        }
        let ends = [(mid[1] - mid[0]).normalize_or_zero(), (mid[mid.len() - 1] - mid[mid.len() - 2]).normalize_or_zero()];
        let stretch = |l: &[DVec2]| -> Vec<DVec2> { std::iter::once(l[0] - ends[0] * 1e3).chain(l.iter().copied()).chain([l[l.len() - 1] + ends[1] * 1e3]).collect() };
        let (a, b) = (stretch(&a), stretch(&b));
        let ring: Vec<DVec2> = a.iter().copied().chain(b.iter().rev().copied()).collect();
        let inner = Area::of(&[ring]).minus(&Area::along(&a, r - 2e-3)).minus(&Area::along(&b, r - 2e-3)).minus(&walls.grow(w.r - 2e-3));
        out.push(Lane { mid, half, ring: false, inner, top: w.top, bottom });
    }
    if out.is_empty() {
        return Err(if w.op.kind == OpKind::SlotMill { "Select the floors of slots, or lines along their middle." } else { "Select the lines of two walls, or the floor between them." }.into());
    }
    Ok(out)
}

pub fn slot(w: &mut Work) -> Result<(), String> {
    let all = lanes(w)?;
    let count = all.len();
    let block = w.block.area();
    let solid = block.rim();
    for (i, l) in all.into_iter().enumerate() {
        if (w.tell)(i as f64 / count as f64) {
            return Err("Stopped.".into());
        }
        if l.top - l.bottom < 1e-4 {
            continue;
        }
        reach(w, l.bottom)?;
        let levels = steps(l.top, l.bottom, w.op.step_down);
        let least = l.half.iter().copied().fold(f64::MAX, f64::min);
        if least < 0.05 * w.r {
            // As wide as the tool: once along its middle.
            let some = w.levels(&l.mid, None, &levels);
            if !some.is_empty() {
                open_way(w, &l.mid, &some);
            }
            continue;
        }
        let rim = l.inner.rim();
        if w.op.kind == OpKind::SlotMill && w.op.pattern != Pattern::Adaptive {
            let h = w.how();
            for (from, to) in levels {
                let want = w.wanted(&l.inner, &Area::along(&l.mid, least + w.r), Some(&rim), to);
                if want.empty() {
                    continue;
                }
                let s = strips(&want.area, &h, &want.stock, w.tell)?;
                clear::level(&mut w.pen, &s, &rim, &want.stock.rim(), &h, from, to);
                w.skim(&want.ways, &rim, &want.stock.rim(), from, to);
            }
            continue;
        }
        let mut some = false;
        for (from, to) in levels {
            some |= loops(w, &l, &rim, &solid, from, to)?;
        }
        if some && w.op.finish {
            for ring in l.inner.loops() {
                // (Of an open end only the walls, not the way across.)
                let ring = if w.op.climb { ring } else { ring.into_iter().rev().collect() };
                around(w, &ring, &[(l.top, l.bottom)], &|p| rim.has(p), Entry::Plunge, 0.0);
            }
        }
    }
    if w.pen.steps.is_empty() { Err(crate::EMPTY.into()) } else { Ok(()) }
}

/// Loop after loop along a lane at one height: half a circle through the
/// material, and straight back behind it.
fn loops(w: &mut Work, l: &Lane, rim: &Rim, solid: &Rim, top: f64, z: f64) -> Result<bool, String> {
    let step = (w.op.step_over * w.tool.diameter).clamp(0.02 * w.r, w.r);
    // It begins where it is open.
    let free = |p: DVec2| !solid.has(p) && solid.nearest(p, w.r + 0.05).is_none();
    let back = !l.ring && !free(l.mid[0]) && free(l.mid[l.mid.len() - 1]);
    let (mut mid, mut half) = (l.mid.clone(), l.half.clone());
    if back {
        mid.reverse();
        half.reverse();
    }
    let all = long(&mid);
    let k = (all / step).ceil().max(1.0) as usize + 1;
    let p = even(&mid, k);
    let wide = {
        // Its width at each of them, by how far along they are.
        let mut sum = vec![0.0];
        for e in mid.windows(2) {
            sum.push(sum[sum.len() - 1] + e[0].distance(e[1]));
        }
        move |i: usize| {
            let s = all * i as f64 / (k - 1).max(1) as f64;
            let j = sum.partition_point(|x| *x < s).clamp(1, sum.len() - 1);
            let d = sum[j] - sum[j - 1];
            half[j - 1] + (half[j] - half[j - 1]) * if d > 0.0 { (s - sum[j - 1]) / d } else { 0.0 }
        }
    };
    let side = if w.op.climb { 1.0 } else { -1.0 };
    let ahead = |i: usize| {
        let (a, b) = if l.ring { (p[(i + k - 2) % (k - 1)], p[(i + 1) % (k - 1)]) } else { (p[i.saturating_sub(1)], p[(i + 1).min(k - 1)]) };
        (b - a).normalize_or(DVec2::X)
    };
    // Kept off the walls where they come closer.
    let held = |q: DVec2| if rim.has(q) { q } else { rim.nearest(q, 2.0 * w.r + 1.0).map_or(q, |n| n.1) };
    let arc = |i: usize| -> Vec<DVec2> {
        let (c, u, h) = (p[i], ahead(i), wide(i).max(1e-3));
        let m = ((PI * h / 0.25).ceil() as usize).clamp(12, 60);
        (0..=m).map(|j| held(c + DVec2::from_angle(side * (j as f64 / m as f64 - 0.5) * PI).rotate(u) * h)).collect()
    };
    let lift = (z + 0.2).min(top);
    let fast = w.pen.feed * (w.op.back_feed / 100.0).clamp(0.2, 10.0);
    let mut on = false;
    let mut some = false;
    for i in 0..k {
        if i % 64 == 0 && (w.tell)(0.5) {
            return Err("Stopped.".into());
        }
        let way = arc(i);
        if !w.meets(&way, None, z) {
            on = false;
            continue;
        }
        some = true;
        let (c, h) = (p[i], wide(i));
        if !on {
            // Down behind it: beside the block, in what is gone, or in a helix.
            let from = (top + 0.5).min(w.pen.over);
            let gone = i > 0 && w.begun.is_some() && !w.meets(&arc(i - 1), None, z);
            let start = if gone { p[i - 1] } else { c };
            w.pen.hop(start);
            w.pen.rapid(start.extend(from));
            if free(start) || gone {
                w.pen.line(start.extend(z), For::Plunge);
            } else {
                let h = rim.nearest(c, h + 0.1).map_or(h, |n| h.min(n.1.distance(c)));
                let small = h.min(w.r * 0.8);
                let rise = w.how().ramp.max(0.005);
                let turns = ((from - z) / (TAU * small * rise)).ceil().max(1.0) as usize;
                let q = c + DVec2::X * small;
                w.pen.line(q.extend(from), For::Lead);
                for t in 1..=turns {
                    w.pen.arc(q.extend(from + (z - from) * t as f64 / turns as f64), c, !w.op.climb, For::Plunge);
                }
                w.pen.arc(q.extend(z), c, !w.op.climb, For::Cut);
                // Wider ring by ring until the loops fit.
                let rings = ((h - small) / step).ceil() as usize;
                for t in 1..=rings {
                    let q = c + DVec2::X * (small + (h - small) * t as f64 / rings as f64);
                    if rim.has(q) || t < rings {
                        w.pen.line(q.extend(z), For::Cut);
                        w.pen.arc(q.extend(z), c, !w.op.climb, For::Cut);
                    }
                }
            }
            w.pen.line(way[0].extend(z), For::Lead);
        } else {
            // Behind what is cut, a hair over the floor.
            let a = w.pen.at.unwrap().truncate();
            let was = std::mem::replace(&mut w.pen.feed, fast / 1.5);
            w.pen.line(a.extend(lift), For::Link);
            w.pen.line(way[0].extend(lift), For::Link);
            w.pen.feed = was;
            w.pen.line(way[0].extend(z), For::Lead);
        }
        w.pen.along(&way.iter().map(|p| p.extend(z)).collect::<Vec<_>>(), For::Cut);
        on = true;
    }
    w.pen.up();
    Ok(some)
}
