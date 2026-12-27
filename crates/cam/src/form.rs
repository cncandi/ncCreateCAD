//! Shapes that are not flat: cleared in levels, and finished by a tool that
//! is let down on them.

use crate::area::{Area, Rim, thin3, turn};
use crate::clear::{self, begun, rows, strips};
use crate::flat::steps;
use crate::path::For;
use crate::rest::Want;
use crate::shape::{Cutter, Grid};
use crate::{Work, many, n};
use glam::{DVec2, DVec3};
use mendy_document::cam::OpKind;
use std::f64::consts::TAU;

pub fn rough(w: &mut Work) -> Result<(), String> {
    let bottom = w.op.depth.map_or(w.part.lo.z, |d| w.part.hi.z - d);
    if w.top - bottom > w.tool.length + 1e-6 {
        return Err(format!("The tool stands out {} mm, but it has to go {} mm deep. Use a longer one, or give a depth.", n(w.tool.length), n(w.top - bottom)));
    }
    // Levels, and the part's own floors among them.
    let mut z: Vec<f64> = steps(w.top, bottom + w.op.leave_floor, w.op.step_down).iter().map(|s| s.1).collect();
    let floors: Vec<f64> = w.part.levels().iter().filter(|l| l.1 > w.r * w.r).map(|l| l.0 + w.op.leave_floor).filter(|f| *f > bottom && *f < w.top - 0.05).collect();
    z.extend(&floors);
    z.sort_by(|a, b| b.total_cmp(a));
    z.dedup_by(|a, b| (*a - *b).abs() < 0.02);
    let block = w.block.area();
    let some = if w.sight.faces.empty() { None } else { Some(w.sight.faces.grow(w.r)) };
    let h = w.how();
    let gap = w.r + w.op.leave;
    let rest = w.op.rest > w.tool.diameter;
    let count = z.len();
    let areas: Vec<(Area, Want)> = {
        let w = &*w;
        many(count, |i| {
            if (w.tell)(0.02) {
                return Default::default();
            }
            let above = w.part.above(z[i] - w.op.leave_floor + 1e-3);
            let walls = above.grow(gap);
            // Over the block, and about the part where it stands out of it.
            let mut a = block.union(&above.grow(gap + 0.05).and(&block.grow(gap + 0.05))).minus(&walls);
            if let Some(f) = &some {
                a = a.and(f);
            }
            if rest {
                let big = w.op.rest / 2.0;
                let done = block.grow(big).minus(&above.grow(big + w.op.leave)).grow(big);
                let left = a.grow(w.r).minus(&done.grow(0.05));
                let left = Area(left.0.into_iter().filter(|s| Area(vec![s.clone()]).grow(-0.05).size() > 0.01).collect());
                a = left.grow(w.r * 0.9).and(&a);
            }
            let mut a = w.free(a, z[i]);
            // Slivers no tool is sent for.
            a.0.retain(|s| Area(vec![s.clone()]).size() > 0.02 * w.r);
            // (About the block it goes over the edge.)
            let want = w.wanted(&a, &some.as_ref().map_or(block.clone(), |f| block.and(f)), w.begun.map(|_| above.rim()).as_ref(), z[i]);
            (a, want)
        })
    };
    // Between upright walls one level is like the one over it.
    let mut first: Vec<usize> = vec![];
    for (i, a) in areas.iter().enumerate() {
        let small = 1e-3 * w.r * w.r;
        let same = first.last().copied().filter(|k| (areas[*k].0.size() - a.0.size()).abs() < small && a.1.like(&areas[*k].1, small));
        first.push(same.unwrap_or(i));
    }
    let own: Vec<usize> = (0..count).filter(|i| first[*i] == *i).collect();
    let ready = std::sync::atomic::AtomicUsize::new(0);
    let ways: Vec<Result<Vec<clear::Strip>, String>> = {
        let w = &*w;
        many(own.len(), |k| {
            let part = |f: f64| 0.05 + 0.9 * (ready.load(std::sync::atomic::Ordering::Relaxed) as f64 + f) / own.len() as f64;
            let l = strips(&areas[own[k]].1.area, &h, &areas[own[k]].1.stock, &|f| (w.tell)(part(f)));
            ready.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            l
        })
    };
    let ways = ways.into_iter().collect::<Result<Vec<_>, _>>()?;
    let mut top = w.top;
    for (i, z) in z.into_iter().enumerate() {
        let l = &ways[own.binary_search(&first[i]).unwrap()];
        let (a, want) = &areas[first[i]];
        if !want.empty() {
            let (rim, stock) = (a.rim(), want.stock.rim());
            clear::level(&mut w.pen, l, &rim, &stock, &h, top, z);
            w.skim(&want.ways, &rim, &stock, top, z);
            w.pen.up();
        }
        top = z;
    }
    if w.pen.steps.is_empty() { Err(if rest { crate::NOTHING.into() } else { crate::EMPTY.to_string() }) } else { Ok(()) }
}

