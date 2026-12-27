//! Operations on flat floors, outlines, holes, edges and drawn lines.
//!
//! The walls are the part's own: what lies above the floor, made larger by
//! the tool, is where its middle may not go. So a wall is never cut, whoever
//! selected what.

use crate::area::{Area, Rim, onto, turn};
use crate::clear::{self, begun, strips};
use crate::path::{For, Hole, Step};
use crate::shape::Cutter;
use crate::{Work, n};
use glam::{DVec2, DVec3};
use mendy_document::cam::{Entry, OpKind, Pattern, Side, ToolKind};
use std::f64::consts::TAU;

/// From a height to the next, down to the bottom.
pub fn steps(top: f64, bottom: f64, each: f64) -> Vec<(f64, f64)> {
    let k = ((top - bottom) / each.max(0.01) - 1e-6).ceil().max(1.0) as usize;
    let z = |i: usize| top + (bottom - top) * i as f64 / k as f64;
    (0..k.min(20_000)).map(|i| (z(i), z(i + 1))).collect()
}

fn closed(l: &[DVec3]) -> bool {
    l.len() > 3 && l[0].distance(*l.last().unwrap()) < 1e-3
}

/// The closed lines that were given, as areas at their heights.
fn drawn(w: &Work) -> Vec<(Area, f64)> {
    let mut by: Vec<(f64, Vec<Vec<DVec2>>)> = vec![];
    for l in w.sight.lines.iter().filter(|l| closed(l)) {
        let z = l.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        let flat: Vec<DVec2> = l[..l.len() - 1].iter().map(|p| p.truncate()).collect();
        match by.iter_mut().find(|b| (b.0 - z).abs() < 1e-3) {
            Some(b) => b.1.push(flat),
            None => by.push((z, vec![flat])),
        }
    }
    by.into_iter().map(|(z, l)| (Area::of(&l), z)).filter(|a| !a.0.empty()).collect()
}

pub fn reach(w: &mut Work, bottom: f64) -> Result<(), String> {
    let deep = w.top.max(w.block.hi.z) - bottom;
    if w.top - bottom > w.tool.length + 1e-6 {
        return Err(format!("The tool stands out {} mm, but it has to go {} mm deep. Use a longer one.", n(w.tool.length), n(w.top - bottom)));
    }
    if deep > w.tool.flute + 1e-6 {
        w.note(format!("It goes {} mm deep, further than its {} mm of cutting edge.", n(deep), n(w.tool.flute)));
    }
    Ok(())
}

pub fn face(w: &mut Work) -> Result<(), String> {
    let block = w.block.area();
    let (area, z) = match w.sight.floors.first() {
        Some((a, z)) => (a.filled(), *z),
        None => (block.clone(), w.part.hi.z),
    };
    let z = z + w.op.leave_floor - w.op.depth.unwrap_or(0.0);
    if w.top - z < 1e-4 {
        if w.begun.is_some() {
            return Err(crate::GONE.into());
        }
        return Err("The stock is no higher than that already: there is nothing to take off. Give the stock more on top, or suppress this operation.".into());
    }
    reach(w, z)?;
    let mut h = w.how();
    h.entry = Entry::Plunge;
    let wall = w.part.above(z);
    // Past the edges, so that they are cut clean.
    let a = area.grow(w.r * 0.3).minus(&wall.grow(w.r + w.op.leave));
    let a = w.free(a, z);
    if a.empty() {
        return Err("The tool is too thick to get there.".into());
    }
    let want = w.wanted(&a, &block, None, z);
    if want.empty() {
        return Err(crate::GONE.into());
    }
    let (a, block) = (want.area, want.stock);
    let (rim, solid) = (a.rim(), block.rim());
    let mut s = if h.pattern == Pattern::Zigzag || wall.empty() && h.pattern == Pattern::Offset {
        // Lines all the way across, begun outside.
        h.pattern = Pattern::Zigzag;
        strips(&a, &h, &block, w.tell)?.into_iter().filter(|s| !s.closed || !wall.empty() || !w.holds.is_empty()).collect()
    } else {
        strips(&a, &h, &block, w.tell)?
    };
    if h.pattern == Pattern::Zigzag {
        for l in s.iter_mut().filter(|l| !l.closed && l.pts.len() > 1) {
            let u = (l.pts[0] - l.pts[1]).normalize_or_zero() * (w.r + 1.0);
            let out = l.pts[0] + u;
            if !solid.has(out) && solid.nearest(out, w.r * 0.9).is_none() {
                l.pts[0] = out;
            }
        }
    }
    for (from, to) in steps(w.top, z, w.op.step_down) {
        clear::level(&mut w.pen, &s, &rim, &solid, &h, from, to);
        w.pen.up();
    }
    Ok(())
}

