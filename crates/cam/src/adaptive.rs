//! Adaptive clearing: the tool goes where it bites no wider than it is told
//! to, and turns away from more. What is left is kept as the cells of a map.

use crate::Tell;
use crate::area::{Area, thin};
use crate::clear::{How, Strip};
use glam::DVec2;
use std::f64::consts::TAU;

#[derive(Clone)]
struct Map {
    lo: DVec2,
    c: f64,
    n: [usize; 2],
    /// Still there.
    left: Vec<bool>,
    /// To be cut here, and not left to the loop along the rim.
    want: std::sync::Arc<Vec<bool>>,
    /// The tool's middle may be here.
    ok: std::sync::Arc<Vec<bool>>,
    r: f64,
    /// About its rim, a hair within.
    ring: Vec<DVec2>,
}

struct Way {
    pts: Vec<DVec2>,
    /// Cells it cleared, and which.
    took: usize,
    cells: Vec<u32>,
    /// So far it went for nothing in the end.
    idle: f64,
}

impl Map {
    fn cell(&self, p: DVec2) -> Option<usize> {
        let q = (p - self.lo) / self.c;
        let (x, y) = (q.x.floor(), q.y.floor());
        (x >= 0.0 && y >= 0.0 && x < self.n[0] as f64 && y < self.n[1] as f64).then(|| y as usize * self.n[0] + x as usize)
    }

    fn mid(&self, i: usize) -> DVec2 {
        self.lo + DVec2::new((i % self.n[0]) as f64 + 0.5, (i / self.n[0]) as f64 + 0.5) * self.c
    }

    fn may(&self, p: DVec2) -> bool {
        self.cell(p).is_some_and(|i| self.ok[i])
    }

    /// How much of its rim is in material, 0 to 1.
    fn bite(&self, p: DVec2) -> f64 {
        self.ring.iter().filter(|u| self.cell(p + **u).is_some_and(|i| self.left[i])).count() as f64 / self.ring.len() as f64
    }

    fn cut(&mut self, p: DVec2, r: f64, cells: &mut Vec<u32>) -> usize {
        let a = ((p - r - self.lo) / self.c).floor().max(DVec2::ZERO);
        let b = ((p + r - self.lo) / self.c).ceil();
        let mut gone = 0;
        for y in a.y as usize..(b.y.max(0.0) as usize).min(self.n[1]) {
            for x in a.x as usize..(b.x.max(0.0) as usize).min(self.n[0]) {
                let i = y * self.n[0] + x;
                if self.left[i] && self.mid(i).distance_squared(p) <= r * r {
                    self.left[i] = false;
                    cells.push(i as u32);
                    gone += usize::from(self.want.get(i).is_none_or(|w| *w));
                }
            }
        }
        gone
    }

    /// On from a place, turning so that it bites as much as it should, until
    /// it cannot or there is nothing more to cut.
    fn follow(&mut self, start: DVec2, mut t: f64, side: f64, goal: f64, step: f64, most: usize) -> Way {
        let mut l = vec![start];
        let mut p = start;
        let (mut idle, mut took) = (0.0, 0);
        // What it clears for each mm lately, of what it should.
        let mut worth = 1.0;
        let full = goal_area(goal, self.r) * step;
        let mut cells = vec![];
        loop {
            // From a turn toward the material to one away from it: the first
            // that bites no more than it should.
            let mut found: Option<(f64, f64)> = None;
            let mut least: Option<(f64, f64)> = None;
            let quick = 0.42;
            let mut last = -quick;
            let mut k = -quick;
            while k < 2.6 {
                let q = p + DVec2::from_angle(t + side * k) * step;
                if self.may(q) {
                    let b = self.bite(q);
                    if b <= goal {
                        found = Some((k, b));
                        break;
                    }
                    if least.is_none_or(|l| b < l.1) {
                        least = Some((k, b));
                    }
                }
                last = k;
                k += 0.12;
            }
            let Some((mut k, mut b)) = found.or(least.filter(|l| l.1 < goal * 1.2 + 0.01)) else { break };
            if found.is_some() && k > -quick {
                // As near to it as can be.
                let (mut x, mut y) = (last, k);
                for _ in 0..4 {
                    let z = (x + y) / 2.0;
                    let q = p + DVec2::from_angle(t + side * z) * step;
                    let e = self.bite(q);
                    if self.may(q) && e <= goal { (y, b) = (z, e) } else { x = z }
                }
                k = y;
            }
            t += side * k;
            p += DVec2::from_angle(t) * step;
            l.push(p);
            let g = self.cut(p, self.r, &mut cells);
            took += g;
            if b <= 0.0 && g == 0 { idle += step } else { idle = 0.0 }
            worth += ((g as f64 * self.c * self.c / full).min(1.0) - worth) * (step / (4.0 * self.r));
            // Round and round for crumbs: they are left for the end.
            if idle > 1.5 * self.r || l.len() > most || worth < 0.05 {
                break;
            }
        }
        Way { pts: l, took, idle, cells }
    }