/// Points so near to each other that the way over the shape is true to the
/// tolerance; None where the tool must not go.
fn draped(w: &Work, l: &[DVec2], low: f64, ok: &(dyn Fn(DVec2) -> bool + Sync)) -> Vec<Vec<DVec3>> {
    laid(w, l, low, w.op.leave, ok)
}

/// So much over the shape, or under it.
fn laid(w: &Work, l: &[DVec2], low: f64, over: f64, ok: &(dyn Fn(DVec2) -> bool + Sync)) -> Vec<Vec<DVec3>> {
    let at = |p: DVec2| p.extend(w.part.drop(p, &w.cut).map_or(low, |z| z + over).max(low));
    let tol = w.op.tolerance.clamp(0.002, 0.1) * 0.5;
    let mut out: Vec<Vec<DVec3>> = vec![];
    let mut now: Vec<DVec3> = vec![];
    fn between(a: DVec3, b: DVec3, at: &dyn Fn(DVec2) -> DVec3, tol: f64, deep: usize, out: &mut Vec<DVec3>) {
        let flat = a.truncate().distance(b.truncate());
        if deep > 0 && flat > 0.004 {
            let m = at(a.truncate().lerp(b.truncate(), 0.5));
            if (m.z - (a.z + b.z) / 2.0).abs() > tol || flat > 1.0 {
                between(a, m, at, tol, deep - 1, out);
                between(m, b, at, tol, deep - 1, out);
                return;
            }
        }
        // Up first and then over, down only after it: a wall in between is
        // not run through.
        if (b.z - a.z).abs() > 0.05 && flat <= 0.02 {
            let high = if b.z > a.z { a.truncate().extend(b.z) } else { b.truncate().extend(a.z) };
            out.push(high);
        }
        out.push(b);
    }
    let gap = (w.r * 0.3).clamp(0.1, 1.0);
    for e in l.windows(2) {
        let k = (e[0].distance(e[1]) / gap).ceil().max(1.0) as usize;
        for i in 0..=k {
            let p = e[0].lerp(e[1], i as f64 / k as f64);
            if !ok(p) {
                if now.len() > 1 {
                    out.push(std::mem::take(&mut now));
                }
                now.clear();
                continue;
            }
            let q = at(p);
            match now.last().copied() {
                None => now.push(q),
                Some(a) if a.truncate().distance(p) > 1e-9 => between(a, q, &at, tol, 9, &mut now),
                _ => {}
            }
        }
    }
    if now.len() > 1 {
        out.push(now);
    }
    out.iter().map(|l| thin3(l, tol)).collect()
}