/// What lies over floors: all of it in levels, or the last of it (Flat Area).
pub fn pocket(w: &mut Work) -> Result<(), String> {
    let last = w.op.kind == OpKind::FlatArea;
    // Floors of the part, and what was drawn, with its depth.
    let mut todo: Vec<(Area, f64, bool)> = w.sight.floors.iter().map(|(a, z)| (a.filled(), *z - w.op.depth.unwrap_or(0.0), true)).collect();
    for (a, z) in drawn(w) {
        let Some(d) = w.op.depth else { return Err("Give its depth: edges and sketches have none of their own.".into()) };
        todo.push((a, z - d, false));
    }
    if todo.is_empty() {
        if w.sight.some {
            return Err("Select flat faces that look up, closed edges or a closed sketch.".into());
        }
        // All that is flat and lies deeper than the top.
        for (z, size) in w.part.levels() {
            if (last || z < w.part.hi.z - 1e-3) && size > 0.5 {
                todo.push((floor(w, z), z, true));
            }
        }
        if todo.is_empty() {
            return Err(if last { "The part has no flat place that looks up." } else { "The part has no flat floor below its top." }.into());
        }
    }
    todo.sort_by(|a, b| b.1.total_cmp(&a.1));
    let block = w.block.area();
    let solid = block.rim();
    let h = w.how();
    let count = todo.len();
    for (i, (a, z, own)) in todo.into_iter().enumerate() {
        let bottom = z + w.op.leave_floor;
        if w.top - bottom < 1e-4 {
            continue;
        }
        reach(w, bottom)?;
        let gap = w.r + w.op.leave;
        let middle = |w: &Work, z: f64, leave: f64| {
            let walls = w.part.above(z).grow(w.r + leave);
            // Of an open side it goes over the edge.
            if own { a.grow(w.r * 0.98).minus(&walls) } else { a.grow(-w.r - leave).minus(&walls) }
        };
        let full = middle(w, bottom, w.op.leave);
        if full.empty() {
            if !own && !a.minus(&w.part.above(bottom)).empty() || own {
                return Err(format!("A {} mm tool does not fit in there{}.", n(w.tool.diameter), widest(&a, w, bottom, gap)));
            }
            return Err("The part itself is in the way: this would cut into it. Model the pocket in the part, then select its floor.".into());
        }
        let work = |a: &Area, w: &Work| -> Area {
            let a = &w.free(a.clone(), bottom);
            if w.op.rest <= w.tool.diameter {
                return a.clone();
            }
            // Where a thicker tool did not get to.
            let big = w.op.rest / 2.0;
            let walls = w.part.above(bottom);
            let done = a.grow(w.r).grow(big * 0.98 - w.r).minus(&walls.grow(big + w.op.leave)).grow(big);
            let left = a.grow(w.r).minus(&done.grow(0.02));
            let left = Area(left.0.into_iter().filter(|s| Area(vec![s.clone()]).grow(-0.02).size() > 1e-3).collect());
            left.grow(w.r).and(a)
        };
        let mut all = steps(w.top, bottom, w.op.step_down);
        if last {
            let high = w.begun.map_or(w.top, |l| l.over_area(&full, w.r));
            if high > bottom + w.op.step_down.max(0.1) * 1.5 {
                w.note(format!("Up to {} mm stand over a flat place: clear that away first.", n(((high - bottom) * 100.0).round() / 100.0)));
            }
            all = vec![(high.max(bottom + 0.01), bottom)];
        }
        // The same at every height, unless the walls lean.
        let highest = middle(w, all[0].1, w.op.leave);
        let same = all.len() == 1 || highest.minus(&full).size() < 1e-3 * full.size() + 0.01;
        let whole = work(&full, w);
        if same && whole.empty() {
            w.note(if w.op.rest > w.tool.diameter { "Nothing is left there by the thicker tool." } else { "What holds the stock covers one of its floors." });
            continue;
        }
        let begun = w.pen.steps.len();
        if same && w.begun.is_none() {
            for s in &whole.0 {
                let a = Area(vec![s.clone()]);
                let (l, rim) = (strips(&a, &h, &block, &|f| (w.tell)((i as f64 + f) / count as f64))?, a.rim());
                for (from, to) in &all {
                    clear::level(&mut w.pen, &l, &rim, &solid, &h, *from, *to);
                }
            }
        } else {
            // Each level for itself: what is left there of the operations
            // before.
            let line = (!own).then(|| a.rim());
            let at = |w: &Work, z: f64| {
                let a2 = if same { whole.clone() } else { work(&middle(w, z, w.op.leave), w) };
                let walls = match &line { Some(_) => None, None => Some(w.part.above(z).rim()) };
                let want = w.wanted(&a2, &a, line.as_ref().or(walls.as_ref()).filter(|_| !last), z);
                (a2, want)
            };
            let (mut last, mut ways): (crate::rest::Want, Vec<clear::Strip>) = Default::default();
            for (k, (from, to)) in all.iter().enumerate() {
                let (a, want) = at(w, *to);
                if want.empty() {
                    continue;
                }
                if !want.like(&last, 1e-3 * w.r * w.r) {
                    ways = strips(&want.area, &h, &want.stock, &|f| (w.tell)((i as f64 + (k as f64 + f) / all.len() as f64) / count as f64))?;
                    last = want;
                }
                let (rim, stock) = (a.rim(), last.stock.rim());
                clear::level(&mut w.pen, &ways, &rim, &stock, &h, *from, *to);
                w.skim(&last.ways, &rim, &stock, *from, *to);
            }
        }
        if w.pen.steps.len() > begun && w.op.finish && w.op.leave > 0.0 {
            let a = middle(w, bottom, 0.0);
            let rim = a.rim();
            for l in a.loops() {
                let l = if w.op.climb { l } else { l.into_iter().rev().collect() };
                around(w, &l, &[(w.top, bottom)], &|p| rim.has(p), Entry::Plunge, 0.0);
            }
        }
    }
    if w.pen.steps.is_empty() { Err(crate::EMPTY.into()) } else { Ok(()) }
}

/// Which tool would get in.
fn widest(a: &Area, w: &Work, z: f64, gap: f64) -> String {
    let walls = w.part.above(z);
    let fits = |r: f64| !a.minus(&walls.grow(r)).empty() && !a.grow(-r * 0.999).empty();
    match [0.9, 0.75, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1].iter().map(|k| gap * k).find(|r| fits(*r)) {
        Some(r) => format!(": use one of {} mm or less", n((r * 20.0).floor() / 10.0)),
        None => String::new(),
    }
}

/// The part's flat area at a height.
fn floor(w: &Work, z: f64) -> Area {
    let l: Vec<Vec<DVec2>> = w.part.tris.iter().filter(|t| {
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        n.z > 0.99999 * n.length() && (t[0].z - z).abs() < 1e-3
    }).map(|t| t.iter().map(|p| p.truncate()).collect()).collect();
    Area::joined(&l).grow(5e-4).grow(-5e-4)
}