    /// How far each cell is from the nearest that `is`, in cells.
    fn far(&self, is: impl Fn(usize) -> bool) -> Vec<f32> {
        far(self.n, is)
    }
}

/// How wide a bite is that this much of the rim is told for, mm.
fn goal_area(goal: f64, r: f64) -> f64 {
    let front = (side() - goal * TAU).max(0.0);
    (r * (1.0 - (std::f64::consts::FRAC_PI_2 - front).cos())).max(0.02 * r)
}

fn far(n: [usize; 2], is: impl Fn(usize) -> bool) -> Vec<f32> {
    {
        let (w, h) = (n[0], n[1]);
        let big = 1e10f32;
        let mut d: Vec<f32> = (0..w * h).map(|i| if is(i) { 0.0 } else { big }).collect();
        let row = |get: &dyn Fn(usize) -> usize, n: usize, d: &mut Vec<f32>| {
            let f: Vec<f32> = (0..n).map(|i| d[get(i)]).collect();
            let (mut v, mut z) = (vec![0usize; n], vec![0f32; n + 1]);
            let mut k = 0;
            z[0] = f32::NEG_INFINITY;
            z[1] = f32::INFINITY;
            let at = |q: usize, p: usize| ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2 * q - 2 * p) as f32;
            for q in 1..n {
                let mut s = at(q, v[k]);
                while s <= z[k] {
                    k -= 1;
                    s = at(q, v[k]);
                }
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f32::INFINITY;
            }
            k = 0;
            for q in 0..n {
                while z[k + 1] < q as f32 {
                    k += 1;
                }
                let e = q as f32 - v[k] as f32;
                d[get(q)] = e * e + f[v[k]];
            }
        };
        for x in 0..w {
            row(&|y| y * w + x, h, &mut d);
        }
        for y in 0..h {
            row(&|x| y * w + x, w, &mut d);
        }
        d.iter().map(|d| d.sqrt()).collect()
    }
}

/// So far a step goes, in cells, and so far within its rim it is looked at.
const STEP: f64 = 2.5;
const IN: f64 = 0.5;

/// How far to its side the rim is seen to bite, of a quarter turn: what is
/// further back was within reach before the step.
fn side() -> f64 {
    (IN / STEP).acos()
}

/// How much of the rim is seen to bite along a wall at this stepover.
fn wanted(over: f64, r: f64) -> f64 {
    let front = std::f64::consts::FRAC_PI_2 - (1.0 - (over / r).clamp(0.02, 2.0)).acos();
    (side() - front).max(0.06) / TAU
}