pub fn finish(w: &mut Work) -> Result<(), String> {
    let low = w.op.depth.map_or(w.part.lo.z, |d| w.part.hi.z - d) + w.op.leave;
    if w.top - low > w.tool.length + 1e-6 && w.part.hi.z - low > w.tool.length {
        w.note(format!("The part is {} mm deep, but the tool stands out only {} mm: the check tells if its holder meets anything.", n(w.part.hi.z - low), n(w.tool.length)));
    }
    let over = w.op.step_over.max(0.02);
    // Where its middle goes: over what was selected, or the whole part.
    let whole = w.sight.faces.empty();
    let area = if whole { w.part.above(low - w.op.leave).filled().grow(w.r * 0.5) } else { w.sight.faces.grow(0.02) };
    let area = w.kept(area);
    let whole = whole && w.sight.contain.is_none() && w.sight.avoid.is_none();
    let Some((lo, hi)) = area.bounds() else { return Err("There is nothing to finish.".into()) };
    let rim = area.rim();
    let left = left_by(w, lo, hi, low)?;
    if left.as_ref().is_some_and(|g| g.z.iter().all(|z| *z <= 0.0)) {
        return Err(crate::NOTHING.into());
    }
    let ok = |p: DVec2| rim.has(p) && left.as_ref().is_none_or(|g| {
        let q = ((p - g.lo) / g.cell).round();
        let (x, y) = (q.x as usize, q.y as usize);
        x < g.n[0] && y < g.n[1] && g.z[y * g.n[0] + x] > 0.0
    });
    let size = hi - lo;
    if (size.max_element() / over) > 20_000.0 {
        return Err("The stepover is too small for so large a part.".into());
    }
    let ways: Vec<Vec<DVec2>> = match w.op.kind {
        OpKind::Parallel => {
            let (rot, back) = (DVec2::from_angle(-w.op.angle.to_radians()), DVec2::from_angle(w.op.angle.to_radians()));
            let turned = Area(area.0.iter().map(|s| s.iter().map(|l| l.iter().map(|p| rot.rotate(DVec2::from_array(*p)).to_array()).collect()).collect()).collect());
            rows(&turned, over).into_iter().map(|s| s.iter().map(|p| back.rotate(*p)).collect()).collect()
        }
        OpKind::Radial | OpKind::Spiral => {
            let c = middle(w, lo, hi);
            let far = [lo, hi, DVec2::new(lo.x, hi.y), DVec2::new(hi.x, lo.y)].iter().map(|p| p.distance(c)).fold(0.0, f64::max);
            if w.op.kind == OpKind::Spiral {
                let turns = far / over;
                let k = (turns * 90.0) as usize;
                vec![(0..=k).map(|i| { let a = i as f64 / 90.0 * TAU; c + DVec2::from_angle(if w.op.climb { a } else { -a }) * (over * a / TAU) }).collect()]
            } else {
                let k = (TAU * far / over / 2.0).ceil().max(6.0) as usize * 2;
                // (Not all of them to the very middle.)
                (0..k).map(|i| { let u = DVec2::from_angle(i as f64 / k as f64 * TAU); let from = if i % 8 == 0 { 0.0 } else if i % 4 == 0 { far * 0.1 } else if i % 2 == 0 { far * 0.25 } else { far * 0.5 }; vec![c + u * from, c + u * far] }).collect()
            }
        }
        OpKind::Scallop => return scallop(w, &area, &rim, low, over, &ok),
        _ => return waterline(w, lo, hi, low, &rim, &ok, whole),
    };
    let count = ways.len();
    let lines: Vec<Vec<Vec<DVec3>>> = {
        let w = &*w;
        many(count, |i| if (w.tell)(0.95 * i as f64 / count as f64) { vec![] } else { draped(w, &ways[i], low, &ok) })
    };
    if (w.tell)(0.95) {
        return Err("Stopped.".into());
    }
    let mut lines: Vec<Vec<DVec3>> = lines.concat();
    if lines.is_empty() {
        return Err("There is nothing to finish.".into());
    }
    // One after the other, there and back.
    let turnable = w.op.kind != OpKind::Spiral;
    let mut order = vec![];
    if w.op.kind == OpKind::Parallel || w.op.kind == OpKind::Radial {
        let mut at: Option<DVec3> = None;
        let mut first = 0;
        let mut used = vec![false; lines.len()];
        for _ in 0..lines.len() {
            while used[first] {
                first += 1;
            }
            let pick = match at {
                None => (first, false),
                Some(p) => (first..(first + 60).min(lines.len())).filter(|i| !used[*i]).flat_map(|i| [(i, false, lines[i][0].distance(p)), (i, true, lines[i][lines[i].len() - 1].distance(p))]).min_by(|a, b| a.2.total_cmp(&b.2)).map(|x| (x.0, x.1)).unwrap(),
            };
            used[pick.0] = true;
            let l = &lines[pick.0];
            at = Some(if pick.1 { l[0] } else { l[l.len() - 1] });
            order.push(pick);
        }
    } else {
        order = (0..lines.len()).map(|i| (i, false)).collect();
    }
    for (i, flip) in order {
        let mut l = std::mem::take(&mut lines[i]);
        if flip && turnable {
            l.reverse();
        }
        on_to(w, &l, low, over, &ok);
        w.pen.along(&l, For::Cut);
    }
    w.pen.up();
    Ok(())
}