/// Round a closed line at one or more depths, with a way on and off at the
/// side that is free (its left when climbing).
pub fn around(w: &mut Work, l: &[DVec2], levels: &[(f64, f64)], free: &dyn Fn(DVec2) -> bool, entry: Entry, tabs_at: f64) {
    // Begun in the middle of its longest side.
    let k = l.len();
    let i = (0..k).max_by(|a, b| l[*a].distance(l[(a + 1) % k]).total_cmp(&l[*b].distance(l[(b + 1) % k]))).unwrap();
    let mid = l[i].lerp(l[(i + 1) % k], 0.5);
    let mut ring = vec![mid];
    ring.extend((1..=k).map(|j| l[(i + j) % k]));
    ring.push(mid);
    let t = (l[(i + 1) % k] - l[i]).normalize_or(DVec2::X);
    let side = if w.op.climb { t.perp() } else { -t.perp() };
    let mut r = w.op.lead.max(0.0);
    let on = |r: f64| (mid + side * r - t * r, mid + side * r);
    while r > 0.05 {
        let (a, c) = on(r);
        if (0..=8).all(|i| free(c + DVec2::from_angle(i as f64 / 8.0 * std::f64::consts::FRAC_PI_2 * if w.op.climb { 1.0 } else { -1.0 }).rotate(a - c))) {
            break;
        }
        r *= 0.6;
    }
    if r <= 0.05 {
        r = 0.0;
    }
    let (a, c) = on(r);
    let off = mid + side * r + t * r;
    let rise = w.how().ramp;
    let long: f64 = ring.windows(2).map(|w| w[0].distance(w[1])).sum();
    let half = w.op.tab_width / 2.0 + w.r;
    let tabs: Vec<f64> = if tabs_at > f64::MIN && w.op.tabs > 0 { (0..w.op.tabs).map(|i| long * (i as f64 + 0.5) / w.op.tabs as f64).collect() } else { vec![] };
    if !tabs.is_empty() && 2.0 * half * tabs.len() as f64 > long * 0.8 {
        w.note("The tabs take most of its length: use fewer or narrower ones.");
    }
    // How low it may be at a place of the way.
    let least = |s: f64, z: f64| if tabs.iter().any(|t| (s - t).abs() < half) { z.max(tabs_at) } else { z };
    let mut marks: Vec<f64> = tabs.iter().flat_map(|t| [t - half, t + half]).filter(|s| *s > 0.0 && *s < long).collect();
    marks.sort_by(f64::total_cmp);
    // The control takes up the wear on a straight way of its own, before the
    // arc and after it.
    let long_on = side * (w.r * 0.25).max(0.5);
    let wear = w.op.wear && r > 0.0 && [a, off].iter().all(|p| free(*p + long_on) && free(*p + long_on * 0.5));
    if w.op.wear && !wear {
        w.note("There is no room to take up the wear of the tool at one of its places: it is not corrected there. Try a shorter lead in.");
    }
    let lead = |w: &mut Work, z: f64| {
        if wear {
            w.pen.steps.push(Step::Wear(Some(w.op.climb)));
            w.pen.line(a.extend(z), For::Lead);
        }
        if r > 0.0 {
            w.pen.arc(mid.extend(z), c, !w.op.climb, For::Lead);
        }
    };
    let away = |w: &mut Work, z: f64| {
        if r > 0.0 {
            w.pen.arc(off.extend(z), c, !w.op.climb, For::Lead);
        }
        if wear {
            w.pen.steps.push(Step::Wear(None));
            w.pen.line((off + long_on).extend(z), For::Lead);
        }
    };
    // Once round, from one height to another.
    let once = |w: &mut Work, from: f64, to: f64| {
        let mut s = 0.0;
        let mut run = vec![mid.extend(least(0.0, from))];
        for e in ring.windows(2) {
            let d = e[0].distance(e[1]);
            for m in marks.iter().filter(|m| **m > s && **m < s + d) {
                let p = e[0].lerp(e[1], (m - s) / d);
                let z = from + (to - from) * m / long;
                run.push(p.extend(least(m - 1e-6, z)));
                run.push(p.extend(least(m + 1e-6, z)));
            }
            s += d;
            run.push(e[1].extend(least(s, from + (to - from) * (s / long).min(1.0))));
        }
        w.pen.along(&run, if from > to { For::Plunge } else { For::Cut });
    };
    let gap = 0.5;
    let start = if wear { a + long_on } else if r > 0.0 { a } else { mid };
    if entry == Entry::Plunge {
        for (_, to) in levels {
            w.pen.hop(start);
            w.pen.rapid(start.extend((levels[0].0 + gap).min(w.pen.over)));
            w.pen.line(start.extend(*to), For::Plunge);
            lead(w, *to);
            once(w, *to, *to);
            away(w, *to);
        }
    } else {
        let top = levels[0].0;
        w.pen.hop(start);
        w.pen.rapid(start.extend((top + gap).min(w.pen.over)));
        w.pen.line(start.extend(top), For::Plunge);
        lead(w, top);
        let mut z = top;
        for (_, to) in levels {
            while z > to + 1e-9 {
                let down = (z - long * rise).max(*to);
                once(w, z, down);
                z = down;
            }
        }
        once(w, z, z);
        away(w, z);
    }
    w.pen.up();
}

pub fn contour(w: &mut Work) -> Result<(), String> {
    // From far to near, if it was told to come in more than one cut.
    let cuts = w.op.cuts.clamp(1, 200);
    if cuts > 1 && w.op.side != Side::On {
        for k in (0..cuts).rev() {
            let had = w.pen.steps.len();
            let r = once(w, k as f64 * w.op.cut_step.max(0.01), k == 0);
            // (Further out it may not fit, or have nothing to do.)
            if k == 0 && had == 0 || matches!(&r, Err(e) if e == "Stopped.") {
                r?;
            }
        }
        return Ok(());
    }
    once(w, 0.0, true)
}