pub fn ways(a: &Area, h: &How, block: &Area, tell: Tell) -> Result<Vec<Strip>, String> {
    // Rounder corners than the tool, so that it need not turn on the spot.
    let soft = a.grow(-h.r * 0.25).grow(h.r * 0.25).and(a);
    let a = if soft.size() > 0.5 * a.size() { &soft } else { a };
    // A thin skin stays for the loop along the rim, which comes last.
    let skin = (h.r * 0.1).max(h.r / 16.0).min(h.over * 0.5);
    let inner = a.grow(-skin);
    let a = &inner;
    let Some((lo, hi)) = a.bounds() else { return Ok(vec![]) };
    let (lo, hi) = (lo - h.r * 1.3, hi + h.r * 1.3);
    let c = (h.r / 16.0).max((hi - lo).max_element() / if cfg!(target_arch = "wasm32") { 900.0 } else { 2200.0 });
    if c > h.r / 3.0 {
        return Err("The tool is too thin for so large an area to be cleared adaptively. Use Pocket Out.".into());
    }
    let n = [((hi.x - lo.x) / c) as usize + 1, ((hi.y - lo.y) / c) as usize + 1];
    let (rim, near, want) = (a.rim(), a.grow(h.r + skin).and(block).rim(), a.grow(h.r - 1.5 * c).rim());
    let turns = 180;
    let mut m = Map { lo, c, n, left: vec![], want: Default::default(), ok: Default::default(), r: h.r, ring: (0..turns).map(|i| DVec2::from_angle(i as f64 / turns as f64 * TAU) * (h.r - IN * c)).collect() };
    let ids: Vec<DVec2> = (0..n[0] * n[1]).map(|i| m.mid(i)).collect();
    m.left = crate::many(n[1], |y| ids[y * n[0]..(y + 1) * n[0]].iter().map(|p| near.has(*p)).collect::<Vec<_>>()).concat();
    m.want = std::sync::Arc::new(crate::many(n[1], |y| ids[y * n[0]..(y + 1) * n[0]].iter().map(|p| want.has(*p)).collect::<Vec<_>>()).concat());
    m.ok = std::sync::Arc::new(crate::many(n[1], |y| ids[y * n[0]..(y + 1) * n[0]].iter().map(|p| rim.has(*p)).collect::<Vec<_>>()).concat());
    let all = (0..ids.len()).filter(|i| m.left[*i] && m.want[*i]).count().max(1);
    let mut gone = 0;
    let mut dead = vec![false; n[0] * n[1]];
    let side = if h.climb { 1.0 } else { -1.0 };
    let goal = wanted(h.over, h.r);
    let step = STEP * c;
    let mut out: Vec<Strip> = vec![];
    let mut at: Option<DVec2> = None;
    let clear = (h.r / c) as f32 - 0.6;
    // How far each cell is from what is left, as far as that matters; only
    // where something went it is seen anew.
    let reach = clear + 3.0;
    let mut free: Vec<f32> = m.far(|i| m.left[i] && m.want[i]).into_iter().map(|d| d.min(reach)).collect();
    // Eight to look ahead with, a third of the rim each.
    let rough = Map { ring: m.ring.iter().step_by(3).copied().collect(), ..m.clone() };
    let looks: Vec<std::sync::Mutex<Map>> = (0..8).map(|_| std::sync::Mutex::new(rough.clone())).collect();
    let mut news: Vec<u32> = vec![];
    // Places looked at before, and what was found there: it stands until
    // something goes that is as near as was looked.
    let mut known: Vec<(usize, Option<(usize, f64)>)> = vec![];
    let most = (6.0 * h.r / step) as usize;
    for _ in 0..200_000 {
        if !news.is_empty() {
            let (mut a, mut b) = ([usize::MAX; 2], [0; 2]);
            for i in &news {
                let p = [*i as usize % n[0], *i as usize / n[0]];
                a = [a[0].min(p[0]), a[1].min(p[1])];
                b = [b[0].max(p[0]), b[1].max(p[1])];
            }
            let k = reach as usize + 1;
            let (ia, ib) = ([a[0].saturating_sub(k), a[1].saturating_sub(k)], [(b[0] + k + 1).min(n[0]), (b[1] + k + 1).min(n[1])]);
            let (oa, ob) = ([ia[0].saturating_sub(k), ia[1].saturating_sub(k)], [(ib[0] + k).min(n[0]), (ib[1] + k).min(n[1])]);
            let size = [ob[0] - oa[0], ob[1] - oa[1]];
            let d = far(size, |i| { let j = (oa[1] + i / size[0]) * n[0] + oa[0] + i % size[0]; m.left[j] && m.want[j] });
            for y in ia[1]..ib[1] {
                for x in ia[0]..ib[0] {
                    free[y * n[0] + x] = d[(y - oa[1]) * size[0] + x - oa[0]].min(reach);
                }
            }
            let tile = |p: DVec2| { let q = (p - lo) / h.r; (q.x as i64, q.y as i64) };
            let gone: std::collections::HashSet<(i64, i64)> = news.iter().map(|i| tile(m.mid(*i as usize))).collect();
            known.retain(|k| { let t = tile(m.mid(k.0)); !(-8..=8).any(|x| (-8..=8).any(|y| gone.contains(&(t.0 + x, t.1 + y)))) });
            for l in &looks {
                let mut l = l.lock().unwrap();
                news.iter().for_each(|i| l.left[*i as usize] = false);
            }
            news.clear();
        }
        if tell(gone as f64 / all as f64) {
            return Err("Stopped.".into());
        }
        // Where it can go on from, through what is gone already.
        let mut from = vec![usize::MAX; n[0] * n[1]];
        let mut queue = std::collections::VecDeque::new();
        match at.and_then(|p| m.cell(p)) {
            Some(i) => {
                from[i] = i;
                queue.push_back(i);
            }
            // At first: from the outside, if there is one.
            None => for i in 0..from.len() {
                if m.ok[i] && free[i] >= clear {
                    from[i] = i;
                    queue.push_back(i);
                }
            },
        }
        let mut to: Vec<usize> = vec![];
        let near = |a: usize, b: usize| m.mid(a).distance(m.mid(b)) <= h.r * 0.35;
        while let Some(i) = queue.pop_front() {
            let (x, y) = (i % n[0], i / n[0]);
            let mut edge = false;
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let (x, y) = (x as i64 + dx, y as i64 + dy);
                if x < 0 || y < 0 || x >= n[0] as i64 || y >= n[1] as i64 {
                    continue;
                }
                let j = y as usize * n[0] + x as usize;
                if !m.ok[j] {
                    continue;
                }
                if free[j] < clear {
                    edge |= !dead[j] && !dead[i];
                } else if from[j] == usize::MAX {
                    from[j] = i;
                    queue.push_back(j);
                }
            }
            if edge && !to.iter().any(|t| near(*t, i)) {
                to.push(i);
            }
        }
        // Where to begin and which way: the nearest place from which it goes on
        // well, else where it clears most of all that are tried a bit.
        let mut best: Option<(usize, usize, f64)> = None;
        // (Looked at roughly, several at once.)
        for some in to.chunks(8) {
            let found = crate::many(some.len(), |i| {
                let mut m = looks[i].lock().unwrap();
                if let Some(k) = known.iter().find(|k| k.0 == some[i] || near(k.0, some[i]) && from[k.0] != usize::MAX) {
                    return (k.0, k.1);
                }
                let start = m.mid(some[i]);
                let mut here: Option<(usize, f64)> = None;
                // Those first that bite about as they should from the start.
                let mut ways: Vec<(f64, f64)> = (0..16).map(|k| k as f64 / 16.0 * TAU).filter_map(|t| {
                    let p = start + DVec2::from_angle(t) * step;
                    let b = if m.may(p) { m.bite(p) } else { 1.0 };
                    (b <= goal * 1.1).then_some((t, (b - goal).abs()))
                }).collect();
                ways.sort_by(|a, b| a.1.total_cmp(&b.1));
                for (t, _) in ways {
                    let w = m.follow(start, t, side, goal, step, most);
                    w.cells.iter().for_each(|i| m.left[*i as usize] = true);
                    let long = w.pts.len() > most && w.idle < h.r * 0.5;
                    let took = if long { w.took + usize::MAX / 2 } else { w.took };
                    if here.is_none_or(|x| took > x.0) {
                        here = Some((took, t));
                    }
                    if long {
                        break;
                    }
                }
                (some[i], here)
            });
            for f in &found {
                if !known.iter().any(|k| k.0 == f.0) {
                    known.push(*f);
                }
            }
            let found: Vec<Option<(usize, usize, f64)>> = found.into_iter().map(|(i, h)| h.map(|h| (h.0, i, h.1))).collect();
            // (Of those that go on well, the nearest.)
            if let Some(b) = found.iter().flatten().find(|b| b.0 > usize::MAX / 2) {
                best = Some(*b);
                break;
            }
            for f in found.into_iter().flatten() {
                if best.is_none_or(|b| f.0 > b.0) {
                    best = Some(f);
                }
            }
        }
        let best = best.filter(|b| b.0 as f64 * c * c > 0.03 * h.r * h.r);
        if best.is_none() && !to.is_empty() {
            for i in to {
                kill(&mut dead, &m, m.mid(i), h.r * 0.4);
            }
            continue;
        }
        let (start, t) = match best {
            Some((_, i, t)) => {
                let mut l = vec![m.mid(i)];
                let mut j = i;
                while from[j] != j {
                    j = from[j];
                    l.push(m.mid(j));
                }
                l.reverse();
                if let Some(p) = at {
                    l.insert(0, p);
                    let l = straight(&l, |p| m.cell(p).is_some_and(|i| free[i] >= clear - 0.6 && m.ok[i]));
                    out.push(Strip { link: true, ..Strip::new(l, false) });
                }
                (m.mid(i), t)
            }
            None => {
                // Down in the middle of what is left, where there is most room.
                let room = m.far(|i| !m.ok[i]);
                let best = (0..room.len()).filter(|i| m.ok[*i] && !dead[*i] && m.left[*i] && m.want[*i]).max_by(|a, b| room[*a].total_cmp(&room[*b]));
                let Some(i) = best.filter(|_| (0..ids.len()).filter(|i| m.left[*i] && m.want[*i]).count() as f64 * c * c > 0.02 * h.r * h.r) else { break };
                let p = m.mid(i);
                let round = (room[i] as f64 * c * 0.9).min(h.r * 0.8);
                if round < h.r * 0.15 {
                    // A slot no wider than the tool: the last loop does it.
                    kill(&mut dead, &m, p, h.r * 0.5);
                    continue;
                }
                gone += m.cut(p, h.r + round, &mut news);
                out.push(Strip { helix: round, ..Strip::new(vec![p, p + DVec2::X * 1e-3], false) });
                at = Some(p);
                continue;
            }
        };
        let Way { pts: mut l, took, idle, cells } = m.follow(start, t, side, goal, step, 400_000);
        gone += took;
        news.extend(cells);
        let drop = (idle / step) as usize;
        l.truncate((l.len() - drop.min(l.len() - 1)).max(1));
        at = l.last().copied();
        if l.len() < 2 {
            kill(&mut dead, &m, start, 2.0 * c);
            at = Some(start);
            // (The way there may stay: it does no harm.)
            continue;
        }
        out.push(Strip::new(thin(&l, h.tol.max(0.01)), false));
    }
    // Crumbs in the middle, that the last loop will not take.
    let last = a.grow(-h.r * 0.95).rim();
    let bits: Vec<Vec<DVec2>> = (0..m.left.len()).filter(|i| m.left[*i] && last.has(m.mid(*i))).map(|i| { let p = m.mid(i); [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].iter().map(|d| p + DVec2::from_array(*d) * c * 0.51).collect() }).collect();
    if !bits.is_empty() {
        out.extend(Area::joined(&bits).grow(h.r * 0.2).and(a).loops().map(|l| Strip::new(l, true)));
    }
    // Links that lead to nothing but the next link.
    let mut kept: Vec<Strip> = vec![];
    for s in out {
        match kept.last_mut().filter(|l| l.link && s.link) {
            Some(l) => l.pts.extend(s.pts),
            None => kept.push(s),
        }
    }
    if kept.last().is_some_and(|s| s.link) {
        kept.pop();
    }
    Ok(kept)
}