/// From one way to the next: over the shape if it is beside, else over all.
fn on_to(w: &mut Work, l: &[DVec3], low: f64, over: f64, ok: &(dyn Fn(DVec2) -> bool + Sync)) {
    let first = l[0];
    if let Some(a) = w.pen.at.filter(|a| a.z < w.pen.over - 1e-6) && a.truncate().distance(first.truncate()) < (over * 3.0).max(w.r * 0.5) {
        let way = draped(w, &[a.truncate(), first.truncate()], low, ok);
        let (Some(p), true) = (way.first(), way.len() == 1) else { return down(w, first) };
        if p[0].distance(a) < 0.1 && p[p.len() - 1].distance(first) < 0.1 {
            for p in p {
                w.pen.line(*p, For::Cut);
            }
            w.pen.line(first, For::Cut);
            return;
        }
    }
    down(w, first);
}

fn down(w: &mut Work, p: DVec3) {
    w.pen.hop(p.truncate());
    // After a thicker tool no more stands there than that one is thick. (If
    // it does, the check finds the rapid in it.)
    let free = if w.op.rest > w.tool.diameter { (p.z + w.op.rest / 2.0).min(w.top.max(p.z)) } else { w.top.max(p.z) };
    w.pen.rapid(p.truncate().extend((free + 1.0).min(w.pen.over)));
    w.pen.line(p, For::Plunge);
}

/// The middle of a round shape: of the part, or of what was selected.
fn middle(w: &Work, lo: DVec2, hi: DVec2) -> DVec2 {
    if let Some(b) = w.sight.bores.first() { b.at } else { (lo + hi) / 2.0 }
}

/// Where a thicker tool left more than a hair: 1 there, else 0.
fn left_by(w: &Work, lo: DVec2, hi: DVec2, low: f64) -> Result<Option<Grid>, String> {
    if w.op.rest <= w.tool.diameter {
        return Ok(None);
    }
    let big = Cutter::ball(w.op.rest / 2.0);
    let cell = (w.r / 4.0).max((hi - lo).max_element() / 700.0);
    let (lo, hi) = (lo - big.r - cell, hi + big.r + cell);
    let h = Grid::new(lo, hi, cell, |p| w.part.drop(p, &big).unwrap_or(low).max(low));
    if (w.tell)(0.1) {
        return Err("Stopped.".into());
    }
    let disc = |r: f64| { let k = (r / cell) as i64; (-k..=k).flat_map(|y| (-k..=k).map(move |x| (x, y))).map(|(x, y)| (x, y, DVec2::new(x as f64, y as f64).length() * cell)).filter(|c| c.2 <= r).collect::<Vec<_>>() };
    let look = |x: usize, y: usize, d: &(i64, i64, f64)| {
        let (x, y) = (x as i64 + d.0, y as i64 + d.1);
        (x >= 0 && y >= 0 && x < h.n[0] as i64 && y < h.n[1] as i64).then(|| y as usize * h.n[0] + x as usize)
    };
    // What it leaves standing...
    let wide = disc(big.r);
    let stands: Vec<f64> = many(h.n[1], |y| (0..h.n[0]).map(|x| wide.iter().filter_map(|d| look(x, y, d).map(|i| h.z[i] + big.up(d.2))).fold(f64::MAX, f64::min)).collect::<Vec<_>>()).concat();
    if (w.tell)(0.3) {
        return Err("Stopped.".into());
    }
    // ...and how high that holds this one.
    let small = disc(w.r);
    let z = many(h.n[1], |y| (0..h.n[0]).map(|x| {
        let own = w.part.drop(h.at(x, y), &w.cut).unwrap_or(low).max(low);
        let on = small.iter().filter_map(|d| look(x, y, d).map(|i| stands[i] - w.cut.up(d.2))).fold(f64::MIN, f64::max);
        f64::from(on > own + 0.03 + cell * 0.05)
    }).collect::<Vec<_>>()).concat();
    Ok(Some(Grid { z, ..h }))
}