/// Round it once, so much further from the wall.
fn once(w: &mut Work, more: f64, last: bool) -> Result<(), String> {
    // The area gone round, and how deep.
    let mut todo: Vec<(Area, f64)> = vec![];
    let lowest = w.part.lo.z - w.op.through;
    let mut open = vec![];
    if !w.sight.some {
        todo.push((w.part.above(w.part.lo.z).filled(), w.op.depth.map_or(lowest, |d| w.part.hi.z - d)));
    }
    for (a, z) in &w.sight.floors {
        let bottom = match w.op.depth {
            Some(d) => z - d,
            // Outside a face: down to what is beside it.
            None if w.op.side == Side::Outside => beside(w, a, *z).unwrap_or(lowest),
            None => *z,
        };
        todo.push((a.filled(), bottom));
    }
    for (a, z) in drawn(w) {
        todo.push((a, w.op.depth.map_or(lowest, |d| z - d)));
    }
    for l in w.sight.lines.iter().filter(|l| !closed(l)) {
        let z = l.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        open.push((l.iter().map(|p| p.truncate()).collect::<Vec<_>>(), w.op.depth.map_or(lowest, |d| z - d)));
    }
    if todo.is_empty() && open.is_empty() {
        return Err("Select flat faces, edges or a sketch to go round, or nothing for the whole part.".into());
    }
    let far = w.r + w.op.leave + more;
    let had = w.pen.steps.len();
    let count = todo.len();
    for (i, (a, bottom)) in todo.into_iter().enumerate() {
        if (w.tell)(i as f64 / count.max(1) as f64) {
            return Err("Stopped.".into());
        }
        let bottom = bottom + w.op.leave_floor;
        if w.top - bottom < 1e-4 {
            continue;
        }
        reach(w, bottom)?;
        let line = match w.op.side { Side::Outside => a.grow(far), Side::Inside => a.grow(-far), Side::On => a.clone() };
        if line.empty() {
            return Err(format!("A {} mm tool does not fit in there.", n(w.tool.diameter)));
        }
        let walls = w.barred(w.part.above(bottom.max(w.part.lo.z + 1e-3)).grow(w.r + w.op.leave - 5e-3)).rim();
        let edge = a.rim();
        let all = steps(w.top, bottom, w.op.step_down);
        let tabs = if w.op.tabs > 0 { bottom.max(w.part.lo.z) + w.op.tab_height } else { f64::MIN };
        for l in line.loops() {
            // What it cuts on its right when it climbs: outside of an outline
            // it goes clockwise, inside one the other way.
            let flip = (w.op.side == Side::Outside) == w.op.climb;
            let l: Vec<DVec2> = if flip { l.into_iter().rev().collect() } else { l };
            let l = begun(&l, l[0]);
            if w.op.side != Side::On && l.iter().any(|p| walls.has(*p)) {
                // Something else of the part stands there: only what can be.
                let pieces = apart(&l, &walls);
                if pieces.is_empty() {
                    return Err("The part itself is in the way all round.".into());
                }
                w.note("Something of the part is in its way: it goes only where it can.");
                for p in pieces {
                    let all = w.levels(&p, None, &all);
                    open_way(w, &p, &all);
                }
                continue;
            }
            if w.op.side == Side::On && l.iter().any(|p| walls.has(*p)) {
                return Err("The part itself is in the way: this would cut into it. Use Engrave for shallow lines.".into());
            }
            let e = if w.op.entry == Entry::Plunge { Entry::Plunge } else { Entry::Ramp };
            // Down from where something is left.
            let ring: Vec<DVec2> = l.iter().chain(&l[..1]).copied().collect();
            let all = w.levels(&ring, (w.op.side != Side::On).then_some(&edge), &all);
            if all.is_empty() {
                continue;
            }
            around(w, &l, &all, &|p| !walls.has(p), e, tabs);
            if last && w.op.tabs == 0 {
                // Once more in one go: what bent the tool away is gone.
                let deep = [(all[0].0, all[all.len() - 1].1)];
                for _ in 0..w.op.spring.min(20) {
                    around(w, &l, &deep, &|p| !walls.has(p), Entry::Plunge, tabs);
                }
            }
        }
    }
    for (l, bottom) in open {
        let bottom = bottom + w.op.leave_floor;
        reach(w, bottom)?;
        let walls = w.barred(w.part.above(bottom.max(w.part.lo.z + 1e-3)).grow(w.r + w.op.leave - 3e-3)).rim();
        let way = if w.op.side == Side::On { l } else { beside_line(&l, far, (w.op.side == Side::Outside) == w.op.climb) };
        let all = steps(w.top, bottom, w.op.step_down);
        let pieces = apart(&way, &walls);
        if pieces.is_empty() {
            return Err("The part itself is in the way. Try the other side.".into());
        }
        for p in pieces {
            let all = w.levels(&p, None, &all);
            open_way(w, &p, &all);
        }
    }
    if w.pen.steps.len() == had { Err(crate::EMPTY.into()) } else { Ok(()) }
}

/// The highest of the part just outside a face, if any is lower than it.
fn beside(w: &Work, a: &Area, z: f64) -> Option<f64> {
    let out = a.filled().grow(w.r);
    let mut low: Option<f64> = None;
    for l in out.loops() {
        for p in l.iter().step_by((l.len() / 60).max(1)) {
            if let Some(t) = w.part.top(*p).filter(|t| *t < z - 1e-3) {
                low = Some(low.map_or(t, |l| l.max(t)));
            }
        }
    }
    low
}