fn kill(dead: &mut [bool], m: &Map, p: DVec2, r: f64) {
    for (i, d) in dead.iter_mut().enumerate() {
        *d |= m.mid(i).distance_squared(p) <= r * r;
    }
}

/// As few corners as can be, all of it over where it is free.
fn straight(l: &[DVec2], free: impl Fn(DVec2) -> bool) -> Vec<DVec2> {
    let sees = |a: DVec2, b: DVec2| {
        let n = (a.distance(b) / 0.1).ceil().clamp(1.0, 2000.0) as usize;
        (1..n).all(|i| free(a.lerp(b, i as f64 / n as f64)))
    };
    let mut out = vec![l[0]];
    let mut i = 0;
    while i + 1 < l.len() {
        let mut j = i + 1;
        let mut leap = 1;
        while j + leap < l.len() && sees(l[i], l[j + leap]) {
            j += leap;
            leap *= 2;
        }
        out.push(l[j]);
        i = j;
    }
    out
}

/// The widest bite along ways, of what is still there, mm, and for how much
/// of the way it is over `told`: to be checked apart from how they were made.
pub fn widest(a: &Area, strips: &[Strip], r: f64, told: f64) -> (f64, f64) {
    let (lo, hi) = a.bounds().unwrap();
    let c = r / 30.0;
    let (lo, hi) = (lo - r * 1.2, hi + r * 1.2);
    let n = [((hi.x - lo.x) / c) as usize + 1, ((hi.y - lo.y) / c) as usize + 1];
    let near = a.grow(r).rim();
    let k = 360;
    let mut m = Map { lo, c, n, left: vec![], want: Default::default(), ok: Default::default(), r, ring: (0..k).map(|i| DVec2::from_angle(i as f64 / k as f64 * TAU) * (r - IN * c)).collect() };
    m.left = (0..n[0] * n[1]).map(|i| near.has(m.mid(i))).collect();
    // (What is seen is less by what lies behind the step.)
    let wide = |b: f64| {
        let turn = if b > 0.0 { b * TAU + std::f64::consts::FRAC_PI_2 - side() } else { 0.0 };
        r * (1.0 - turn.min(std::f64::consts::PI).cos())
    };
    let (mut most, mut past, mut all) = (0f64, 0.0, 0.0);
    for s in strips {
        if s.helix > 0.0 {
            m.cut(s.pts[0], r + s.helix, &mut vec![]);
            continue;
        }
        for w in s.pts.windows(2) {
            let n = (w[0].distance(w[1]) / (STEP * c)).ceil().max(1.0) as usize;
            for i in 1..=n {
                let p = w[0].lerp(w[1], i as f64 / n as f64);
                let b = m.bite(p);
                let long = w[0].distance(w[1]) / n as f64;
                all += long;
                if wide(b) > told { past += long }
                most = most.max(b);
                m.cut(p, m.r, &mut vec![]);
            }
        }
    }
    (wide(most), past / all.max(1e-9))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mendy_document::cam::{Entry, Pattern};

    #[test]
    fn never_wider_than_told() {
        let island = Area::disc(DVec2::new(45.0, 20.0), 6.0);
        for (name, t) in [("pocket", Area::rect(DVec2::ZERO, DVec2::new(60.0, 40.0))), ("island", Area::rect(DVec2::ZERO, DVec2::new(60.0, 40.0)).minus(&island))] {
            let h = How { r: 3.0, over: 1.2, pattern: Pattern::Adaptive, climb: true, entry: Entry::Helix, ramp: 0.05, angle: 0.0, tol: 0.01 };
            let a = t.grow(-3.0);
            let w = ways(&a, &h, &t, &|_| false).unwrap();
            let (most, past) = widest(&a, &w, 3.0, 1.2 * 1.3);
            let long: f64 = w.iter().map(|s| s.pts.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>()).sum();
            eprintln!("{name}: widest {most:.2}, {:.2} % over, {} ways, {long:.0} mm", past * 100.0, w.len());
            assert!(most < 2.4 && past < 0.01, "{name}: {most} {past}");
            // All but the walls is gone.
            let l: Vec<Area> = w.iter().map(|s| Area::along(&s.pts, 3.0 + s.helix)).collect();
            let gone = l.iter().fold(Area::default(), |s, a| s.union(a));
            let left = a.grow(-2.9).minus(&gone).size();
            assert!(left < 0.5, "{name}: {left}");
            assert!(long < 6000.0, "{long}");
        }
    }
}