fn waterline(w: &mut Work, lo: DVec2, hi: DVec2, low: f64, rim: &Rim, ok: &(dyn Fn(DVec2) -> bool + Sync), whole: bool) -> Result<(), String> {
    let cell = (w.r * 0.18).clamp(0.05, 0.6).max((hi - lo).max_element() / if cfg!(target_arch = "wasm32") { 500.0 } else { 1400.0 });
    let far = w.r + w.op.leave + 2.0 * cell;
    let (gl, gh) = if whole { (w.part.lo.truncate() - far, w.part.hi.truncate() + far) } else { (lo - far, hi + far) };
    let leave = w.op.leave;
    let cut = w.cut;
    let part = w.part;
    let height = |p: DVec2| part.drop(p, &cut).map_or(f64::MIN, |z| z + leave);
    let g = Grid::new(gl, gh, cell, height);
    if (w.tell)(0.4) {
        return Err("Stopped.".into());
    }
    let top = w.part.hi.z;
    let levels: Vec<f64> = steps(top, low, w.op.step_down).iter().map(|s| s.1).collect();
    let count = levels.len();
    let lines: Vec<Vec<(Vec<DVec2>, bool)>> = {
        let w = &*w;
        // (A hair lower than a floor there is no line.)
        many(count, |i| if (w.tell)(0.4 + 0.5 * i as f64 / count as f64) { vec![] } else { let z = levels[i]; g.lines(z + 1e-4, &|p| height(p) > z + 1e-4) })
    };
    if (w.tell)(0.95) {
        return Err("Stopped.".into());
    }
    let mut any = false;
    for (z, l) in levels.iter().zip(lines) {
        for (l, closed) in l {
            // The part is on the left; climbing has it on the right.
            let l: Vec<DVec2> = if w.op.climb { l.into_iter().rev().collect() } else { l };
            let may = |p: DVec2| (whole || rim.has(p)) && (w.op.rest <= w.tool.diameter || ok(p));
            let mut pieces: Vec<Vec<DVec2>> = vec![];
            if closed && l.iter().all(|p| may(*p)) {
                let l = begun(&l, w.pen.at.map_or(l[0], |p| p.truncate()));
                if turn(l.iter().copied()).abs() < 0.01 {
                    continue;
                }
                pieces.push(l.iter().chain(&l[..1]).copied().collect());
            } else {
                let k = l.len();
                let from = if closed { (0..k).find(|i| !may(l[*i])).unwrap_or(0) } else { 0 };
                let mut now = vec![];
                for i in 0..k {
                    let p = l[(from + i) % k];
                    if may(p) { now.push(p) } else if !now.is_empty() { pieces.push(std::mem::take(&mut now)) }
                }
                pieces.push(now);
            }
            for l in pieces.into_iter().filter(|l| l.len() > 2) {
                let first = l[0].extend(*z);
                match w.pen.at.filter(|a| a.z < w.pen.over - 1e-6 && a.truncate().distance(l[0]) < (w.op.step_down * 2.0).max(w.r * 0.6) && a.z >= *z) {
                    // Over first and then down: a slanting way would cut a
                    // round tool into what is between.
                    Some(a) if a.z - z < w.op.step_down * 1.5 => {
                        w.pen.line(l[0].extend(a.z), For::Lead);
                        w.pen.line(first, For::Lead);
                    }
                    _ => down(w, first),
                }
                w.pen.along(&l.iter().map(|p| p.extend(*z)).collect::<Vec<_>>(), For::Cut);
                any = true;
            }
        }
    }
    w.pen.up();
    if any { Ok(()) } else { Err("It has no walls to go round. For flat shapes use Parallel or Constant Stepover.".into()) }
}