/// The pieces of a way that are not in the walls.
fn apart(l: &[DVec2], walls: &Rim) -> Vec<Vec<DVec2>> {
    let mut out: Vec<Vec<DVec2>> = vec![];
    let mut now: Vec<DVec2> = vec![];
    for e in l.windows(2) {
        let k = (e[0].distance(e[1]) / 0.2).ceil().max(1.0) as usize;
        for i in 0..=k {
            let p = e[0].lerp(e[1], i as f64 / k as f64);
            if walls.has(p) {
                if now.len() > 1 {
                    out.push(std::mem::take(&mut now));
                }
                now.clear();
            } else if now.last() != Some(&p) {
                now.push(p);
            }
        }
    }
    if now.len() > 1 {
        out.push(now);
    }
    out.iter().map(|l| crate::area::thin(l, 1e-3)).filter(|l| l.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() > 0.2).collect()
}

/// A line `d` to the right or left of another, without loops.
pub fn beside_line(l: &[DVec2], d: f64, right: bool) -> Vec<DVec2> {
    let l = crate::area::thin(l, 1e-4);
    let mut out: Vec<Vec<DVec2>> = vec![];
    for s in Area::along(&l, d).loops() {
        let k = s.len();
        let mut now = vec![];
        let good = |p: DVec2| {
            // On the asked side of the nearest piece, and not past the ends.
            let i = (0..l.len() - 1).min_by(|a, b| onto([l[*a], l[a + 1]], p).distance(p).total_cmp(&onto([l[*b], l[b + 1]], p).distance(p))).unwrap();
            let u = l[i + 1] - l[i];
            let t = (p - l[i]).dot(u) / u.length_squared();
            let past = i == 0 && t < -1e-6 || i + 2 == l.len() && t > 1.0 + 1e-6;
            !past && (u.perp_dot(p - l[i]) < 0.0) == right
        };
        // From where it first turns good.
        let Some(from) = (0..k).find(|i| !good(s[*i]) && good(s[(i + 1) % k])) else { continue };
        for i in 1..=k {
            let p = s[(from + i) % k];
            if good(p) { now.push(p) } else if !now.is_empty() { break }
        }
        out.push(now);
    }
    let mut best = out.into_iter().max_by_key(|l| l.len()).unwrap_or_default();
    // The way the line goes.
    if best.len() > 1 && best[0].distance(l[0]) > best[best.len() - 1].distance(l[0]) {
        best.reverse();
    }
    best
}

pub fn open_way(w: &mut Work, l: &[DVec2], levels: &[(f64, f64)]) {
    let rise = w.how().ramp;
    for (from, to) in levels {
        w.pen.hop(l[0]);
        w.pen.rapid(l[0].extend((from + 0.5).min(w.pen.over)));
        if w.op.entry == Entry::Plunge {
            w.pen.line(l[0].extend(*to), For::Plunge);
        } else {
            let high = (from + 0.5).min(w.pen.over);
            clear::ramp(&mut w.pen, l, false, high, *to, rise);
        }
        w.pen.along(&l.iter().map(|p| p.extend(*to)).collect::<Vec<_>>(), For::Cut);
        w.pen.up();
    }
}

pub fn drill(w: &mut Work) -> Result<(), String> {
    let (d, kind) = (w.tool.diameter, w.tool.kind);
    let pitch = w.tool.pitch;
    let mut b = w.sight.bores.clone();
    if b.is_empty() {
        return Err(if w.sight.some { "Select round holes that look up." } else { "There is no round hole that looks up." }.into());
    }
    if !w.sight.some {
        // Those it is for.
        b.retain(|b| match kind {
            // (Wide ones are milled.)
            ToolKind::SpotDrill => b.r <= 7.0f64.max(d),
            ToolKind::Tap => b.r * 2.0 > d - 1.4 * pitch && b.r * 2.0 < d + 0.11,
            _ => (b.r * 2.0 - d).abs() < 0.11,
        });
        if b.is_empty() {
            let mut l: Vec<f64> = w.sight.bores.iter().map(|b| (b.r * 2000.0).round() / 1000.0).collect();
            l.sort_by(f64::total_cmp);
            l.dedup();
            return Err(format!("No hole is {} mm wide. There are holes of {} mm: use such a drill, or select the holes.", n(d), l.iter().map(|x| n(*x)).collect::<Vec<_>>().join(", ")));
        }
    } else if !matches!(kind, ToolKind::SpotDrill | ToolKind::Tap) {
        if let Some(b) = b.iter().find(|b| b.r * 2.0 < d - 0.05) {
            return Err(format!("A {} mm {} is thicker than a hole of {} mm.", n(d), kind.name(), n(b.r * 2.0)));
        }
        if b.iter().any(|b| b.r * 2.0 > d + 0.2) {
            w.note("Some holes are wider than the tool: they are only drilled to its size.");
        }
    }
    // One place once, the nearest next.
    let mut left: Vec<crate::Bore> = vec![];
    for b in b {
        match left.iter_mut().find(|x| x.at.distance(b.at) < 1e-3) {
            Some(x) => {
                x.top = x.top.max(b.top);
                x.bottom = x.bottom.min(b.bottom);
                x.r = x.r.min(b.r);
            }
            None => left.push(b),
        }
    }
    let begun = w.begun;
    let high = |w: &Work, p: DVec2| begun.map_or(w.top, |l| l.high(p, d / 2.0 + l.cell()).max(w.block.lo.z).min(w.top));
    let half = (w.tool.angle.clamp(20.0, 179.9) / 2.0).to_radians().tan();
    let mut at = DVec2::splat(-1e6);
    while !left.is_empty() {
        let i = (0..left.len()).min_by(|a, b| left[*a].at.distance(at).total_cmp(&left[*b].at.distance(at))).unwrap();
        let b = left.swap_remove(i);
        at = b.at;
        // Where its end meets the part's floor; none under a hole that goes
        // through.
        let thin = w.cut.thinner((b.r.min(d / 2.0) * 0.98).max(0.01));
        let floor = w.part.drop(b.at, &thin).filter(|z| *z < b.top - 1e-3);
        let tip = if kind == ToolKind::Drill { d / 2.0 / half } else { 0.0 };
        let to = match (w.op.depth, floor) {
            (Some(x), _) => b.top - x,
            // Within the hole, and within what lies over it.
            _ if kind == ToolKind::SpotDrill => (b.top - (0.9 * d.min(b.r * 2.0) / 2.0) / half).max(w.part.drop(b.at, &w.cut).unwrap_or(f64::MIN)),
            (_, Some(z)) => z.max(b.bottom - tip) + w.op.leave_floor,
            (_, None) => b.bottom - tip - w.op.through,
        };
        if w.top - to > w.tool.length + 1e-6 {
            return Err(format!("The tool stands out {} mm, but a hole needs {} mm. Use a longer one.", n(w.tool.length), n(w.top - to)));
        }
        if kind == ToolKind::Drill && (w.top - to) > 4.0 * d && w.op.peck <= 0.0 {
            w.note("Deep holes: a peck depth would clear the chips.");
        }
        let tap = (kind == ToolKind::Tap).then_some((pitch, w.op.left_hand));
        let rpm = w.op.rpm.unwrap_or(w.tool.rpm);
        w.pen.hole(Hole { at: b.at, from: (high(w, b.at).max(b.top) + w.retract).min(w.pen.over), to, peck: if tap.is_some() || kind == ToolKind::Reamer { 0.0 } else { w.op.peck.max(0.0) }, dwell: w.op.dwell.max(0.0), feed: if tap.is_some() { rpm * pitch } else { w.pen.plunge }, tap, ream: kind == ToolKind::Reamer });
    }
    Ok(())
}

/// Round holes wider than the tool: down in a helix, once round at the
/// bottom, and out in rings.
pub fn helix(w: &mut Work) -> Result<(), String> {
    let mut l: Vec<crate::Bore> = vec![];
    for b in w.sight.bores.iter().filter(|b| w.sight.some || b.r * 2.0 > w.tool.diameter * 1.05) {
        if !l.iter().any(|x| x.at.distance(b.at) < 1e-3 && (x.r - b.r).abs() < 1e-3 && (x.top - b.top).abs() < 1e-3) {
            l.push(*b);
        }
    }
    if l.is_empty() {
        return Err(if w.sight.some { "Select round holes that look up." } else { "There is no round hole that is wider than the tool." }.into());
    }
    // The upper ones first: a wide one may lie over a narrow one.
    l.sort_by(|a, b| b.top.total_cmp(&a.top));
    let begun = w.begun;
    let mut some = false;
    for b in l {
        let far = b.r - w.op.leave - w.r;
        if far < 0.01 * w.r {
            return Err(format!("A {} mm tool has no room to go round in a hole of {} mm: drill it, or use a thinner one.", n(w.tool.diameter), n(b.r * 2.0)));
        }
        let floor = w.part.drop(b.at, &Cutter::flat(b.r * 0.98)).filter(|z| *z < b.top - 1e-3);
        let bottom = w.op.depth.map_or(floor.map_or(b.bottom - w.op.through, |z| z.max(b.bottom) + w.op.leave_floor), |d| b.top - d);
        let top = begun.map_or(w.top, |l| l.high(b.at, b.r + l.cell()).max(w.block.lo.z).min(w.top)).max(b.top);
        reach(w, bottom)?;
        let each = (w.op.step_over * w.tool.diameter).clamp(0.02 * w.r, 1.9 * w.r);
        let k = (far / each).ceil().max(1.0) as usize;
        let radii: Vec<f64> = (1..=k).map(|i| far * i as f64 / k as f64).filter(|r| w.begun.is_none() || {
            let ring: Vec<DVec2> = (0..=48).map(|i| b.at + DVec2::from_angle(i as f64 / 48.0 * TAU) * *r).collect();
            w.meets(&ring, None, bottom)
        }).collect();
        let whole = radii.len() == k;
        for (i, r) in radii.iter().enumerate() {
            some = true;
            // Counterclockwise in a hole is climbing.
            let cw = !w.op.climb;
            let on = b.at + DVec2::X * *r;
            let first = i == 0;
            let from = (top + 0.5).min(w.pen.over);
            if first {
                w.pen.hop(on);
                w.pen.rapid(on.extend(from));
            }
            if first || !whole {
                // As steep as it may, no more than a step down for each turn.
                if !first {
                    w.pen.hop(on);
                    w.pen.rapid(on.extend(from));
                }
                let fall = (TAU * r * w.how().ramp).min(w.op.step_down.max(0.01));
                let turns = ((from - bottom) / fall).ceil().max(1.0) as usize;
                for t in 1..=turns {
                    w.pen.arc(on.extend(from + (bottom - from) * t as f64 / turns as f64), b.at, cw, For::Plunge);
                }
            } else {
                // The hole stands open inside: from ring to ring in levels.
                w.pen.hop(b.at + DVec2::X * radii[i - 1]);
                let mut z = top;
                w.pen.rapid((b.at + DVec2::X * radii[i - 1]).extend((z + 0.5).min(w.pen.over)));
                for (_, to) in steps(top, bottom, w.op.step_down) {
                    if z < top {
                        w.pen.line((b.at + DVec2::X * radii[i - 1]).extend(z), For::Lead);
                    }
                    w.pen.line((b.at + DVec2::X * radii[i - 1]).extend(to), For::Plunge);
                    w.pen.line(on.extend(to), For::Lead);
                    w.pen.arc(on.extend(to), b.at, cw, For::Cut);
                    z = to;
                }
                w.pen.line((b.at + DVec2::X * radii[i - 1]).extend(bottom), For::Lead);
                w.pen.up();
                continue;
            }
            for _ in 0..=if i + 1 == radii.len() { w.op.spring.min(20) } else { 0 } {
                w.pen.arc(on.extend(bottom), b.at, cw, For::Cut);
            }
            // Off the wall before it comes up.
            w.pen.line((b.at + DVec2::X * r * 0.5).extend(bottom), For::Lead);
            w.pen.up();
        }
    }
    if some { Ok(()) } else { Err(crate::EMPTY.into()) }
}