/// Lines as far from each other on the surface, not seen from above.
fn scallop(w: &mut Work, area: &Area, rim: &Rim, low: f64, over: f64, ok: &(dyn Fn(DVec2) -> bool + Sync)) -> Result<(), String> {
    let (lo, hi) = area.bounds().unwrap();
    let cell = (over * 0.5).min(w.r * 0.25).max((hi - lo).max_element() / if cfg!(target_arch = "wasm32") { 500.0 } else { 1200.0 });
    let part = w.part;
    let (cut, leave) = (w.cut, w.op.leave);
    let g = Grid::new(lo, hi, cell, |p| part.drop(p, &cut).map_or(low, |z| z + leave).max(low));
    if (w.tell)(0.3) {
        return Err("Stopped.".into());
    }
    // How far each point is from the rim, over the shape: the nearest first.
    let k = g.z.len();
    let is: Vec<bool> = many(g.n[1], |y| (0..g.n[0]).map(|x| rim.has(g.at(x, y))).collect::<Vec<_>>()).concat();
    let mut d = vec![f64::MAX; k];
    let mut done = vec![false; k];
    #[derive(PartialEq)]
    struct Next(f64, usize);
    impl Eq for Next {}
    impl PartialOrd for Next { fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) } }
    impl Ord for Next { fn cmp(&self, o: &Self) -> std::cmp::Ordering { o.0.total_cmp(&self.0) } }
    let mut heap = std::collections::BinaryHeap::new();
    let wide = g.n[0];
    for i in 0..k {
        if !is[i] {
            d[i] = 0.0;
            done[i] = true;
            continue;
        }
        let p = g.at(i % wide, i / wide);
        if let Some((far, _)) = rim.nearest(p, cell * 1.5) {
            d[i] = far;
            heap.push(Next(far, i));
        }
    }
    while let Some(Next(x, i)) = heap.pop() {
        if done[i] || x > d[i] {
            continue;
        }
        done[i] = true;
        for j in [i.wrapping_sub(1), i + 1, i.wrapping_sub(wide), i + wide] {
            if j >= k || done[j] {
                continue;
            }
            // From its two sides, each as long as the shape is steep.
            let side = |a: usize, b: usize| {
                let f = |n: usize| (n < k && done[n] && is[n]).then(|| (d[n], cell.hypot(g.z[n] - g.z[j])));
                match (f(a), f(b)) { (Some(p), Some(q)) => Some(if p.0 + p.1 < q.0 + q.1 { p } else { q }), (p, q) => p.or(q) }
            };
            let (a, b) = (side(j.wrapping_sub(1), j + 1), side(j.wrapping_sub(wide), j + wide));
            let one = |p: (f64, f64)| p.0 + p.1;
            let v = match (a, b) {
                (Some(p), Some(q)) => {
                    // ((v - a) / ha)^2 + ((v - b) / hb)^2 = 1
                    let (u, v) = (1.0 / (p.1 * p.1), 1.0 / (q.1 * q.1));
                    let (s, m) = (u + v, u * p.0 + v * q.0);
                    let e = m * m - s * (u * p.0 * p.0 + v * q.0 * q.0 - 1.0);
                    let both = if e >= 0.0 { (m + e.sqrt()) / s } else { f64::MAX };
                    if both >= p.0.max(q.0) { both.min(one(p)).min(one(q)) } else { one(p).min(one(q)) }
                }
                (p, q) => p.or(q).map_or(f64::MAX, one),
            };
            if v < d[j] {
                d[j] = v;
                heap.push(Next(v, j));
            }
        }
    }
    if (w.tell)(0.6) {
        return Err("Stopped.".into());
    }
    let most = d.iter().copied().filter(|x| *x < f64::MAX).fold(0.0, f64::max);
    let far = Grid { z: d.iter().map(|x| if *x == f64::MAX { 0.0 } else { *x }).collect(), ..g };
    // Between the points of the grid as it lies between them.
    let at = |p: DVec2| {
        let q = (p - far.lo) / far.cell;
        let (x, y) = ((q.x as usize).min(far.n[0] - 2), (q.y as usize).min(far.n[1] - 2));
        let (u, v) = (q.x - x as f64, q.y - y as f64);
        let z = |x: usize, y: usize| far.z[y * far.n[0] + x];
        (z(x, y) * (1.0 - u) + z(x + 1, y) * u) * (1.0 - v) + (z(x, y + 1) * (1.0 - u) + z(x + 1, y + 1) * u) * v
    };
    let count = (most / over).ceil() as usize + 1;
    let ways: Vec<Vec<Vec<DVec3>>> = {
        let w = &*w;
        many(count, |i| {
            if (w.tell)(0.6 + 0.35 * i as f64 / count as f64) {
                return vec![];
            }
            let level = if i == 0 { 0.02 } else { (i as f64 * over).min(most * 0.999) };
            let l: Vec<Vec<DVec2>> = if i == 0 { area.loops().map(|l| l.iter().chain(&l[..1]).copied().collect()).collect() } else {
                far.lines(level, &|p| at(p) > level).into_iter().filter(|l| l.0.len() > 2).map(|(l, closed)| if closed { l.iter().chain(&l[..1]).copied().collect() } else { l }).collect()
            };
            l.iter().flat_map(|l| draped(w, l, low, &|p| ok(p) || i == 0 && w.op.rest <= w.tool.diameter)).collect()
        })
    };
    if (w.tell)(0.96) {
        return Err("Stopped.".into());
    }
    let all: Vec<Vec<DVec3>> = ways.concat();
    if all.is_empty() {
        return Err("There is nothing to finish.".into());
    }
    let always = |_: DVec2| true;
    for l in all {
        on_to(w, &l, low, over, &always);
        w.pen.along(&l, For::Cut);
    }
    w.pen.up();
    Ok(())
}


/// Lines from above laid on the shape, and cut in as deep all over.
pub fn project(w: &mut Work) -> Result<(), String> {
    if w.sight.lines.is_empty() {
        return Err("Select a sketch or edges to lay on the shape.".into());
    }
    let deep = w.op.depth.unwrap_or(0.2);
    let part = w.part;
    // Only where there is something under its middle.
    let on = |p: DVec2| part.top(p).is_some();
    let kept = |a: Area| w.kept(a).rim();
    let may = (w.sight.contain.is_some() || w.sight.avoid.is_some()).then(|| kept(w.block.area()));
    let ok = |p: DVec2| on(p) && may.as_ref().is_none_or(|m| m.has(p));
    let mut left: Vec<Vec<DVec2>> = w.sight.lines.iter().map(|l| l.iter().map(|p| p.truncate()).collect()).collect();
    let mut at = DVec2::ZERO;
    while !left.is_empty() {
        let near = |l: &Vec<DVec2>| l[0].distance(at).min(l[l.len() - 1].distance(at));
        let i = (0..left.len()).min_by(|a, b| near(&left[*a]).total_cmp(&near(&left[*b]))).unwrap();
        let mut l = left.swap_remove(i);
        if l[l.len() - 1].distance(at) < l[0].distance(at) {
            l.reverse();
        }
        at = l[l.len() - 1];
        for (_, to) in steps(0.0, -deep, w.op.step_down) {
            for l in laid(w, &l, w.part.lo.z - deep, to, &ok) {
                down(w, l[0]);
                w.pen.along(&l, For::Cut);
                w.pen.up();
            }
        }
    }
    if w.pen.steps.is_empty() { Err("The lines lie beside the part, seen from above.".into()) } else { Ok(()) }
}