pub fn chamfer(w: &mut Work) -> Result<(), String> {
    let half = (w.tool.angle / 2.0).to_radians().tan();
    let mut lines: Vec<Vec<DVec3>> = w.sight.lines.clone();
    for (a, z) in &w.sight.floors {
        lines.extend(a.loops().map(|l| l.iter().chain(&l[..1]).map(|p| p.extend(*z)).collect()));
    }
    if lines.is_empty() {
        return Err("Select the edges to break, or flat faces for all edges about them.".into());
    }
    let width = w.op.width;
    if width <= 0.0 {
        return Err("Give the width of the chamfer.".into());
    }
    let deep = width / half;
    // The end stays a little below, so that the slope cuts.
    let more = (0.15 * w.tool.diameter).min(1.0);
    if (width + more * half + w.tool.tip / 2.0) > w.r {
        return Err(format!("A {} mm V-bit is too small for a chamfer of {} mm.", n(w.tool.diameter), n(width)));
    }
    for l in lines {
        let z = l[0].z;
        if l.iter().any(|p| (p.z - z).abs() > 1e-3) {
            return Err("Only edges that are level can be broken with a V-bit.".into());
        }
        let ring = closed(&l);
        let flat: Vec<DVec2> = l.iter().map(|p| p.truncate()).collect();
        // On which side the part is, near the middle of a piece.
        let (mut right, mut left, mut made) = (0, 0, 0);
        for e in flat.windows(2).filter(|e| e[0].distance(e[1]) > 1e-3) {
            let (m, s) = (e[0].lerp(e[1], 0.5), (e[1] - e[0]).perp().normalize());
            let is = |p: DVec2| w.part.top(p).filter(|t| *t > z - deep * 0.5);
            let (a, b) = (is(m + s * width * 0.3), is(m - s * width * 0.3));
            left += i32::from(a.is_some());
            right += i32::from(b.is_some());
            // Drawn in the part already, it goes up from its lower edge.
            made += i32::from(a.or(b).is_some_and(|t| t > z + 0.1 * width / half && t < z + deep));
        }
        if left == right {
            return Err("On neither side of an edge is it lower: there is nothing to break.".into());
        }
        let up = if made * 2 > (flat.len() as i32 - 1) { deep } else { 0.0 };
        let tip = z + up - deep - more;
        let off = more * half + w.tool.tip / 2.0;
        let on_right = right > left;
        let way: Vec<DVec2> = if ring {
            let a = Area::of(&[flat[..flat.len() - 1].to_vec()]);
            // Outside of an outline, inside of a hole.
            let out = on_right != (turn(flat[..flat.len() - 1].iter().copied()) > 0.0);
            let g = a.grow(if out { off } else { -off });
            let Some(l) = g.loops().max_by(|a, b| turn(a.iter().copied()).total_cmp(&turn(b.iter().copied()))) else { return Err("The V-bit does not fit in there.".into()) };
            if out == w.op.climb { l.into_iter().rev().collect() } else { l }
        } else {
            beside_line(&flat, off, !on_right)
        };
        if way.len() < 2 {
            return Err("The V-bit does not fit there.".into());
        }
        if ring {
            around(w, &way, &[(w.top, tip)], &|_| true, Entry::Plunge, f64::MIN);
        } else {
            w.pen.hop(way[0]);
            w.pen.rapid(way[0].extend((w.top + 0.5).min(w.pen.over)));
            w.pen.line(way[0].extend(tip), For::Plunge);
            w.pen.along(&way.iter().map(|p| p.extend(tip)).collect::<Vec<_>>(), For::Cut);
            w.pen.up();
        }
    }
    Ok(())
}

pub fn thread(w: &mut Work) -> Result<(), String> {
    if w.sight.bores.is_empty() {
        return Err("Select the round holes to thread.".into());
    }
    let pitch = if w.op.pitch > 0.0 { w.op.pitch } else { w.tool.pitch };
    if pitch <= 0.0 {
        return Err("Give the pitch of the thread.".into());
    }
    for b in w.sight.bores.clone() {
        // Over its crests; else what goes with a drilled hole of this size.
        let major = if w.op.thread > 0.0 { w.op.thread } else { b.r * 2.0 + pitch };
        if major < b.r * 2.0 {
            return Err(format!("The hole is {} mm wide already, more than a thread of {} mm.", n(b.r * 2.0), n(major)));
        }
        if w.tool.diameter > b.r * 2.0 * 0.9 {
            return Err(format!("A {} mm thread mill is too thick for a hole of {} mm.", n(w.tool.diameter), n(b.r * 2.0)));
        }
        let (z0, z1) = (w.op.depth.map_or(b.bottom, |d| b.top - d), b.top);
        let through = w.part.drop(b.at, &Cutter::flat(0.01)).is_none_or(|z| z < b.bottom - pitch);
        let z0 = if through { z0 - pitch / 2.0 } else { z0 + pitch * 0.2 };
        let passes = w.op.passes.max(1);
        for p in 1..=passes {
            let deep = b.r + (major / 2.0 - b.r) * (p as f64 / passes as f64).sqrt();
            let r = deep - w.r;
            // From below up and counterclockwise: right-handed and climbing.
            let cw = w.op.left_hand;
            let side = |a: f64| b.at + DVec2::from_angle(a) * r;
            w.pen.hop(b.at);
            let from = (w.top + w.retract).min(w.pen.over);
            w.pen.rapid(b.at.extend(from));
            w.pen.line(b.at.extend(z0), For::Link);
            // Half a turn out to it, one half back in.
            w.pen.arc(side(0.0).extend(z0 + pitch / 4.0), b.at + DVec2::X * r / 2.0, cw, For::Lead);
            let turns = ((z1 + pitch - z0) / pitch).ceil().max(1.0) as usize;
            let mut z = z0 + pitch / 4.0;
            for _ in 0..turns {
                let sign = if cw { -1.0 } else { 1.0 };
                w.pen.arc(side(sign * TAU / 2.0).extend(z + pitch / 2.0), b.at, cw, For::Cut);
                w.pen.arc(side(0.0).extend(z + pitch), b.at, cw, For::Cut);
                z += pitch;
            }
            w.pen.arc(b.at.extend(z + pitch / 4.0), b.at + DVec2::X * r / 2.0, cw, For::Lead);
        }
    }
    Ok(())
}