/// Along the creases a tool runs in when it touches the shape on two sides.
pub fn pencil(w: &mut Work) -> Result<(), String> {
    let low = w.op.depth.map_or(w.part.lo.z, |d| w.part.hi.z - d) + w.op.leave;
    let area = if w.sight.faces.empty() { Area::rect(w.part.lo.truncate(), w.part.hi.truncate()) } else { w.sight.faces.grow(0.02) };
    let area = w.kept(area);
    let Some((lo, hi)) = area.bounds() else { return Err("There is nothing to finish.".into()) };
    let rim = area.rim();
    let part = w.part;
    let cut = w.cut;
    let most = if cfg!(target_arch = "wasm32") { 500.0 } else { 1200.0 };
    let cell = (w.r * 0.08).max((hi - lo).max_element() / most).max(0.02);
    let drop = |p: DVec2| part.drop(p, &cut).unwrap_or(f64::MIN);
    let g = Grid::new(lo - cell * 2.0, hi + cell * 2.0, cell, drop);
    if (w.tell)(0.5) {
        return Err("Stopped.".into());
    }
    // Where the slope turns up from one cell to the next, across which way,
    // and how much.
    let ways = [(1i64, 0i64), (0, 1), (1, 1), (1, -1)];
    let z = |x: i64, y: i64| if x < 0 || y < 0 || x as usize >= g.n[0] || y as usize >= g.n[1] { f64::MIN } else { g.z[y as usize * g.n[0] + x as usize] };
    let found: Vec<Vec<Option<DVec2>>> = many(g.n[1], |y| (0..g.n[0]).map(|x| {
        let (i, j) = (x as i64, y as i64);
        let c = z(i, j);
        let p = g.at(x, y);
        if c == f64::MIN || !rim.has(p) {
            return None;
        }
        let mut best: Option<(f64, DVec2)> = None;
        for (a, b) in ways {
            let (u, v) = (z(i - a, j - b), z(i + a, j + b));
            if u == f64::MIN || v == f64::MIN {
                continue;
            }
            let d = DVec2::new(a as f64, b as f64) * cell;
            let bend = (u + v - 2.0 * c) / d.length();
            if bend > 0.35 && best.is_none_or(|x| bend > x.0) {
                best = Some((bend, if v > u { d } else { -d }));
            }
        }
        // To where it begins to rise.
        let (_, d) = best?;
        let slope = c - drop(p - d);
        if !(slope.abs() < d.length() * 6.0) {
            return None;
        }
        let (mut a, mut b) = (0.0, 1.0);
        for _ in 0..12 {
            let m = (a + b) / 2.0;
            if drop(p + d * m) <= c + slope * m + 0.004 { a = m } else { b = m }
        }
        Some(p + d * a)
    }).collect());
    if (w.tell)(0.8) {
        return Err("Stopped.".into());
    }
    // Points near each other in a row: one for each place first.
    let near = cell * 2.6;
    let key = |p: DVec2| (((p.x - lo.x) / near).floor() as i64, ((p.y - lo.y) / near).floor() as i64);
    let mut bins: std::collections::HashMap<(i64, i64), Vec<usize>> = Default::default();
    let mut pts: Vec<DVec2> = vec![];
    for p in found.into_iter().flatten().flatten() {
        let (kx, ky) = key(p);
        let close = (-1..=1).any(|a| (-1..=1).any(|b| bins.get(&(kx + a, ky + b)).is_some_and(|l| l.iter().any(|i| pts[*i].distance(p) < cell * 0.9))));
        if !close {
            bins.entry((kx, ky)).or_default().push(pts.len());
            pts.push(p);
        }
    }
    let mut used = vec![false; pts.len()];
    let next = |at: DVec2, way: DVec2, used: &[bool]| {
        let (kx, ky) = key(at);
        (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b))).filter_map(|(a, b)| bins.get(&(kx + a, ky + b))).flatten().copied().filter(|i| !used[*i]).filter_map(|i| {
            let d = pts[i] - at;
            let l = d.length();
            let on = if way == DVec2::ZERO { 1.0 } else { d.dot(way) / l.max(1e-9) };
            (l < near && on > 0.3).then_some((l * (2.0 - on), i))
        }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    };
    let mut lines: Vec<Vec<DVec2>> = vec![];
    for i in 0..pts.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut l = std::collections::VecDeque::from([pts[i]]);
        for end in [false, true] {
            loop {
                let k = l.len();
                let (at, back) = if end { (l[0], l[(k - 1).min(4)]) } else { (l[k - 1], l[k.saturating_sub(5)]) };
                let Some(j) = next(at, (at - back).normalize_or_zero(), &used) else { break };
                used[j] = true;
                // (Those beside it are of the same line.)
                let (kx, ky) = key(pts[j]);
                let piece = [at, pts[j]];
                for a in -1..=1 {
                    for b in -1..=1 {
                        for o in bins.get(&(kx + a, ky + b)).into_iter().flatten() {
                            if crate::area::onto(piece, pts[*o]).distance(pts[*o]) < cell * 1.6 { used[*o] = true }
                        }
                    }
                }
                if end { l.push_front(pts[j]) } else { l.push_back(pts[j]) }
            }
        }
        let mut l: Vec<DVec2> = l.into();
        if l.len() > 8 && l[0].distance(l[l.len() - 1]) < near {
            l.push(l[0]);
        }
        let long: f64 = l.windows(2).map(|w| w[0].distance(w[1])).sum();
        if long > w.r {
            lines.push(crate::area::thin(&l, cell * 0.25));
        }
    }
    if lines.is_empty() {
        return Err("The shape has no inside corner that is tighter than this tool.".into());
    }
    let ok = |p: DVec2| rim.has(p);
    let mut at = lines[0][0];
    while !lines.is_empty() {
        let near = |l: &Vec<DVec2>| l[0].distance(at).min(l[l.len() - 1].distance(at));
        let i = (0..lines.len()).min_by(|a, b| near(&lines[*a]).total_cmp(&near(&lines[*b]))).unwrap();
        let mut l = lines.swap_remove(i);
        if l[l.len() - 1].distance(at) < l[0].distance(at) {
            l.reverse();
        }
        at = l[l.len() - 1];
        // (Not up and down upright corners.)
        let level: Vec<Vec<DVec3>> = draped(w, &l, low, &ok).iter().flat_map(|l| {
            let mut out: Vec<Vec<DVec3>> = vec![vec![l[0]]];
            for e in l.windows(2) {
                let steep = (e[1].z - e[0].z).abs() > 4.0 * e[0].truncate().distance(e[1].truncate()) && (e[1].z - e[0].z).abs() > 0.05;
                if steep { out.push(vec![e[1]]) } else { out.last_mut().unwrap().push(e[1]) }
            }
            out
        }).filter(|l| l.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() > w.r).collect();
        for l in level {
            down(w, l[0]);
            w.pen.along(&l, For::Cut);
            w.pen.up();
        }
    }
    if w.pen.steps.is_empty() { Err("There is nothing to finish.".into()) } else { Ok(()) }
}