pub fn engrave(w: &mut Work) -> Result<(), String> {
    let deep = w.op.depth.unwrap_or(0.2);
    let mut lines = w.sight.lines.clone();
    for (a, z) in &w.sight.floors {
        lines.extend(a.loops().map(|l| l.iter().chain(&l[..1]).map(|p| p.extend(*z)).collect()));
    }
    if lines.is_empty() {
        return Err("Select a sketch or edges to follow.".into());
    }
    let mut at = DVec3::ZERO;
    while !lines.is_empty() {
        let near = |l: &Vec<DVec3>| l[0].distance(at).min(l[l.len() - 1].distance(at));
        let i = (0..lines.len()).min_by(|a, b| near(&lines[*a]).total_cmp(&near(&lines[*b]))).unwrap();
        let mut l = lines.swap_remove(i);
        if l[l.len() - 1].distance(at) < l[0].distance(at) {
            l.reverse();
        }
        at = l[l.len() - 1];
        for (_, to) in steps(0.0, -deep, w.op.step_down) {
            let way: Vec<DVec3> = l.iter().map(|p| *p + DVec3::Z * to).collect();
            w.pen.hop(way[0].truncate());
            w.pen.rapid(way[0].truncate().extend((w.top.max(l[0].z) + 0.5).min(w.pen.over)));
            w.pen.line(way[0], For::Plunge);
            w.pen.along(&way, For::Cut);
            w.pen.up();
        }
    }
    Ok(())
}

/// Letters and shapes: each ring, so far in from the outline, is as deep as
/// the V-bit is wide there.
pub fn carve(w: &mut Work) -> Result<(), String> {
    let mut todo = drawn(w);
    todo.extend(w.sight.floors.iter().cloned());
    if todo.is_empty() {
        return Err("Select a sketch with closed shapes or text, or flat faces.".into());
    }
    let half = (w.tool.angle / 2.0).to_radians().tan();
    let tip = w.tool.tip / 2.0;
    // As deep as the bit goes, or as was asked.
    let most = ((w.r - tip) / half).min(w.op.depth.unwrap_or(f64::MAX));
    if most <= 0.0 {
        return Err("Give a depth of more than 0.".into());
    }
    let at = |d: f64| ((d - tip) / half).clamp(0.0, most);
    for (a, z) in todo {
        let (lo, hi) = a.bounds().unwrap();
        let each = ((hi - lo).max_element() / 400.0).clamp(0.03, 0.12);
        for s in &a.0 {
            let s = Area(vec![s.clone()]);
            let mut d = each.max(tip);
            let mut capped = false;
            loop {
                if (w.tell)(0.5) {
                    return Err("Stopped.".into());
                }
                let deep = at(d);
                let ring = s.grow(-d);
                if ring.empty() {
                    break;
                }
                for l in ring.loops() {
                    let here = w.pen.at.map_or(l[0], |p| p.truncate());
                    let l = begun(&l, here);
                    let l: Vec<DVec2> = if w.op.climb { l } else { l.into_iter().rev().collect() };
                    let first = l[0].extend(z - deep);
                    // On to the next ring without coming up, if it is beside.
                    if w.pen.at.is_none_or(|p| p.z > w.pen.over - 1e-6 || p.distance(first) > 3.0 * each * (1.0 + 1.0 / half)) {
                        w.pen.hop(l[0]);
                        w.pen.rapid(l[0].extend((w.top.max(z) + 0.5).min(w.pen.over)));
                        w.pen.line(first, For::Plunge);
                    } else {
                        w.pen.line(first, For::Cut);
                    }
                    let way: Vec<DVec3> = l.iter().chain(&l[..1]).map(|p| p.extend(z - deep)).collect();
                    w.pen.along(&way, For::Cut);
                }
                if deep >= most - 1e-9 {
                    capped = true;
                    break;
                }
                d += each;
                if at(d) > most - each / half * 0.5 {
                    d = tip + most * half;
                }
            }
            if capped {
                // The flat land that is left, with the very end of the bit.
                let land = s.grow(-(tip + most * half));
                let mut h = w.how();
                h.pattern = Pattern::Offset;
                h.r = tip.max(0.1);
                h.over = (tip * 1.6).max(0.2);
                h.entry = Entry::Plunge;
                let l = strips(&land, &h, &land, w.tell)?;
                clear::level(&mut w.pen, &l, &land.rim(), &land.rim(), &h, w.top.max(z), z - most);
            }
            w.pen.up();
        }
    }
    w.note("The shapes are cut deeper than the part is drawn: only what goes past them is checked.");
    Ok(())
}
