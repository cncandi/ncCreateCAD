use super::*;
use crate::path::{For, How, Move, Step};
use crate::shape::tests::block;
use mendy_document::cam::*;

fn b(x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> Vec<[DVec3; 3]> {
    block(DVec3::new(x0, y0, z0), DVec3::new(x1, y1, z1))
}

/// 80 x 60 x 20 with a pocket of 50 x 30, 12 deep, and an island in it 6 below
/// the top.
fn tray() -> Vec<[DVec3; 3]> {
    [b(0.0, 0.0, 0.0, 80.0, 60.0, 8.0), b(0.0, 0.0, 0.0, 15.0, 60.0, 20.0), b(65.0, 0.0, 0.0, 80.0, 60.0, 20.0), b(0.0, 0.0, 0.0, 80.0, 15.0, 20.0), b(0.0, 45.0, 0.0, 80.0, 60.0, 20.0), b(35.0, 25.0, 0.0, 45.0, 35.0, 14.0)].concat()
}

/// Round about Z, from its outline (z, r) going up; ends closed.
pub fn turned(l: &[(f64, f64)]) -> Vec<[DVec3; 3]> {
    let k = 96;
    let p = |i: usize, (z, r): (f64, f64)| { let a = i as f64 / k as f64 * std::f64::consts::TAU; DVec3::new(r * a.cos(), r * a.sin(), z) };
    let mut t = vec![];
    for w in l.windows(2) {
        for i in 0..k {
            let q = [p(i, w[0]), p(i + 1, w[0]), p(i + 1, w[1]), p(i, w[1])];
            t.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]].into_iter().filter(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() > 1e-12));
        }
    }
    t
}

struct Shop {
    cam: Cam,
    part: Vec<[DVec3; 3]>,
    sights: Vec<Sight>,
    /// The setup before, and what it left.
    before: Option<(Frame, Block, check::Left)>,
}

impl Shop {
    fn new(part: Vec<[DVec3; 3]>) -> Shop {
        let mut cam = Cam::new(None);
        cam.new_setup(SetupKind::Mill);
        cam.setups[0].up = mendy_document::simulation::Way { toward: mendy_document::simulation::Toward::Z, reverse: false };
        Shop { cam, part, sights: vec![], before: None }
    }

    fn lathe(part: Vec<[DVec3; 3]>) -> Shop {
        let mut s = Shop::new(part);
        s.cam.setups.clear();
        s.cam.new_setup(SetupKind::Lathe);
        s.cam.setups[0].up = mendy_document::simulation::Way { toward: mendy_document::simulation::Toward::Z, reverse: false };
        s
    }

    fn tool(&mut self, k: ToolKind, d: f64) -> u32 {
        let n = self.cam.add_tool(k, d);
        let t = self.cam.tools.last_mut().unwrap();
        (t.flute, t.length) = (t.flute.max(25.0), t.length.max(45.0));
        n
    }

    fn op(&mut self, k: OpKind, t: u32, sight: Sight, set: impl FnOnce(&mut Op)) {
        let mut o = Op::new(k, t);
        o.name = self.cam.setups[0].fresh_name(k);
        o.suit(&self.cam.tool(t).unwrap().clone(), self.cam.stuff);
        set(&mut o);
        self.cam.setups[0].ops.push(o);
        self.sights.push(sight);
    }

    /// Selected things are in the space of the part.
    fn job(&self) -> Job {
        let (f, block) = placed(&self.cam.setups[0], self.part.iter().flatten().copied(), None, self.before.as_ref().map(|b| (b.0, b.1)));
        let part = Shape::new(self.part.iter().map(|t| t.map(|p| f.to(p))).collect());
        let d = f.at;
        let mv = |a: &Area| Area(a.0.iter().map(|s| s.iter().map(|l| l.iter().map(|p| [p[0] - d.x, p[1] - d.y]).collect()).collect()).collect());
        let sights = self.sights.iter().map(|s| Sight {
            floors: s.floors.iter().map(|(a, z)| (mv(a), z - d.z)).collect(),
            faces: mv(&s.faces),
            lines: s.lines.iter().map(|l| l.iter().map(|p| f.to(*p)).collect()).collect(),
            bores: s.bores.iter().map(|b| Bore { at: b.at - d.truncate(), top: b.top - d.z, bottom: b.bottom - d.z, ..*b }).collect(),
            spans: s.spans.iter().map(|s| (s.0 - d.z, s.1 - d.z, s.2)).collect(),
            some: s.some,
            contain: s.contain.as_ref().map(mv),
            avoid: s.avoid.as_ref().map(mv),
            walls: s.walls.iter().map(|w| w.iter().map(|t| t.map(|p| f.to(p))).collect()).collect(),
        }).collect();
        let holds = hold::solids(&self.cam.setups[0].holds, &block, self.cam.setups[0].kind);
        Job { cam: self.cam.clone(), setup: 0, part, block, sights, holds, before: self.before.as_ref().map(|b| Before { left: b.2.clone(), was: b.0, now: f }), roll: f.roll, cloud: Default::default() }
    }

    fn run(&self) -> (Job, Vec<Path>, check::Trial) {
        let j = self.job();
        let begin = std::time::Instant::now();
        let mut p: Vec<Path> = plan(&j, &|_, _| false).into_iter().map(|(i, r)| r.unwrap_or_else(|e| panic!("{}: {e}", j.cam.setups[0].ops[i].name))).collect();
        let planned = begin.elapsed();
        let t = check::run(&j, &mut p, 400_000, &|_| false).unwrap();
        eprintln!("planned in {planned:.1?}, checked in {:.1?}", begin.elapsed() - planned);
        for (p, m) in p.iter().zip(&t.minutes) {
            eprintln!("{}: {} steps, {m:.1} min {:?}", p.name, p.steps.len(), p.notes);
        }
        (j, p, t)
    }

    /// Nothing wrong, and nothing left thicker than `most` over the part but
    /// near walls.
    fn good(&self, most: f32) -> (Job, Vec<Path>, check::Trial) {
        let (j, p, t) = self.run();
        assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
        let o = t.left.over(&j.part);
        let mut under = o.iter().copied().skip(1).fold(0f32, f32::min);
        let left = match &t.left {
            check::Left::Mill { n, .. } => {
                let near = |i: usize| { let (x, y) = (i % n[0], i / n[0]); x > 1 && y > 1 && x + 2 < n[0] && y + 2 < n[1] && (y - 2..=y + 2).all(|y| (x - 2..=x + 2).all(|x| (o[y * n[0] + x] - o[i]).abs() < most)) };
                // (Cells right on a wall belong to either side of it.)
                under = (0..o.len()).filter(|i| near(*i)).map(|i| o[i]).fold(0f32, f32::min);
                (0..o.len()).filter(|i| o[*i] > most && near(*i)).count() as f64 / o.len() as f64
            }
            _ => o[1..o.len() - 1].iter().filter(|o| **o > most).count() as f64 / o.len() as f64,
        };
        eprintln!("left: {:.3} %", left * 100.0);
        assert!(left < 0.004, "{} % is left", left * 100.0);
        assert!(under > -0.05 || matches!(t.left, check::Left::Bar { .. }), "{under}");
        (j, p, t)
    }
}

fn floor(z: f64) -> Sight {
    let a = Area::rect(DVec2::new(15.0, 15.0), DVec2::new(65.0, 45.0)).minus(&Area::rect(DVec2::new(35.0, 25.0), DVec2::new(45.0, 35.0)));
    Sight { floors: vec![(a, z)], some: true, ..Default::default() }
}

#[test]
fn a_tray_all_round() {
    for (pattern, entry) in [(Pattern::Offset, Entry::Ramp), (Pattern::Zigzag, Entry::Helix), (Pattern::Adaptive, Entry::Helix)] {
        for climb in [true, false] {
            eprintln!("{pattern:?}, climbing {climb}");
            let mut s = Shop::new(tray());
            let (f, e) = (s.tool(ToolKind::FaceMill, 25.0), s.tool(ToolKind::EndMill, 6.0));
            s.op(OpKind::Face, f, Sight::default(), |_| {});
            s.op(OpKind::Pocket, e, floor(8.0), |o| { o.pattern = pattern; o.entry = entry; o.climb = climb; o.step_down = 4.0; });
            // The island's own top, which the levels of that one miss.
            s.op(OpKind::Pocket, e, Sight { floors: vec![(Area::rect(DVec2::new(35.0, 25.0), DVec2::new(45.0, 35.0)), 14.0)], some: true, ..Default::default() }, |o| o.climb = climb);
            s.op(OpKind::Contour, e, Sight::default(), |o| { o.climb = climb; o.step_down = 4.0; });
            // (Corners keep the tool's radius.)
            s.good(0.2);
        }
    }
}

#[test]
fn climbing_goes_the_right_way_about() {
    for climb in [true, false] {
        let mut s = Shop::new(tray());
        let e = s.tool(ToolKind::EndMill, 6.0);
        s.op(OpKind::Contour, e, Sight::default(), |o| o.climb = climb);
        let (_, p, _) = s.run();
        let l: Vec<DVec2> = p[0].steps.iter().filter_map(|s| if let Step::Go(m) = s && m.why == For::Cut { Some(m.to.truncate()) } else { None }).collect();
        // Outside of a part: clockwise, with the part on its right.
        assert_eq!(area::turn(l.iter().copied()) < 0.0, climb);
    }
}

#[test]
fn tabs_hold_it() {
    let mut s = Shop::new(b(0.0, 0.0, 0.0, 60.0, 40.0, 6.0));
    let e = s.tool(ToolKind::EndMill, 4.0);
    s.op(OpKind::Contour, e, Sight::default(), |o| { o.tabs = 4; o.tab_height = 1.5; });
    let (j, _, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    let check::Left::Mill { lo, cell, n, z, bottom, .. } = &t.left else { panic!() };
    // Along the middle of the groove: four places that still stand.
    let g = j.part.above(j.part.lo.z).grow(1.0);
    let l = g.loops().next().unwrap();
    let mut was = false;
    let mut count = 0;
    for w in l.windows(2).chain([&[l[l.len() - 1], l[0]][..]]) {
        let k = (w[0].distance(w[1]) / 0.3).ceil() as usize;
        for i in 0..k {
            let q = ((w[0].lerp(w[1], i as f64 / k as f64) - lo) / cell).round();
            let stands = z[q.y as usize * n[0] + q.x as usize] > bottom + 1.0;
            count += usize::from(stands && !was);
            was = stands;
        }
    }
    assert_eq!(count, 4);
}

/// The hole begins under a recess that is thinner than the center drill.
#[test]
fn a_center_drill_stays_in_the_hole() {
    let mut s = Shop::new(turned(&[(0.0, 0.0), (0.0, 20.0), (20.0, 20.0), (20.0, 2.4), (14.0, 2.4), (14.0, 2.0), (4.0, 2.0), (4.0, 0.0)]));
    let c = s.tool(ToolKind::SpotDrill, 6.0);
    let hole = Sight { bores: vec![Bore { at: DVec2::ZERO, r: 2.0, top: 14.0, bottom: 4.0 }], some: true, ..Default::default() };
    s.op(OpKind::Drill, c, hole.clone(), |_| {});
    let (_, _, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    // Told to go deeper by its tool's shape alone, it is found.
    let (j, mut p, _) = s.run();
    let h = p[0].steps.iter_mut().find_map(|s| if let Step::Hole(h) = s { Some(h) } else { None }).unwrap();
    h.to -= 3.0;
    let t = check::run(&j, &mut p, 200_000, &|_| false).unwrap();
    assert!(t.problems.iter().any(|p| p.bad), "{:?}", t.problems);
}

/// A large disc: its outline is one long arc, cut by the tabs.
#[test]
fn a_disc_gone_round() {
    for r in [30.0, 112.0, 130.0] {
        for tabs in [0, 4] {
            let mut s = Shop::new(turned(&[(0.0, 0.0), (0.0, r), (6.0, r), (6.0, r * 0.5), (34.0, r * 0.5), (34.0, 0.0)]));
            let e = s.tool(ToolKind::EndMill, 16.0);
            s.op(OpKind::Contour, e, Sight::default(), |o| o.tabs = tabs);
            let (_, _, t) = s.run();
            assert!(t.problems.iter().all(|p| !p.bad), "{r} {tabs}: {:?}", t.problems);
        }
    }
}

#[test]
fn what_is_wrong_is_found() {
    // A path made by hand right through the tray's wall.
    let mut s = Shop::new(tray());
    let e = s.tool(ToolKind::EndMill, 6.0);
    s.op(OpKind::Pocket, e, floor(8.0), |_| {});
    let (j, mut p, t) = s.run();
    assert!(t.problems.is_empty(), "{:?}", t.problems);
    let good = p[0].steps.clone();
    let low = j.block.hi.z - 5.0;
    let go = |x: f64, y: f64, z: f64, why: For| Step::Go(path::Move { to: DVec3::new(x, y, z), how: How::Line, why, feed: 100.0 });
    p[0].steps.push(go(20.0, 20.0, 10.0, For::Rapid));
    p[0].steps.push(go(20.0, 20.0, low, For::Plunge));
    p[0].steps.push(go(5.0, 20.0, low, For::Cut));
    let t = check::run(&j, &mut p, 200_000, &|_| false).unwrap();
    assert!(t.problems.iter().any(|p| p.bad && p.text.contains("cuts into the part")), "{:?}", t.problems);
    // A rapid through the block.
    p[0].steps = vec![go(-10.0, 20.0, 10.0, For::Rapid), go(-10.0, 20.0, low, For::Rapid), go(20.0, 20.0, low, For::Rapid)];
    let t = check::run(&j, &mut p, 200_000, &|_| false).unwrap();
    assert!(t.problems.iter().any(|p| p.bad && p.text.contains("rapid")), "{:?}", t.problems);
    // Straight down into it: put right, in a hurry only as far as it is free.
    p[0].steps = vec![go(20.0, 20.0, 10.0, For::Rapid), go(20.0, 20.0, low, For::Rapid)];
    let t = check::run(&j, &mut p, 200_000, &|_| false).unwrap();
    assert!(!t.problems.iter().any(|p| p.text.contains("rapid")), "{:?}", t.problems);
    let Step::Go(m) = p[0].steps[1] else { panic!() };
    assert!(m.why == For::Rapid && (m.to.z - j.block.hi.z - 0.5).abs() < 1e-3 && p[0].steps.len() == 3, "{:?}", p[0].steps);
    // A tool that is too short: its holder.
    p[0].steps = good;
    let mut j = j;
    let t = j.cam.tools.iter_mut().find(|t| t.number == e).unwrap();
    (t.length, t.flute) = (10.0, 10.0);
    let t = check::run(&j, &mut p, 200_000, &|_| false).unwrap();
    assert!(t.problems.iter().any(|p| p.bad && p.text.contains("holder")), "{:?}", t.problems);
}

#[test]
fn refused_in_words() {
    let mut s = Shop::new(tray());
    let e = s.tool(ToolKind::EndMill, 40.0);
    s.op(OpKind::Pocket, e, floor(8.0), |_| {});
    // Drawn on top where the part is full.
    let l = vec![DVec3::new(2.0, 2.0, 20.0), DVec3::new(12.0, 2.0, 20.0), DVec3::new(12.0, 12.0, 20.0), DVec3::new(2.0, 12.0, 20.0), DVec3::new(2.0, 2.0, 20.0)];
    let t = s.tool(ToolKind::EndMill, 3.0);
    s.op(OpKind::Pocket, t, Sight { lines: vec![l], some: true, ..Default::default() }, |o| o.depth = Some(3.0));
    s.op(OpKind::Drill, t, Sight::default(), |_| {});
    let j = s.job();
    let r: Vec<String> = plan(&j, &|_, _| false).into_iter().map(|r| r.1.unwrap_err()).collect();
    assert!(r[0].contains("does not fit"), "{r:?}");
    assert!(r[1].contains("in the way"), "{r:?}");
    assert!(r[2].contains("cannot be done with"), "{r:?}");
}

/// A dome on a plate.
fn dome() -> Vec<[DVec3; 3]> {
    let l: Vec<(f64, f64)> = (0..=48).map(|i| { let a = i as f64 / 48.0 * std::f64::consts::FRAC_PI_2; (5.0 + 15.0 * a.sin(), 15.0 * a.cos()) }).collect();
    let mut t = turned(&l);
    t.iter_mut().flatten().for_each(|p| *p += DVec3::new(25.0, 25.0, 0.0));
    t.extend(b(0.0, 0.0, 0.0, 50.0, 50.0, 5.0));
    t
}

#[test]
fn a_dome() {
    for k in [OpKind::Parallel, OpKind::Scallop, OpKind::Spiral, OpKind::Radial] {
        let mut s = Shop::new(dome());
        let (e, ball) = (s.tool(ToolKind::EndMill, 8.0), s.tool(ToolKind::BallEnd, 6.0));
        s.op(OpKind::Rough, e, Sight::default(), |o| { o.step_down = 3.0; o.pattern = if k == OpKind::Scallop { Pattern::Adaptive } else { Pattern::Offset }; });
        s.op(k, ball, Sight::default(), |o| o.step_over = 0.6);
        // (At the foot of the dome the ball leaves its own round.)
        let (j, _, t) = s.run();
        assert!(t.problems.iter().all(|p| !p.bad), "{k:?} {:?}", t.problems);
        let check::Left::Mill { lo, cell, n, .. } = &t.left else { panic!() };
        let o = t.left.over(&j.part);
        let c = (j.part.lo + j.part.hi).truncate() / 2.0;
        let on: Vec<f32> = (0..o.len()).filter(|i| { let p = *lo + DVec2::new((i % n[0]) as f64, (i / n[0]) as f64) * *cell; p.distance(c) < 11.5 }).map(|i| o[i]).collect();
        let most = on.iter().copied().fold(0f32, f32::max);
        let least = on.iter().copied().fold(1f32, f32::min);
        eprintln!("{k:?}: {least:.3} to {most:.3} on the dome");
        assert!(most < 0.08 && least > -0.02, "{k:?}: {least} {most}");
    }
}

#[test]
fn levels_and_rest() {
    let mut s = Shop::new(dome());
    let (e, ball, small) = (s.tool(ToolKind::EndMill, 8.0), s.tool(ToolKind::BallEnd, 6.0), s.tool(ToolKind::BallEnd, 2.0));
    s.op(OpKind::Rough, e, Sight::default(), |o| o.step_down = 3.0);
    s.op(OpKind::Waterline, ball, Sight::default(), |o| o.step_down = 0.6);
    s.op(OpKind::Scallop, small, Sight::default(), |o| { o.rest = 6.0; o.step_over = 0.25; });
    s.op(OpKind::Parallel, small, Sight::default(), |o| o.step_over = 0.25);
    let (_, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    // Only the foot of the dome is left by the ball.
    assert!(t.minutes[2] < 0.5 * t.minutes[3], "{:?}", t.minutes);
    assert!(p[1].steps.iter().any(|s| matches!(s, Step::Go(m) if matches!(m.how, How::Arc { .. }))), "circles are arcs");
}

/// How far its cuts go, those over the stock left out.
fn way(p: &Path) -> f64 {
    check::bits(std::slice::from_ref(p)).iter().filter(|b| b.why == For::Cut).map(|b| b.from.distance(b.to)).sum()
}

#[test]
fn the_next_one_cuts_only_what_is_left() {
    let mut s = Shop::new(tray());
    s.cam.setups[0].stock = Stock::Block([0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    let (big, small) = (s.tool(ToolKind::EndMill, 10.0), s.tool(ToolKind::EndMill, 4.0));
    s.op(OpKind::Face, big, Sight::default(), |_| {});
    s.op(OpKind::Rough, big, Sight::default(), |o| (o.leave, o.leave_floor) = (0.3, 0.0));
    // Only the corners of the pocket, and the skin on its walls.
    s.op(OpKind::Pocket, small, floor(8.0), |_| {});
    let (_, p, t) = s.good(0.05);
    let next = way(&p[2]);
    let time = t.minutes[2];
    s.cam.setups[0].ops[2].again = true;
    let (_, p, t) = s.good(0.05);
    eprintln!("{next:.0} mm of {:.0}, {time:.2} min of {:.2}", way(&p[2]), t.minutes[2]);
    assert!(next < 0.6 * way(&p[2]) && time < 0.6 * t.minutes[2]);
    // The same once more has nothing to do; nor has a thicker tool.
    s.cam.setups[0].ops[2].again = false;
    s.op(OpKind::Pocket, small, floor(8.0), |_| {});
    s.op(OpKind::Contour, big, floor(8.0), |o| o.side = Side::Inside);
    s.op(OpKind::Face, big, Sight::default(), |_| {});
    s.op(OpKind::Rough, small, Sight::default(), |o| o.leave = 0.3);
    let r = plan(&s.job(), &|_, _| false);
    for r in &r[3..] {
        assert_eq!(r.1.as_ref().map(way).map_err(String::as_str), Err(GONE), "{}", r.0);
    }
}

#[test]
fn a_skin_thinner_than_a_cell_is_found() {
    let mut s = Shop::new(tray());
    s.cam.setups[0].stock = Stock::Block([0.0; 6]);
    let e = s.tool(ToolKind::EndMill, 6.0);
    s.op(OpKind::Pocket, e, floor(8.0), |o| (o.leave, o.step_down) = (0.08, 3.0));
    s.op(OpKind::Pocket, e, floor(8.0), |o| o.step_down = 3.0);
    let (_, p, _) = s.good(0.05);
    // Once along all walls at each level, and nothing in the middle.
    let (outer, island) = (2.0 * (44.0 + 24.0), 2.0 * 20.0 + 6.0 * std::f64::consts::PI);
    let l = way(&p[1]);
    assert!((l - 4.0 * outer - 2.0 * island).abs() < 30.0, "{l}");
    s.cam.setups[0].ops.truncate(1);
    s.sights.truncate(1);
    // A finishing contour does it as well.
    s.op(OpKind::Contour, e, floor(8.0), |o| o.side = Side::Inside);
    s.good(0.05);
}

/// A plate with a hole through it.
fn plate() -> Vec<[DVec3; 3]> {
    let k = 96;
    let hole = |i: usize, z: f64| { let a = i as f64 / k as f64 * std::f64::consts::TAU; DVec3::new(20.0 + 5.0 * a.cos(), 20.0 + 5.0 * a.sin(), z) };
    let out = |i: usize, z: f64| { let a = i as f64 / k as f64 * std::f64::consts::TAU; let u = DVec2::from_angle(a); let u = u / u.abs().max_element() * 20.0; DVec3::new(20.0 + u.x, 20.0 + u.y, z) };
    (0..k).flat_map(|i| {
        let q = |a: DVec3, b: DVec3, c: DVec3, d: DVec3| [[a, b, c], [a, c, d]];
        let j = i + 1;
        [q(hole(i, 10.0), out(i, 10.0), out(j, 10.0), hole(j, 10.0)), q(hole(i, 0.0), hole(j, 0.0), out(j, 0.0), out(i, 0.0)), q(hole(j, 0.0), hole(i, 0.0), hole(i, 10.0), hole(j, 10.0)), q(out(i, 0.0), out(j, 0.0), out(j, 10.0), out(i, 10.0))]
    }).flatten().collect()
}

fn circle(r: f64, z: f64) -> Vec<DVec3> {
    (0..=96).map(|i| { let a = (i % 96) as f64 / 96.0 * std::f64::consts::TAU; DVec3::new(20.0 + r * a.cos(), 20.0 + r * a.sin(), z) }).collect()
}

#[test]
fn a_hole_drilled_chamfered_and_threaded() {
    let bore = Sight { bores: vec![Bore { at: DVec2::splat(20.0), r: 5.0, top: 10.0, bottom: 0.0 }], ..Default::default() };
    let mut s = Shop::new(plate());
    s.cam.setups[0].stock = Stock::Block([2.0, 2.0, 2.0, 2.0, 0.0, 0.0]);
    let (c, d, v, m) = (s.tool(ToolKind::SpotDrill, 8.0), s.tool(ToolKind::Drill, 10.0), s.tool(ToolKind::VBit, 8.0), s.tool(ToolKind::ThreadMill, 6.0));
    s.op(OpKind::Drill, c, bore.clone(), |_| {});
    s.op(OpKind::Drill, d, bore.clone(), |o| o.peck = 3.0);
    s.op(OpKind::Chamfer, v, Sight { lines: vec![circle(5.0, 10.0)], some: true, ..Default::default() }, |o| o.width = 1.0);
    s.op(OpKind::ThreadMill, m, Sight { some: true, ..bore.clone() }, |o| { o.thread = 11.0; o.pitch = 1.5; });
    let (j, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    // The chamfer is a mm wide: at r = 5.5 half a mm is gone.
    let check::Left::Mill { lo, cell, n, z, .. } = &t.left else { panic!() };
    let q = ((j.part.lo.truncate() + DVec2::new(25.5, 20.0) - lo) / cell).round();
    let gone = j.part.hi.z - z[q.y as usize * n[0] + q.x as usize] as f64;
    assert!((gone - 0.5).abs() < 0.12, "{gone}");
    // Counterclockwise and up: a right-hand thread, at the asked radius.
    let helix: Vec<_> = p[3].steps.iter().filter_map(|s| if let Step::Go(m) = s && m.why == For::Cut { Some(*m) } else { None }).collect();
    assert!(helix.iter().all(|m| matches!(m.how, How::Arc { cw: false, .. })) && helix.windows(2).all(|w| w[1].to.z > w[0].to.z));
    let mid = j.part.lo.truncate() + 20.0;
    assert!((helix[0].to.truncate().distance(mid) + 3.0 - 5.5).abs() < 1e-6);
    // A drill of another size finds its hole by its own name.
    let mut s = Shop::new(plate());
    let d = s.tool(ToolKind::Drill, 6.0);
    s.op(OpKind::Drill, d, bore, |_| {});
    assert!(plan(&s.job(), &|_, _| false)[0].1.as_ref().unwrap_err().contains("There are holes of 10 mm"));
}

#[test]
fn letters_carved() {
    // A square of 4: its middle is 2 in, as deep with 90 degrees.
    let l = [(10.0, 10.0), (14.0, 10.0), (14.0, 14.0), (10.0, 14.0), (10.0, 10.0)].map(|p| DVec3::new(p.0, p.1, 6.0)).to_vec();
    let mut s = Shop::new(b(0.0, 0.0, 0.0, 40.0, 40.0, 6.0));
    s.cam.setups[0].stock = Stock::Block([0.0; 6]);
    let v = s.tool(ToolKind::VBit, 8.0);
    s.op(OpKind::VCarve, v, Sight { lines: vec![l.clone()], some: true, ..Default::default() }, |_| {});
    let (j, _, t) = s.run();
    let o = t.left.over(&j.part);
    let deep = -o.iter().copied().fold(0f32, f32::min);
    assert!((deep - 2.0).abs() < 0.15, "{deep}");
    let check::Left::Mill { cell, .. } = &t.left else { panic!() };
    let size = o.iter().filter(|o| **o < -0.02).count() as f64 * cell * cell;
    assert!((size - 16.0).abs() < 1.2, "{size}");
    s.cam.setups[0].ops[0].depth = Some(0.5);
    let (j, _, t) = s.run();
    let o = t.left.over(&j.part);
    assert!((o.iter().copied().fold(0f32, f32::min) + 0.5).abs() < 0.02);
}

#[test]
fn on_a_lathe() {
    // A shaft with a shoulder, a cone, a groove and a bore.
    let l = [(0.0, 8.0), (0.0, 20.0), (15.0, 20.0), (25.0, 15.0), (40.0, 15.0), (40.0, 12.0), (44.0, 12.0), (44.0, 15.0), (60.0, 15.0), (60.0, 8.0), (0.0, 8.0)];
    let mut s = Shop::lathe(turned(&l));
    let (t, g, d, bar, th) = (s.tool(ToolKind::Turning, 10.0), s.tool(ToolKind::Grooving, 2.0), s.tool(ToolKind::Drill, 14.0), s.tool(ToolKind::Boring, 8.0), s.tool(ToolKind::Threading, 6.0));
    s.cam.tools.iter_mut().find(|t| t.number == d).unwrap().length = 90.0;
    s.op(OpKind::TurnFace, t, Sight::default(), |_| {});
    s.op(OpKind::TurnRough, t, Sight::default(), |_| {});
    s.op(OpKind::TurnFinish, t, Sight::default(), |_| {});
    s.op(OpKind::Drill, d, Sight::default(), |o| o.peck = 5.0);
    s.op(OpKind::BoreRough, bar, Sight::default(), |_| {});
    s.op(OpKind::BoreFinish, bar, Sight::default(), |_| {});
    s.op(OpKind::Groove, g, Sight::default(), |_| {});
    let (j, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    let check::Left::Bar { lo, cell, out, inn } = &t.left else { panic!() };
    let at = |z: f64| { let i = ((j.part.lo.z + z - lo) / cell).round() as usize; (out[i], inn[i]) };
    for (z, r) in [(5.0, 20.0), (20.0, 17.5), (30.0, 15.0), (42.0, 12.0), (55.0, 15.0)] {
        let (o, i) = at(z);
        assert!((o - r).abs() < 0.05, "{o} at {z}, not {r}");
        assert!((i - 8.0).abs() < 0.05, "bore {i} at {z}");
    }
    let mut cam = j.cam.clone();
    cam.machine.post = Post::Fanuc;
    let j = Job { cam, ..j };
    let text = &post::write(&j, &p, "SHAFT", None).unwrap()[0].text;
    assert!(text.contains("G18") && text.contains("X30.0") && !text.contains(" Y"), "{text}");
    // And a thread, then off the bar.
    let mut s = Shop::lathe(turned(&[(0.0, 0.0), (0.0, 5.0), (30.0, 5.0), (30.0, 0.0)]));
    let (t, g) = (s.tool(ToolKind::Turning, 10.0), s.tool(ToolKind::Grooving, 2.0));
    let _ = th;
    let th = s.tool(ToolKind::Threading, 6.0);
    s.op(OpKind::TurnRough, t, Sight::default(), |_| {});
    s.op(OpKind::TurnFace, t, Sight::default(), |_| {});
    s.op(OpKind::TurnThread, th, Sight { spans: vec![(15.0, 30.0, 5.0)], some: true, ..Default::default() }, |_| {});
    s.op(OpKind::CutOff, g, Sight::default(), |_| {});
    let (mut j, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    j.cam.machine.post = Post::LinuxCnc;
    assert!(post::write(&j, &p, "STUD", None).unwrap()[0].text.contains("G33") );
    j.cam.machine.post = Post::Grbl;
    assert!(post::write(&j, &p, "STUD", None).is_err());
}

/// Reads a program back the way a control does, and tells where it goes.
fn read(text: &str, inch: bool) -> Vec<(DVec3, String)> {
    let k = if inch { 25.4 } else { 1.0 };
    let mut at = DVec3::ZERO;
    let mut code = String::new();
    let mut out = vec![];
    for l in text.lines() {
        if l.starts_with(['(', ';', '%', 'O']) {
            assert!(l.is_ascii());
            continue;
        }
        let w: Vec<(char, f64)> = l.split_whitespace().filter_map(|w| Some((w.chars().next()?, w[1..].parse().ok()?))).collect();
        if w.iter().any(|w| w.0 == 'G' && [81.0, 82.0, 83.0, 84.0, 85.0, 28.0, 53.0].contains(&w.1)) {
            if let Some(x) = w.iter().find(|w| w.0 == 'X') { at.x = x.1 * k }
            if let Some(x) = w.iter().find(|w| w.0 == 'Y') { at.y = x.1 * k }
            continue;
        }
        for g in w.iter().filter(|w| w.0 == 'G' && w.1 < 4.0) {
            code = format!("G{}", g.1);
        }
        let from = at;
        let mut any = false;
        for (c, v) in &w {
            match c { 'X' => at.x = v * k, 'Y' => at.y = v * k, 'Z' => at.z = v * k, _ => continue }
            any = true;
        }
        let v = |c: char| w.iter().find(|w| w.0 == c).map_or(0.0, |w| w.1 * k);
        if code == "G2" || code == "G3" {
            if w.iter().any(|w| w.0 == 'I') {
                let c = from.truncate() + DVec2::new(v('I'), v('J'));
                // Both ends are as far from the middle, as controls ask for.
                assert!((c.distance(from.truncate()) - c.distance(at.truncate())).abs() < 0.0055, "{l}");
                any = true;
            }
        }
        if any {
            out.push((at, code.clone()));
        }
    }
    out
}

#[test]
fn programs_say_what_the_paths_do() {
    let bore = Sight { bores: vec![Bore { at: DVec2::new(8.0, 8.0), r: 2.5, top: 20.0, bottom: 10.0 }], some: true, ..Default::default() };
    let mut s = Shop::new(tray());
    let (e, d) = (s.tool(ToolKind::EndMill, 6.0), s.tool(ToolKind::Drill, 5.0));
    s.op(OpKind::Pocket, e, floor(8.0), |o| { o.entry = Entry::Helix; o.coolant = Coolant::Flood; });
    s.op(OpKind::Contour, e, Sight::default(), |_| {});
    s.op(OpKind::Drill, d, bore, |o| { o.peck = 3.0; o.depth = Some(8.0); });
    let mut j = s.job();
    let p: Vec<Path> = plan(&j, &|_, _| false).into_iter().map(|r| r.1.unwrap()).collect();
    for post in Post::ALL {
        for inch in [false, true] {
            (j.cam.machine.post, j.cam.machine.inch, j.cam.machine.changer) = (post, inch, post != Post::Grbl);
            let f = post::write(&j, &p, "tray", None).unwrap();
            // Without a changer one for each tool.
            assert_eq!(f.len(), if post == Post::Grbl { 2 } else { 1 });
            let all: String = f.iter().map(|f| f.text.as_str()).collect();
            assert!(all.contains("EXPERIMENTAL") && all.contains("G54") && all.contains(if post == Post::Sinumerik { if inch { "G700" } else { "G710" } } else if inch { "G20" } else { "G21" }), "{all}");
            assert_eq!(all.contains("G83"), !matches!(post, Post::Grbl | Post::Sinumerik));
            let places = read(&f[0].text, inch);
            // Every move's end is met, in its order.
            let tol = if inch { 0.004 } else { 0.0011 };
            let mut i = 0;
            for m in p[..2].iter().flat_map(|p| &p.steps) {
                let Step::Go(m) = m else { continue };
                while i < places.len() && places[i].0.distance(m.to) > tol * 1.8 {
                    i += 1;
                }
                assert!(i < places.len(), "{post:?}: {m:?} is not in it");
            }
            // The first move is up and away from the block.
            let first = places.iter().find(|p| p.0 != DVec3::ZERO).unwrap();
            assert!(first.0.z > j.block.hi.z, "{post:?} {first:?}");
        }
    }
}

#[test]
fn tables_turn_a_setup_up() {
    use mendy_document::simulation::{Toward, Way};
    let base = Setup::default().axes(None);
    let mut s = Setup { up: Way { toward: Toward::X, reverse: false }, ..Default::default() };
    // It tells how the setup has to lie, and that then works.
    let e = post::turned(base, s.axes(None), Rotary::Ac);
    if let Err(e) = e {
        let by: f64 = e.split_whitespace().rev().nth(2).unwrap().parse().unwrap();
        s.turned -= by;
    }
    let [a, c] = post::turned(base, s.axes(None), Rotary::Ac).unwrap().unwrap();
    assert!((a - 90.0).abs() < 1e-9 && (c.abs() - 90.0).abs() < 1e-9, "{a} {c}");
    assert_eq!(post::turned(base, s.axes(None), Rotary::None), Ok(None));
}

/// Nothing comes nearer to a hold than it may, looked at apart from the code
/// that leads the ways around: each place against
/// outlines.
fn stays_away(j: &Job, p: &[Path]) {
    let gap = j.cam.setups[j.setup].apart * 0.5;
    for b in check::bits(p) {
        let t = j.cam.tool(p[b.path as usize].tool).unwrap();
        let k = (b.from.distance(b.to) / 0.2).ceil().max(1.0) as usize;
        for i in 0..=k {
            let q = b.from.lerp(b.to, i as f64 / k as f64);
            for s in &j.holds {
                for (r, up) in [(t.diameter / 2.0, 0.0), (t.shank / 2.0, t.flute), (t.holder / 2.0, t.length)] {
                    // (From its outline; the ways stay outside, so none is needed within.)
                    let c = q.truncate();
                    let d = (0..s.ring.len()).map(|i| { let (a, b) = (s.ring[i], s.ring[(i + 1) % s.ring.len()]); a.lerp(b, ((c - a).dot(b - a) / a.distance_squared(b)).clamp(0.0, 1.0)).distance(c) }).fold(f64::MAX, f64::min);
                    assert!(q.z + up >= s.hi - 1e-9 || d >= r - 0.02 + gap, "{} at {q}: {d} from {} for {r}", p[b.path as usize].name, s.name);
                }
            }
        }
    }
}

#[test]
fn a_vise_and_clamps_are_gone_around() {
    let run = |holds: Vec<Hold>, faced: bool| {
        let mut s = Shop::new(tray());
        s.cam.setups[0].holds = holds;
        let (f, e, d) = (s.tool(ToolKind::FaceMill, 25.0), s.tool(ToolKind::EndMill, 6.0), s.tool(ToolKind::Drill, 5.0));
        if faced {
            s.op(OpKind::Face, f, Sight::default(), |_| {});
        }
        s.op(OpKind::Rough, e, Sight::default(), |o| o.pattern = Pattern::Adaptive);
        s.op(OpKind::Pocket, e, floor(8.0), |_| {});
        s.op(OpKind::Contour, e, Sight::default(), |_| {});
        let hole = |x: f64, y: f64| Bore { at: DVec2::new(x, y), r: 2.5, top: 20.0, bottom: 19.0 };
        s.op(OpKind::Drill, d, Sight { bores: vec![hole(5.0, 30.0), hole(72.0, 8.0)], some: true, ..Default::default() }, |o| o.depth = Some(1.0));
        s.run()
    };
    // Jaws front and back, 5 mm of the stock in them.
    let (j, p, t) = run(vec![Hold::new(HoldKind::Vise)], true);
    let of = |n: &str, t: &check::Trial| t.problems.iter().filter(|p| p.bad && p.text.contains(n)).count();
    assert!(j.holds.len() == 3 && j.holds[0].hi == j.block.lo.z + 5.0, "{:?}", j.holds);
    assert_eq!(of("Vise", &t), 0, "{:?}", t.problems);
    stays_away(&j, &p);
    // The outline is still cut down to the jaws, and below them beside them.
    let o = p.iter().find(|p| p.kind == OpKind::Contour).unwrap();
    assert!(o.notes.iter().any(|n| n.contains("lifted over Vise")), "{:?}", o.notes);
    let low = |y: &dyn Fn(f64) -> bool| check::bits(&p).iter().filter(|b| p[b.path as usize].kind == OpKind::Contour && (0..=20).any(|i| y(b.from.lerp(b.to, i as f64 / 20.0).y - j.block.lo.y))).map(|b| b.from.z.max(b.to.z)).fold(0.0, f64::min);
    assert!(low(&|y| y < 0.0) >= j.holds[0].hi - 1e-9 && low(&|y| y > 20.0 && y < 40.0) < j.block.lo.z + 0.1, "{} {}", low(&|y| y < 0.0), low(&|y| y > 20.0 && y < 40.0));
    // A strap from the left, over one of the holes.
    let clamp = Hold { name: "Clamp1".into(), at: [-30.0, 0.0], turned: 180.0, ..Hold::new(HoldKind::Clamp) };
    let (j, p, t) = run(vec![clamp.clone()], false);
    assert_eq!(of("Clamp", &t), 0, "{:?}", t.problems);
    stays_away(&j, &p);
    let d = p.iter().find(|p| p.kind == OpKind::Drill).unwrap();
    assert!(d.steps.iter().filter(|s| matches!(s, Step::Hole(_))).count() == 1 && d.notes.iter().any(|n| n.starts_with("1 hole")), "{:?}", d.notes);
    // Holes on both sides of the strap: it goes over that, and the check
    // knows it.
    let mut s = Shop::new(tray());
    s.cam.setups[0].holds = vec![clamp.clone()];
    let drill = s.tool(ToolKind::Drill, 5.0);
    let hole = |x: f64, y: f64| Bore { at: DVec2::new(x, y), r: 2.5, top: 20.0, bottom: 0.0 };
    s.op(OpKind::Drill, drill, Sight { bores: vec![hole(6.0, 6.0), hole(6.0, 54.0), hole(74.0, 54.0)], some: true, ..Default::default() }, |_| {});
    let (j2, p2, t2) = s.run();
    assert!(p2[0].steps.iter().filter(|s| matches!(s, Step::Hole(_))).count() == 3 && t2.problems.iter().all(|p| !p.text.contains("runs into")), "{:?}", t2.problems);
    stays_away(&j2, &p2);
    // What stands there afterwards is found by the check alone.
    let (mut bad, mut p2) = (j, p);
    bad.holds = hold::solids(&[Hold { name: "Clamp2".into(), at: [30.0, 0.0], turned: 0.0, ..clamp }], &bad.block, SetupKind::Mill);
    let t = check::run(&bad, &mut p2, 100_000, &|_| false).unwrap();
    assert!(of("runs into Clamp2", &t) > 1, "{:?}", t.problems);
    let text: String = post::write(&bad, &p2, "X", None).unwrap()[0].text.clone();
    assert!(text.contains("(CLAMP2 UP TO Z"), "{}", &text[..600]);
}

/// Turned over, the second setup finds what the first has left.
#[test]
fn the_second_setup_goes_on() {
    use mendy_document::simulation::{Toward, Way};
    let mut s = Shop::new(tray());
    let e = s.tool(ToolKind::EndMill, 6.0);
    s.cam.setups[0].stock = Stock::Block([2.0, 2.0, 2.0, 2.0, 3.0, 1.0]);
    s.op(OpKind::Contour, e, Sight::default(), |o| (o.through, o.leave) = (3.0, 0.0));
    let (j, _, t) = s.run();
    let (f, _) = placed(&s.cam.setups[0], s.part.iter().flatten().copied(), None, None);
    let volume = |l: &check::Left| { let check::Left::Mill { cell, z, bottom, .. } = l else { panic!() }; z.iter().filter(|z| z.is_finite()).map(|z| (z - bottom) as f64 * cell * cell).sum::<f64>() };
    let first = volume(&t.left);
    s.before = Some((f, j.block, t.left));
    s.cam.setups[0].stock = Stock::Before;
    s.cam.setups[0].up = Way { toward: Toward::Z, reverse: true };
    s.cam.setups[0].ops.clear();
    s.sights.clear();
    s.op(OpKind::Rough, e, Sight::default(), |o| (o.leave, o.leave_floor) = (0.0, 0.0));
    let j = s.job();
    assert!((j.block.hi - j.block.lo).distance(DVec3::new(84.0, 64.0, 24.0)) < 1e-9);
    // 3 mm more stand on what is now the top; the rim is gone.
    let begun = check::Left::new(&j, 300_000);
    assert!((volume(&begun) - first).abs() < 0.01 * first, "{} of {first}", volume(&begun));
    let (j, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    // It takes the 3 mm off, and has nothing to do below.
    let low = check::bits(&p).iter().filter(|b| b.why == For::Cut).map(|b| b.to.z).fold(0.0, f64::min);
    assert!((low - j.part.hi.z).abs() < 0.05, "{low} {}", j.part.hi.z);
    let o = t.left.over(&j.part);
    assert!(o.iter().all(|o| *o > -0.05), "{:?}", o.iter().copied().fold(0f32, f32::min));
}

#[test]
fn a_chuck_and_a_center_are_left_alone() {
    let mut s = Shop::lathe(turned(&[(0.0, 0.0), (0.0, 15.0), (20.0, 15.0), (20.0, 10.0), (60.0, 10.0), (60.0, 0.0)]));
    s.cam.setups[0].stock = Stock::Bar([1.0, 0.0, 1.0]);
    s.cam.setups[0].holds = vec![Hold { name: "Chuck1".into(), grip: 12.0, ..Hold::new(HoldKind::Chuck) }];
    let t = s.tool(ToolKind::Turning, 10.0);
    s.op(OpKind::TurnRough, t, Sight::default(), |_| {});
    s.op(OpKind::TurnFinish, t, Sight::default(), |_| {});
    let (j, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    let low = check::bits(&p).iter().map(|b| b.to.z).fold(0.0, f64::min);
    assert!((low - (j.block.lo.z + 13.0)).abs() < 0.9, "{low} of {}", j.block.lo.z);
    // Told, if a tool would meet the center in the free end.
    let t = s.tool(ToolKind::Turning, 10.0);
    s.op(OpKind::TurnFace, t, Sight::default(), |_| {});
    assert_eq!(plan(&s.job(), &|_, _| false)[2].1.as_ref().err().map(String::as_str), Some(GONE));
    s.cam.setups[0].ops[2].again = true;
    s.cam.setups[0].holds.push(Hold { name: "Tailstock1".into(), ..Hold::new(HoldKind::Tailstock) });
    let (_, _, t) = s.run();
    assert!(t.problems.iter().any(|p| p.bad && p.text.contains("Tailstock1")), "{:?}", t.problems);
}

/// A plate 60 x 40 x 10 with a hole of 20 about the middle.
fn holed() -> Vec<[DVec3; 3]> {
    let k = 96;
    let ring = |r: f64, i: usize| DVec2::from_angle(i as f64 / k as f64 * std::f64::consts::TAU) * r;
    // Its outside as far from the middle as the plate goes.
    let out = |i: usize| { let d = ring(1.0, i); d * (30.0 / d.x.abs().max(1e-9)).min(20.0 / d.y.abs().max(1e-9)) };
    let mut t = vec![];
    for i in 0..k {
        let (a, b, c, d) = (ring(10.0, i), ring(10.0, i + 1), out(i + 1), out(i));
        let q = |t: &mut Vec<[DVec3; 3]>, p: [DVec3; 4]| t.extend([[p[0], p[1], p[2]], [p[0], p[2], p[3]]]);
        q(&mut t, [a.extend(10.0), d.extend(10.0), c.extend(10.0), b.extend(10.0)]);
        q(&mut t, [a.extend(0.0), b.extend(0.0), c.extend(0.0), d.extend(0.0)]);
        q(&mut t, [a.extend(0.0), a.extend(10.0), b.extend(10.0), b.extend(0.0)]);
        q(&mut t, [d.extend(0.0), c.extend(0.0), c.extend(10.0), d.extend(10.0)]);
    }
    t
}

#[test]
fn a_wide_hole_in_a_helix() {
    for (d, climb) in [(6.0, true), (12.0, false)] {
        let mut s = Shop::new(holed());
        s.cam.setups[0].stock = Stock::Block([0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let e = s.tool(ToolKind::EndMill, d);
        s.op(OpKind::HelixBore, e, Sight { bores: vec![Bore { at: DVec2::ZERO, r: 10.0, top: 10.0, bottom: 0.0 }], ..Default::default() }, |o| (o.climb, o.spring) = (climb, 1));
        let (_, _, t) = s.run();
        assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
        // All of the hole, and no more.
        let check::Left::Mill { cell, z, bottom, .. } = &t.left else { panic!() };
        let gone = z.iter().filter(|z| z.is_finite() && **z <= *bottom + 0.01).count() as f64 * cell * cell;
        assert!((gone - 314.0).abs() < 6.0, "{gone}");
    }
}

#[test]
fn cuts_beside_each_other_with_wear() {
    let mut s = Shop::new(b(0.0, 0.0, 0.0, 80.0, 60.0, 20.0));
    s.cam.setups[0].stock = Stock::Block([12.0, 12.0, 12.0, 12.0, 0.0, 0.0]);
    let e = s.tool(ToolKind::EndMill, 10.0);
    s.op(OpKind::Contour, e, Sight::default(), |o| (o.cuts, o.cut_step, o.spring, o.wear, o.step_down) = (3, 4.0, 1, true, 5.0));
    let (j, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    // All 12 mm around it are gone, for the tool is wider than the steps.
    let o = t.left.over(&j.part);
    assert!(o.iter().filter(|o| **o > 0.1).count() < o.len() / 200, "{}", o.iter().filter(|o| **o > 0.1).count());
    let wear: Vec<_> = p[0].steps.iter().filter_map(|s| if let Step::Wear(w) = s { Some(*w) } else { None }).collect();
    assert_eq!(wear, [Some(true), None].repeat(4));
    for (post, on) in [(Post::LinuxCnc, true), (Post::Haas, true), (Post::Grbl, false)] {
        let mut j = s.job();
        j.cam.machine.post = post;
        let text = post::write(&j, &p, "x", None).unwrap().iter().map(|p| p.text.clone()).collect::<String>();
        assert_eq!((text.matches("G41 D").count(), text.contains("G42")), (if on { 4 } else { 0 }, false), "{text}");
    }
}

#[test]
fn copies_and_areas() {
    // Two trays' worth of lines in a block that has no shape there.
    let mut s = Shop::new(b(0.0, 0.0, 0.0, 80.0, 60.0, 10.0));
    s.cam.setups[0].stock = Stock::Block([0.0; 6]);
    let e = s.tool(ToolKind::BallEnd, 2.0);
    let line = vec![DVec3::new(10.0, 10.0, 10.0), DVec3::new(20.0, 10.0, 10.0)];
    let sight = Sight { lines: vec![line], some: true, ..Default::default() };
    s.op(OpKind::Engrave, e, sight.clone(), |o| o.copies = Some(Copies::Linear { count: [3, 2], step: [20.0, 30.0] }));
    s.op(OpKind::Project, e, sight, |o| (o.depth, o.copies) = (Some(0.5), Some(Copies::Circular { count: 2, center: [40.0, 30.0], angle: 360.0 })));
    let (_, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    assert!((way(&p[0]) - 60.0).abs() < 1e-6 && (way(&p[1]) - 20.0).abs() < 0.1, "{} {}", way(&p[0]), way(&p[1]));
    let low = check::bits(&p[1..]).iter().map(|b| b.to.z).fold(f64::MAX, f64::min) - check::bits(&p[..1]).iter().map(|b| b.to.z).fold(f64::MAX, f64::min);
    assert!((low + 0.3).abs() < 1e-6, "{low}");
    // Kept within one sketch and out of another.
    let mut s = Shop::new(tray());
    s.cam.setups[0].stock = Stock::Block([0.0; 6]);
    let e = s.tool(ToolKind::EndMill, 4.0);
    let mut f = floor(8.0);
    let mid = |x0: f64, x1: f64| Some(Area::rect(DVec2::new(x0, 0.0), DVec2::new(x1, 60.0)));
    (f.contain, f.avoid) = (mid(0.0, 50.0), mid(0.0, 25.0));
    s.op(OpKind::Pocket, e, f, |_| {});
    let j = s.job();
    let p = plan(&j, &|_, _| false).remove(0).1.unwrap();
    let x: Vec<f64> = check::bits(&[p]).iter().filter(|b| b.why == For::Cut).map(|b| b.to.x).collect();
    let (lo, hi) = (x.iter().copied().fold(f64::MAX, f64::min), x.iter().copied().fold(f64::MIN, f64::max));
    assert!((lo - 27.0).abs() < 0.05 && (hi - 50.0).abs() < 0.05, "{lo} {hi}");
}

#[test]
fn flat_places_and_inside_corners() {
    let mut s = Shop::new(tray());
    let (e, small, ball) = (s.tool(ToolKind::EndMill, 6.0), s.tool(ToolKind::EndMill, 5.0), s.tool(ToolKind::BallEnd, 4.0));
    s.op(OpKind::Rough, e, Sight::default(), |o| (o.leave, o.leave_floor) = (0.3, 0.3));
    s.op(OpKind::FlatArea, small, Sight::default(), |_| {});
    s.op(OpKind::Pencil, ball, Sight::default(), |_| {});
    let (j, p, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    // Each of its three heights once.
    let mut z: Vec<i64> = check::bits(&p[1..2]).iter().filter(|b| b.why == For::Cut).map(|b| ((b.to.z - j.part.lo.z) * 100.0).round() as i64).collect();
    z.sort();
    z.dedup();
    assert_eq!(z, [800, 1400, 2000]);
    // Along the foot of the walls, all round, and of the island: the ball lies
    // on the floor there.
    let foot = 2.0 * (46.0 + 26.0) + 2.0 * 20.0 + 4.0 * std::f64::consts::PI;
    let l = way(&p[2]);
    assert!((l - foot).abs() < 0.12 * foot, "{l} of {foot}");
}

#[test]
fn the_usual_order() {
    let mut s = Shop::new(tray());
    let (e, thin) = (s.tool(ToolKind::EndMill, 10.0), s.tool(ToolKind::EndMill, 3.0));
    let (spot, drill, ball) = (s.tool(ToolKind::SpotDrill, 6.0), s.tool(ToolKind::Drill, 5.0), s.tool(ToolKind::BallEnd, 4.0));
    for (k, t) in [(OpKind::Contour, e), (OpKind::Drill, drill), (OpKind::Scallop, ball), (OpKind::Drill, spot), (OpKind::Rough, thin), (OpKind::Pocket, thin), (OpKind::Rough, e), (OpKind::Face, e)] {
        s.op(k, t, Sight::default(), |_| {});
    }
    s.cam.sort_ops(0);
    let l: Vec<(OpKind, u32)> = s.cam.setups[0].ops.iter().map(|o| (o.kind, o.tool)).collect();
    assert_eq!(l, [(OpKind::Face, e), (OpKind::Rough, e), (OpKind::Rough, thin), (OpKind::Pocket, thin), (OpKind::Scallop, ball), (OpKind::Drill, spot), (OpKind::Drill, drill), (OpKind::Contour, e)]);
}

fn line(l: &[[f64; 3]]) -> Vec<DVec3> {
    l.iter().map(|p| DVec3::from(*p)).collect()
}

/// Cutting ways: how long they are, and at which feeds.
fn feeds(p: &Path) -> Vec<f64> {
    let mut v: Vec<f64> = p.steps.iter().filter_map(|s| match s { Step::Go(m) if m.why == For::Cut => Some((m.feed * 10.0).round() / 10.0), _ => None }).collect();
    v.sort_by(f64::total_cmp);
    v.dedup();
    v
}

#[test]
fn slower_in_corners() {
    let go = |part: f64, climb: bool| {
        let mut s = Shop::new(tray());
        let t = s.tool(ToolKind::EndMill, 6.0);
        s.op(OpKind::Pocket, t, floor(8.0), |o| (o.step_down, o.corner_feed, o.climb) = (6.0, part, climb));
        let t = s.run();
        assert!(t.2.problems.iter().all(|p| !p.bad), "{:?}", t.2.problems);
        t
    };
    let (_, a, ta) = go(100.0, true);
    let (_, b, tb) = go(50.0, true);
    let (_, c, _) = go(50.0, false);
    assert!(feeds(&a[0]).len() <= 2, "{:?}", feeds(&a[0]));
    let full = feeds(&a[0]).last().copied().unwrap();
    for p in [&b, &c] {
        let f = feeds(&p[0]);
        assert!((f[0] - full * 0.5).abs() < 1.0 && f.last() == Some(&full), "{f:?}");
    }
    let more = tb.minutes[0] / ta.minutes[0];
    assert!((1.03..1.6).contains(&more), "{more}");
    // The way itself is the same.
    let long = |t: &check::Trial| t.bits.iter().map(|b| b.from.distance(b.to)).sum::<f64>();
    assert!((long(&ta) - long(&tb)).abs() < 0.01 * long(&ta));
}

/// Two pockets, one the mirror of the other.
#[test]
fn mirrored_and_still_climbing() {
    let part = [b(0.0, 0.0, 0.0, 100.0, 40.0, 4.0), b(0.0, 0.0, 0.0, 10.0, 40.0, 10.0), b(40.0, 0.0, 0.0, 60.0, 40.0, 10.0), b(90.0, 0.0, 0.0, 100.0, 40.0, 10.0), b(0.0, 0.0, 0.0, 100.0, 10.0, 10.0), b(0.0, 30.0, 0.0, 100.0, 40.0, 10.0)].concat();
    let mut s = Shop::new(part);
    s.cam.setups[0].stock = Stock::Block([0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let t = s.tool(ToolKind::EndMill, 6.0);
    let a = Area::rect(DVec2::new(10.0, 10.0), DVec2::new(40.0, 30.0));
    let sight = Sight { floors: vec![(a, 4.0)], some: true, ..Default::default() };
    s.op(OpKind::Pocket, t, sight.clone(), |o| (o.step_down, o.copies) = (3.0, Some(Copies::Mirror { y: false, at: 50.0, alone: false })));
    let (_, p, trial) = s.good(0.1);
    // What goes round goes round the same way on both sides.
    let turn = |right: bool| {
        let l: Vec<DVec2> = trial.bits.iter().filter(|b| b.why == For::Cut && (b.from.x > 50.0) == right).map(|b| b.to.truncate() - DVec2::new(if right { 75.0 } else { 25.0 }, 20.0)).collect();
        l.windows(2).map(|w| w[0].perp_dot(w[1])).sum::<f64>()
    };
    let (l, r) = (turn(false), turn(true));
    assert!(l > 100.0 && r > 100.0, "{l} {r}");
    assert!((l - r).abs() < 0.05 * l, "{l} {r}");
    assert_eq!(p.len(), 1);
    // The other side alone.
    s.cam.setups[0].ops[0].copies = Some(Copies::Mirror { y: false, at: 50.0, alone: true });
    let (_, _, t) = s.run();
    assert!(t.bits.iter().filter(|b| b.why == For::Cut).all(|b| b.to.x > 50.0));
}

/// 100 x 50 x 15, with a slot 10 wide and 6 deep: straight with round ends, or
/// open at one side.
fn slotted(open: bool) -> (Vec<[DVec3; 3]>, Area) {
    let end = if open { 100.0 } else { 80.0 };
    let mut l: Vec<DVec2> = (0..=48).map(|i| DVec2::new(20.0, 25.0) + DVec2::from_angle(std::f64::consts::FRAC_PI_2 + i as f64 / 48.0 * std::f64::consts::PI) * 5.0).collect();
    if open { l.extend([DVec2::new(100.0, 20.0), DVec2::new(100.0, 30.0)]) } else { l.extend((0..=48).map(|i| DVec2::new(end, 25.0) + DVec2::from_angle(-std::f64::consts::FRAC_PI_2 + i as f64 / 48.0 * std::f64::consts::PI) * 5.0)) }
    let a = Area::of(&[l]);
    let top = Area::rect(DVec2::ZERO, DVec2::new(100.0, 50.0)).minus(&a);
    let mut t = b(0.0, 0.0, 0.0, 100.0, 50.0, 9.0);
    t.extend(raised(&top, 9.0, 15.0));
    (t, a)
}

/// An area as a body from one height to another.
fn raised(a: &Area, lo: f64, hi: f64) -> Vec<[DVec3; 3]> {
    let mut t = vec![];
    // In strips between all heights its corners have.
    let mut ys: Vec<f64> = a.loops().flatten().map(|p| p.y).collect();
    ys.sort_by(f64::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    for w in ys.windows(2) {
        let cross = |y: f64| {
            let mut x: Vec<(f64, f64)> = vec![];
            for l in a.loops() {
                for i in 0..l.len() {
                    let (p, q) = (l[i], l[(i + 1) % l.len()]);
                    let m = (w[0] + w[1]) / 2.0;
                    if (p.y > m) != (q.y > m) {
                        let at = |y: f64| p.x + (y - p.y) / (q.y - p.y) * (q.x - p.x);
                        x.push((at(m), at(y)));
                    }
                }
            }
            x.sort_by(|a, b| a.0.total_cmp(&b.0));
            x.into_iter().map(|x| x.1).collect::<Vec<f64>>()
        };
        for (x, y) in cross(w[0]).chunks(2).zip(cross(w[1]).chunks(2)) {
            let q = [DVec3::new(x[0], w[0], hi), DVec3::new(x[1], w[0], hi), DVec3::new(y[1], w[1], hi), DVec3::new(y[0], w[1], hi)];
            t.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    for l in a.loops() {
        for i in 0..l.len() {
            let (p, q) = (l[i], l[(i + 1) % l.len()]);
            let c = [p.extend(lo), q.extend(lo), q.extend(hi), p.extend(hi)];
            t.extend([[c[0], c[1], c[2]], [c[0], c[2], c[3]]]);
        }
    }
    t
}

#[test]
fn slots_in_loops_and_in_one() {
    let (_, a) = slotted(false);
    let (mid, wide) = crate::slot::spine(&a).unwrap();
    assert!((wide - 10.0).abs() < 0.02, "{wide}");
    let ends = [mid[0], mid[mid.len() - 1]];
    assert!(ends.iter().any(|p| p.distance(DVec2::new(20.0, 25.0)) < 0.3) && ends.iter().any(|p| p.distance(DVec2::new(80.0, 25.0)) < 0.3), "{ends:?}");
    assert!(crate::slot::spine(&Area::rect(DVec2::ZERO, DVec2::splat(30.0))).is_none());
    for open in [false, true] {
        let (part, a) = slotted(open);
        for (d, pattern) in [(6.0, Pattern::Adaptive), (6.0, Pattern::Offset), (10.0, Pattern::Adaptive)] {
            let mut s = Shop::new(part.clone());
            s.cam.setups[0].stock = Stock::Block([0.0; 6]);
            let t = s.tool(ToolKind::EndMill, d);
            s.op(OpKind::SlotMill, t, Sight { floors: vec![(a.clone(), 9.0)], some: true, ..Default::default() }, |o| (o.step_down, o.pattern, o.finish) = (6.0, pattern, true));
            let (_, p, trial) = s.good(0.1);
            if pattern == Pattern::Adaptive && d < 10.0 {
                // The tool never has half of it in the material at once but on
                // its way in; and it goes back faster than it cuts.
                let f = |w: For| p[0].steps.iter().filter_map(|s| match s { Step::Go(m) if m.why == w => Some(m.feed), _ => None }).fold(0.0, f64::max);
                assert!((f(For::Link) - 2.0 * f(For::Cut)).abs() < 1.0, "{} {}", f(For::Link), f(For::Cut));
            }
            assert!(trial.minutes[0] < 12.0, "{:?}", trial.minutes);
        }
    }
    // By a line with a width, as deep as the part has it; too thick a tool.
    let (part, _) = slotted(false);
    let mut s = Shop::new(part);
    s.cam.setups[0].stock = Stock::Block([0.0; 6]);
    let t = s.tool(ToolKind::EndMill, 4.0);
    let l = Sight { lines: vec![line(&[[20.0, 25.0, 15.0], [80.0, 25.0, 15.0]])], some: true, ..Default::default() };
    s.op(OpKind::SlotMill, t, l.clone(), |o| (o.width, o.pattern) = (10.0, Pattern::Adaptive));
    let (_, _, trial) = s.good(0.1);
    assert!(trial.bits.iter().any(|b| (b.to.z + 6.0).abs() < 1e-6) && trial.bits.iter().all(|b| b.to.z > -6.001));
    s.cam.setups[0].ops[0].width = 3.0;
    assert!(plan(&s.job(), &|_, _| false)[0].1.as_ref().unwrap_err().contains("does not fit"));
    s.cam.setups[0].ops[0].width = 14.0;
    assert!(plan(&s.job(), &|_, _| false)[0].1.as_ref().unwrap_err().contains("no slot there"));
    s.cam.setups[0].ops[0].depth = Some(6.0);
    assert!(plan(&s.job(), &|_, _| false)[0].1.as_ref().unwrap_err().contains("in the way"));
}

#[test]
fn peeled_between_two_walls() {
    // A way through the block that gets narrower, open at both ends.
    let gap = Area::of(&[vec![DVec2::new(0.0, 12.0), DVec2::new(90.0, 18.0), DVec2::new(90.0, 34.0), DVec2::new(0.0, 40.0)]]);
    let top = Area::rect(DVec2::ZERO, DVec2::new(90.0, 52.0)).minus(&gap);
    let mut part = b(0.0, 0.0, 0.0, 90.0, 52.0, 5.0);
    part.extend(raised(&top, 5.0, 20.0));
    let mut s = Shop::new(part.clone());
    s.cam.setups[0].stock = Stock::Block([0.0; 6]);
    let t = s.tool(ToolKind::EndMill, 10.0);
    let walls = Sight { lines: vec![line(&[[0.0, 12.0, 20.0], [90.0, 18.0, 20.0]]), line(&[[90.0, 34.0, 20.0], [0.0, 40.0, 20.0]])], some: true, ..Default::default() };
    s.op(OpKind::PeelMill, t, walls.clone(), |o| o.step_down = 15.0);
    let (_, p, trial) = s.good(0.1);
    assert!(trial.minutes[0] < 15.0, "{:?}", trial.minutes);
    // Begun beside the block, so that it goes straight down in the air.
    let down = p[0].steps.iter().find_map(|s| match s { Step::Go(m) if m.why == For::Plunge => Some(m.to), _ => None }).unwrap();
    assert!(down.x < -5.0 || down.x > 95.0, "{down}");
    // One wall and a width; without the width it says what it needs.
    s.sights[0].lines.pop();
    assert!(plan(&s.job(), &|_, _| false)[0].1.as_ref().unwrap_err().contains("width"));
    s.cam.setups[0].ops[0].width = 14.0;
    let (_, _, t) = s.run();
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    let deep = t.bits.iter().filter(|b| b.why == For::Cut).map(|b| b.to.y).fold(f64::MIN, f64::max);
    assert!((18.0..32.0).contains(&deep), "{deep}");
}

/// About X: a bar of radius 20, 60 long, with what `more` puts on or in it.
fn shaft(r: impl Fn(f64, f64) -> f64) -> Vec<[DVec3; 3]> {
    let (m, k) = (120, 360);
    let p = |i: usize, j: usize| {
        let (x, a) = (60.0 * i as f64 / m as f64, j as f64 / k as f64 * std::f64::consts::TAU);
        let r = r(x, a);
        DVec3::new(x, r * a.sin(), r * a.cos())
    };
    let mut t = vec![];
    for i in 0..m {
        for j in 0..k {
            let q = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
            t.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    for (i, flip) in [(0, false), (m, true)] {
        for j in 0..k {
            let c = DVec3::X * p(i, 0).x;
            let q = [c, p(i, j), p(i, j + 1)];
            t.push(if flip { [q[0], q[2], q[1]] } else { q });
        }
    }
    t
}

impl Shop {
    /// In a rotary axis along X.
    fn rotary(part: Vec<[DVec3; 3]>) -> Shop {
        let mut s = Shop::new(part);
        let u = &mut s.cam.setups[0];
        u.round = true;
        u.up = mendy_document::simulation::Way { toward: mendy_document::simulation::Toward::X, reverse: false };
        u.stock = Stock::Bar([1.0, 2.0, 2.0]);
        s.cam.machine.rotary = Rotary::A;
        s
    }

    /// The job with the part laid out, and what is selected in that layout.
    fn laid(&self, sights: Vec<Sight>) -> Job {
        let at = (DVec3::ZERO, DVec3::X);
        let (f, block) = placed(&self.cam.setups[0], self.part.iter().flatten().copied(), Some(at), None);
        let roll = f.roll.unwrap();
        let square: Vec<[DVec3; 3]> = self.part.iter().map(|t| t.map(|p| f.square(p))).collect();
        Job { cam: self.cam.clone(), setup: 0, part: Shape::new(round::unrolled(&square, &roll)), block, sights, holds: vec![], before: None, roll: Some(roll), cloud: Default::default() }
    }
}

/// Paths made and tried; no more than so much over the part, and not in it.
fn tried(j: &Job, most: f32) -> (Vec<Path>, check::Trial) {
    let begin = std::time::Instant::now();
    let seen = std::sync::Mutex::new((usize::MAX, begin));
    let tell = |i: usize, _: f64| {
        let mut s = seen.lock().unwrap();
        if s.0 != i {
            if s.0 != usize::MAX { eprintln!("    {}: {:.1?}", j.cam.setups[0].ops[s.0].name, s.1.elapsed()); }
            *s = (i, std::time::Instant::now());
        }
        false
    };
    let mut p: Vec<Path> = plan(j, &tell).into_iter().map(|(i, r)| r.unwrap_or_else(|e| panic!("{}: {e}", j.cam.setups[0].ops[i].name))).collect();
    let planned = begin.elapsed();
    let t = check::run(j, &mut p, 160_000, &|_| false).unwrap();
    eprintln!("planned in {planned:.1?}, checked in {:.1?}; {:?}", begin.elapsed() - planned, t.minutes);
    for p in &p {
        eprintln!("{}: {} steps {:?}", p.name, p.steps.len(), p.notes);
    }
    assert!(t.problems.iter().all(|p| !p.bad), "{:?}", t.problems);
    let o = t.left.over(&j.part);
    let check::Left::Mill { n, .. } = &t.left else { panic!() };
    let near = |i: usize| { let (x, y) = (i % n[0], i / n[0]); x > 1 && y > 1 && x + 2 < n[0] && y + 2 < n[1] && (y - 2..=y + 2).all(|y| (x - 2..=x + 2).all(|x| (o[y * n[0] + x] - o[i]).abs() < 0.15)) };
    let smooth: Vec<f32> = (0..o.len()).filter(|i| near(*i)).map(|i| o[i]).collect();
    let (lo, hi) = smooth.iter().fold((f32::MAX, f32::MIN), |s, o| (s.0.min(*o), s.1.max(*o)));
    eprintln!("over the part: {lo:.3} to {hi:.3}; {:?}", [0.05f32, 0.1, 0.2, 0.5, 1.0, 3.0, 10.0].map(|m| format!("{m}: {:.2} %", smooth.iter().filter(|o| **o > m).count() as f64 * 100.0 / o.len() as f64)));
    assert!(lo > -0.05, "{lo}");
    // (Beside the part there is no part to stand over.)
    let left = smooth.iter().filter(|o| **o > most && **o < 5.0).count() as f64 / o.len() as f64;
    assert!(left < 0.01, "{:.2} % is left", left * 100.0);
    (p, t)
}

/// A program read again: where the end of the tool is in the part after each
/// line, and which way it goes up. `[A or B, C]` as degrees.
fn read_back(text: &str, m: &Machine, roll: Option<round::Roll>) -> Vec<(DVec3, DVec3, bool, f64)> {
    let (mut x, mut a, mut c, mut z, mut rapid) = (DVec2::ZERO, 0f64, 0f64, 0f64, true);
    let mut timed = false;
    let mut out = vec![];
    let sign = if m.reversed { -1.0 } else { 1.0 };
    for l in text.lines().filter(|l| !l.starts_with('(') && !l.starts_with('%')) {
        let mut some = false;
        let mut f = 0.0;
        for w in l.split_whitespace() {
            let (k, v) = w.split_at(1);
            let Ok(v) = v.parse::<f64>() else { continue };
            match k {
                "G" if v == 0.0 || v == 1.0 => rapid = v == 0.0,
                "G" if v == 93.0 => timed = true,
                "G" if v == 94.0 => timed = false,
                "G" if v == 91.0 => { some = false; break }
                "X" => { x.x = v; some = true }
                "Y" => { x.y = v; some = true }
                "Z" => { z = v; some = true }
                "A" | "B" => { a = v * sign; some = true }
                "C" => { c = v * sign; some = true }
                "F" => f = v,
                _ => {}
            }
        }
        if !some {
            continue;
        }
        let f = if timed && !rapid { f } else { 0.0 };
        if let Some(r) = roll {
            // The part turned by A; the tool stands upright over its axis.
            let back = DMat3::from_rotation_x(-a.to_radians());
            out.push((back * DVec3::new(x.x, 0.0, z + r.zero), back * DVec3::Z, rapid, f));
        } else {
            let q = DVec3::from(m.pivot);
            let lean = if m.rotary == Rotary::Bc { DMat3::from_rotation_y(a.to_radians()) } else { DMat3::from_rotation_x(a.to_radians()) };
            let back = (lean * DMat3::from_rotation_z(c.to_radians())).transpose();
            out.push((q + back * (x.extend(z) - q), back * DVec3::Z, rapid, f));
        }
    }
    out
}

/// 4 axis: a round pocket floor, letters' lines and a hole, all about a shaft.
#[test]
fn round_a_shaft() {
    // A pocket 3 deep, 60 degrees wide and 30 long, a groove all round, both
    // with walls that stand upright on the axis.
    let deep = |x: f64, a: f64| {
        let a = if a > std::f64::consts::PI { a - std::f64::consts::TAU } else { a };
        // (It lies across the seam of the layout.)
        let far = std::f64::consts::PI - a.abs();
        if (10.0..=35.0).contains(&x) && far < 0.6 { 17.0 } else if (45.0..=53.0).contains(&x) { 16.0 } else { 20.0 }
    };
    let part = shaft(deep);
    let mut s = Shop::rotary(part.clone());
    let t = s.tool(ToolKind::EndMill, 5.0);
    s.op(OpKind::Face, t, Sight::default(), |o| o.step_down = 1.0);
    s.op(OpKind::Pocket, t, Sight::default(), |o| o.step_down = 2.0);
    s.op(OpKind::Pocket, t, Sight::default(), |o| o.step_down = 2.0);
    let (f, _) = placed(&s.cam.setups[0], part.iter().flatten().copied(), Some((DVec3::ZERO, DVec3::X)), None);
    let roll = f.roll.unwrap();
    let at = |r: f64| -> Vec<[DVec3; 3]> { part.iter().filter(|t| t.iter().all(|p| (p.y.hypot(p.z) - r).abs() < 1e-6)).map(|t| t.map(|p| f.square(p))).collect() };
    let floor = |r: f64| Sight { floors: vec![(round::seen(&at(r), &roll), r - roll.zero)], some: true, ..Default::default() };
    let (one, two) = (floor(17.0), floor(16.0));
    // The pocket is one piece about the seam, the groove goes all round.
    let (lo, hi) = one.floors[0].0.bounds().unwrap();
    assert!((hi.y - lo.y - 1.2 * roll.r).abs() < 1.0 && one.floors[0].0.0.len() == 1, "{lo} {hi}");
    let (lo, hi) = two.floors[0].0.bounds().unwrap();
    assert!(hi.y - lo.y > roll.turn(), "{lo} {hi}");
    let j = s.laid(vec![Sight::default(), one, two]);
    let (p, trial) = tried(&j, 0.1);
    // It says as many minutes as the program takes, and the tool is in the
    // program where it is in the plan.
    s.cam.machine.post = Post::LinuxCnc;
    let text = post::write(&Job { cam: s.cam.clone(), ..s.laid(vec![]) }, &p, "shaft", None).unwrap()[0].text.clone();
    assert!(text.contains(" A") && text.contains("G93") && !text.contains(" Y"), "{}", &text[..2000]);
    let back = read_back(&text, &s.cam.machine, Some(roll));
    let cloud = j.cloud();
    let c = Cutter::flat(2.5);
    let most = back.iter().map(|b| cloud.deep(&c, b.0, b.1, 15.0)).fold(0.0, f64::max);
    assert!(most < 0.08, "{most}");
    let low = back.iter().filter(|b| !b.2).map(|b| b.0.y.hypot(b.0.z)).fold(f64::MAX, f64::min);
    assert!((low - 16.0).abs() < 0.02, "{low}");
    // Feeds given as time come to the time of the check.
    let mut last: Option<DVec3> = None;
    let mut some = 0;
    for b in &back {
        if let (Some(a), true) = (last, b.3 > 0.0) {
            let h = (a.y.hypot(a.z) + b.0.y.hypot(b.0.z)) / 2.0;
            let turn = DVec2::new(a.y, a.z).angle_to(DVec2::new(b.0.y, b.0.z)).abs() * h;
            let long = DVec3::new(b.0.x - a.x, turn, b.0.y.hypot(b.0.z) - a.y.hypot(a.z)).length();
            if long > 0.5 && turn < 20.0 {
                let feed = long * b.3;
                assert!(feed < 900.0 * 1.1, "{feed} at {}", b.0);
                some += 1;
            }
        }
        last = Some(b.0);
    }
    assert!(some > 50, "{some}");
    assert!(trial.minutes.iter().all(|m| *m > 0.1));
    // Along Y with B, counting the other way: the same places.
    let mut j2 = s.laid(vec![]);
    (j2.cam.machine.rotary, j2.cam.machine.reversed) = (Rotary::B, true);
    let t2 = post::write(&j2, &p, "shaft", None).unwrap()[0].text.clone();
    let code: String = t2.lines().filter(|l| !l.starts_with('(')).collect::<Vec<_>>().join("\n");
    assert!(code.contains(" B-") && !code.contains(" A") && !code.contains(" X"), "{}", &code[..1500]);
    j2.cam.machine.rotary = Rotary::None;
    assert!(post::write(&j2, &p, "shaft", None).unwrap_err().contains("rotary"));
}

/// A shape all round, rough and finish: a screw-like shaft.
#[test]
fn a_shape_all_round() {
    let part = shaft(|x, a| 14.0 + 2.5 * (2.0 * a + x * 0.12).cos());
    let mut s = Shop::rotary(part);
    let (t, ball) = (s.tool(ToolKind::EndMill, 8.0), s.tool(ToolKind::BallEnd, 6.0));
    s.op(OpKind::Rough, t, Sight::default(), |o| (o.step_down, o.leave, o.leave_floor) = (2.0, 0.3, 0.3));
    s.op(OpKind::Parallel, ball, Sight::default(), |o| (o.step_over, o.angle) = (0.6, 90.0));
    let j = s.laid(vec![Sight::default(); 2]);
    tried(&j, 0.12);
}

/// A hump that a ball follows while the tool leans, on a machine with a table.
#[test]
fn a_ball_that_leans() {
    // 60 x 60: a dome of 20 high on a plate.
    let h = |x: f64, y: f64| { let d = DVec2::new(x - 30.0, y - 30.0).length(); if d < 24.0 { 5.0 + 20.0 * (d / 24.0 * std::f64::consts::FRAC_PI_2).cos() } else { 5.0 } };
    let k = 120;
    let p = |i: usize, j: usize| { let (x, y) = (60.0 * i as f64 / k as f64, 60.0 * j as f64 / k as f64); DVec3::new(x, y, h(x, y)) };
    let mut part = vec![];
    for i in 0..k {
        for j in 0..k {
            let q = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
            part.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    part.extend(b(0.0, 0.0, 0.0, 60.0, 60.0, 4.0));
    let mut s = Shop::new(part);
    s.cam.setups[0].stock = Stock::Block([0.0, 0.0, 0.0, 0.0, 0.0, 0.5]);
    let (t, ball) = (s.tool(ToolKind::EndMill, 8.0), s.tool(ToolKind::BallEnd, 6.0));
    s.op(OpKind::Rough, t, Sight::default(), |o| (o.step_down, o.leave, o.leave_floor) = (1.0, 0.3, 0.3));
    s.op(OpKind::Parallel, ball, Sight::default(), |o| (o.step_over, o.lean, o.lean_off) = (0.7, 45.0, 15.0));
    let j = s.job();
    let (p, trial) = tried(&j, 0.15);
    for (rotary, reversed) in [(Rotary::Ac, true), (Rotary::Bc, false)] {
        let mut j = s.job();
        j.cam.machine = Machine { rotary, reversed, pivot: [25.0, -10.0, -60.0], ..j.cam.machine.clone() };
        as_the_program(&j, &p, &trial.left, &[Cutter::flat(4.0), Cutter::ball(3.0)], Post::LinuxCnc);
    }
    let up: Vec<DVec3> = p[1].steps.iter().filter_map(|s| match s { Step::Go(Move { how: How::Lean(a), .. }) => Some(*a), _ => None }).collect();
    let most = up.iter().map(|a| a.z.acos().to_degrees()).fold(0.0, f64::max);
    assert!((30.0..45.1).contains(&most), "{most}");
    // It turns evenly.
    let jump = up.windows(2).map(|w| w[0].angle_between(w[1]).to_degrees()).fold(0.0, f64::max);
    assert!(jump < 50.0, "{jump}");
    let cloud = j.cloud();
    for (rotary, reversed) in [(Rotary::Ac, false), (Rotary::Bc, true)] {
        s.cam.machine = Machine { post: Post::LinuxCnc, rotary, reversed, pivot: [25.0, -10.0, -60.0], ..s.cam.machine.clone() };
        let j2 = Job { cam: s.cam.clone(), ..s.job() };
        let text = post::write(&j2, &p, "dome", None).unwrap()[0].text.clone();
        let back = read_back(&text, &s.cam.machine, None);
        let from = back.iter().position(|b| b.1.z < 0.999).unwrap();
        let some = &back[from..back.len() - 2];
        let deep = some.iter().filter(|b| !b.2).map(|b| cloud.deep(&Cutter::ball(3.0), b.0, b.1, 20.0)).fold(0.0, f64::max);
        assert!(deep < 0.08, "{rotary:?} {deep}");
        // And it is on the shape, not off somewhere.
        let on = some.iter().filter(|b| !b.2).filter(|b| cloud.rest(&Cutter::ball(3.0), b.0, b.1, 1.0, 1.0).is_some_and(|d| d.abs() < 0.08)).count();
        assert!(on as f64 > 0.7 * some.iter().filter(|b| !b.2).count() as f64, "{on} of {}", some.len());
    }
    // Controls that follow the table are told the places of the part itself.
    s.cam.machine = Machine { post: Post::Fanuc, rotary: Rotary::Ac, tcp: true, ..s.cam.machine.clone() };
    let text = post::write(&Job { cam: s.cam.clone(), ..s.job() }, &p, "dome", None).unwrap()[0].text.clone();
    assert!(text.contains("G43.4 H") && text.contains("G49") && !text.contains("G93"));
    s.cam.machine.rotary = Rotary::A;
    assert!(post::write(&Job { cam: s.cam.clone(), ..s.job() }, &p, "dome", None).unwrap_err().contains("table"));
    // A flat end cannot.
    s.cam.setups[0].ops[1].tool = t;
    assert!(plan(&s.job(), &|_, _| false)[1].1.as_ref().unwrap_err().contains("ball"));
}

/// Walls that lean out, with the side of the tool: of a boss with round
/// corners, wider at its foot.
#[test]
fn leaning_walls() {
    let ring = |off: f64, z: f64| -> Vec<DVec3> {
        let r = 6.0 + off;
        (0..4).flat_map(|c| (0..=16).map(move |i| (c, i))).map(|(c, i)| {
            let m = [DVec2::new(44.0, 44.0), DVec2::new(16.0, 44.0), DVec2::new(16.0, 16.0), DVec2::new(44.0, 16.0)][c];
            (m + DVec2::from_angle((c as f64 + i as f64 / 16.0) * std::f64::consts::FRAC_PI_2) * r).extend(z)
        }).collect()
    };
    let (low, top) = (ring(5.0, 5.0), ring(0.0, 20.0));
    let k = low.len();
    let mut walls = vec![];
    for i in 0..k {
        let j = (i + 1) % k;
        walls.extend([[low[i], low[j], top[j]], [low[i], top[j], top[i]]]);
    }
    let mut part = b(0.0, 0.0, 0.0, 60.0, 60.0, 5.0);
    part.extend(walls.iter().copied());
    part.extend((1..k - 1).map(|i| [top[0], top[i], top[i + 1]]));
    let mut s = Shop::new(part);
    s.cam.setups[0].stock = Stock::Block([0.0; 6]);
    let t = s.tool(ToolKind::EndMill, 8.0);
    s.op(OpKind::Rough, t, Sight::default(), |o| (o.step_down, o.leave, o.leave_floor) = (2.0, 0.3, 0.0));
    s.op(OpKind::Swarf, t, Sight { walls: vec![walls], some: true, ..Default::default() }, |o| o.step_down = 20.0);
    let j = s.job();
    let (p, _) = tried(&j, 0.1);
    let lean: Vec<f64> = p[1].steps.iter().filter_map(|s| match s { Step::Go(Move { how: How::Lean(a), why: For::Cut, .. }) => Some(a.z.acos().to_degrees()), _ => None }).collect();
    let want = (5.0f64 / 15.0).atan().to_degrees();
    assert!(lean.iter().all(|a| (a - want).abs() < 1.5), "{want} {:?}", lean.iter().fold((f64::MAX, f64::MIN), |s, a| (s.0.min(*a), s.1.max(*a))));
    // The walls are met: hardly anything stands on them.
    let c = j.cloud();
    let poses: Vec<(DVec3, DVec3)> = p[1].steps.iter().filter_map(|s| match s { Step::Go(Move { to, how: How::Lean(a), why: For::Cut, .. }) => Some((*to, *a)), _ => None }).collect();
    let fat = Cutter::flat(4.06);
    let met = poses.iter().filter(|(p, a)| c.deep(&fat, *p + *a * 1.0, *a, 12.0) > 0.0).count();
    assert!(met * 100 > poses.len() * 95, "{met} of {}", poses.len());
    // Without a wall, or one too flat, it says so.
    s.sights[1].walls.clear();
    assert!(plan(&s.job(), &|_, _| false)[1].1.as_ref().unwrap_err().contains("Select the leaning walls"));
}

/// Where a machine truly takes the tool by a program: its end and the way up of
/// it, as the part sees them, each so far at most from the next.
fn followed(text: &str, m: &Machine, roll: Option<round::Roll>, step: f64) -> Vec<(DVec3, DVec3)> {
    let (mut at, mut a, mut c, mut code) = (DVec3::ZERO, 0f64, 0f64, 0.0);
    let sign = if m.reversed { -1.0 } else { 1.0 };
    let mut out = vec![];
    let mut begun = false;
    for l in text.lines().filter(|l| !l.starts_with(['(', '%', ';'])) {
        let w: Vec<(char, f64)> = l.split_whitespace().filter_map(|w| Some((w.chars().next()?, w[1..].parse().ok()?))).collect();
        assert!(!w.iter().any(|w| w.0 == 'G' && (81.0..=89.0).contains(&w.1)), "no cycles here: {l}");
        if w.iter().any(|w| w.0 == 'G' && [28.0, 53.0, 91.0].contains(&w.1)) {
            continue;
        }
        let get = |k: char| w.iter().find(|w| w.0 == k).map(|w| w.1);
        code = w.iter().filter(|w| w.0 == 'G' && w.1 < 4.0).map(|w| w.1).next_back().unwrap_or(code);
        let to = DVec3::new(get('X').unwrap_or(at.x), get('Y').unwrap_or(at.y), get('Z').unwrap_or(at.z));
        let (a2, c2) = (get('A').or(get('B')).map_or(a, |v| v * sign), get('C').map_or(c, |v| v * sign));
        let arc = (code >= 2.0 && (get('I').is_some() || get('J').is_some())).then(|| {
            let mid = at.truncate() + DVec2::new(get('I').unwrap_or(0.0), get('J').unwrap_or(0.0));
            let (p, q) = (at.truncate() - mid, to.truncate() - mid);
            let mut turn = p.angle_to(q);
            if code == 2.0 && turn > -1e-9 { turn -= std::f64::consts::TAU }
            if code == 3.0 && turn < 1e-9 { turn += std::f64::consts::TAU }
            (mid, p, turn, q.length() / p.length())
        });
        let far = arc.map_or(at.distance(to), |x| (x.2 * x.1.length()).abs()) + ((a2 - a).abs() + (c2 - c).abs()).to_radians() * 25.0;
        let n = if begun { (far / step).ceil() as usize } else { 1 };
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let mut p = at.lerp(to, t);
            if let Some((mid, r, turn, grow)) = arc {
                p = (mid + DVec2::from_angle(turn * t).rotate(r) * (1.0 + (grow - 1.0) * t)).extend(p.z);
            }
            let (a, c) = ((a + (a2 - a) * t).to_radians(), (c + (c2 - c) * t).to_radians());
            out.push(if let Some(r) = roll {
                let back = DMat3::from_rotation_x(-a);
                (back * DVec3::new(p.x, 0.0, p.z + r.zero), back * DVec3::Z)
            } else {
                let q = DVec3::from(m.pivot);
                let lean = if m.rotary == Rotary::Bc { DMat3::from_rotation_y(a) } else { DMat3::from_rotation_x(a) };
                let back = (lean * DMat3::from_rotation_z(c)).transpose();
                (q + back * (p - q), back * DVec3::Z)
            });
        }
        begun |= n > 0 && at != to;
        (at, a, c) = (to, a2, c2);
    }
    out
}

/// The simulated stock against one worked out by itself from the program: at
/// places all over it, how low any place of the tool cuts.
fn as_the_program(j: &Job, p: &[Path], left: &check::Left, kinds: &[Cutter], post: Post) {
    use rayon::prelude::*;
    let mut cam = j.cam.clone();
    cam.machine.post = post;
    cam.machine.changer = false;
    let mut poses: Vec<(DVec3, DVec3, usize)> = vec![];
    for (i, p) in p.iter().enumerate() {
        let one = Job { cam: cam.clone(), part: Shape::new(vec![]), block: j.block, sights: vec![], holds: vec![], before: None, cloud: Default::default(), setup: 0, roll: j.roll };
        for f in post::write(&one, std::slice::from_ref(p), "check", None).unwrap() {
            poses.extend(followed(&f.text, &cam.machine, j.roll, if cam.machine.rotary.table() { 0.2 } else { 0.08 }).into_iter().map(|(a, b)| (a, b, i)));
        }
    }
    let check::Left::Mill { lo, cell, n, z, bottom, roll } = left else { panic!() };
    let hi = j.block.hi.z;
    let zero = roll.map_or(0.0, |r| r.zero);
    let most = (z.len() / if cam.machine.rotary.table() { 800 } else { 2500 }).max(1) | 1;
    let bad: Vec<(DVec2, f64, f64)> = (0..z.len()).into_par_iter().filter(|i| i.wrapping_mul(7919) % most == 0).filter_map(|i| {
        let (x, y) = (i % n[0], i / n[0]);
        if x < 2 || y < 2 || x + 2 >= n[0] || y + 2 >= n[1] || !z[i].is_finite() {
            return None;
        }
        let q = *lo + DVec2::new(x as f64, y as f64) * *cell;
        let (o, d) = roll.map_or((q.extend(0.0), DVec3::Z), |r| (DVec3::X * q.x, r.up(q.y)));
        // (What it goes through under other material is not seen from above.)
        let low = poses.iter().filter_map(|(tip, up, k)| tilt::span(&kinds[*k], *tip, *up, o, d)).fold(hi, |h, s| if h <= s.1 - zero + 0.02 { h.min(s.0 - zero) } else { h }).max(*bottom as f64);
        // Right at a wall it may stand on either side of it.
        let near = (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| (x, y))).map(|(x, y)| z[y * n[0] + x].max(*bottom) as f64).fold((f64::MAX, f64::MIN), |s, h| (s.0.min(h), s.1.max(h)));
        (low < near.0 - 0.03 || low > near.1 + 0.03).then_some((q, low, z[i] as f64))
    }).collect();
    eprintln!("{} places of the tool, {} cells of {:.2} mm: {} are not as the program", poses.len(), z.len() / most, cell, bad.len());
    assert!(bad.is_empty(), "{:?}", &bad[..bad.len().min(12)]);
}

/// What the simulation shows is what the program does: flat and ball ends,
/// arcs, ramps, about a rotary axis, and with a table that tilts.
#[test]
fn the_stock_is_as_the_program_cuts() {
    // Steep and flat places, all with a ball in long slanting moves too.
    let mut s = Shop::new(dome());
    let (t, ball) = (s.tool(ToolKind::EndMill, 8.0), s.tool(ToolKind::BallEnd, 6.0));
    s.op(OpKind::Rough, t, Sight::default(), |o| (o.step_down, o.leave, o.entry) = (3.0, 0.3, Entry::Helix));
    s.op(OpKind::Parallel, ball, Sight::default(), |o| o.step_over = 1.5);
    let (j, p, trial) = s.run();
    as_the_program(&j, &p, &trial.left, &[Cutter::flat(4.0), Cutter::ball(3.0)], Post::Grbl);
    let mut left = check::Left::new(&j, 60_000);
    let (a, b) = (DVec3::new(j.block.lo.x + 5.0, j.block.lo.y + 9.0, j.block.hi.z - 1.0), DVec3::new(j.block.lo.x + 25.0, j.block.lo.y + 14.0, j.block.hi.z - 16.0));
    for (c, lathe) in [(Cutter::ball(3.0), None), (Cutter::of(&Tool { diameter: 8.0, corner: 1.5, kind: ToolKind::BullNose, ..Default::default() }), None)] {
        let was = left.clone();
        left.cut(a, b, &c, lathe);
        let check::Left::Mill { lo, cell, n, z, .. } = &left else { panic!() };
        for i in (0..z.len()).step_by(7).filter(|i| z[*i].is_finite()) {
            let q = (*lo + DVec2::new((i % n[0]) as f64, (i / n[0]) as f64) * *cell).extend(0.0);
            let low = (0..=4000).filter_map(|k| tilt::span(&c, a.lerp(b, k as f64 / 4000.0), DVec3::Z, q, DVec3::Z)).map(|s| s.0).fold(j.block.hi.z, f64::min);
            assert!((low - z[i] as f64).abs() < 0.03, "{q} {low} {}", z[i]);
        }
        left = was;
    }
    // About an axis: a shape all round, and a face with a hole to its middle.
    let mut s = Shop::rotary(shaft(|x, a| if (28.0..32.0).contains(&x) && a < 0.15 { 3.0 } else { 14.0 + 2.5 * (2.0 * a + x * 0.12).cos() }));
    let (t, ball) = (s.tool(ToolKind::EndMill, 8.0), s.tool(ToolKind::BallEnd, 6.0));
    s.op(OpKind::Face, t, Sight::default(), |o| o.step_down = 1.0);
    s.op(OpKind::Rough, t, Sight::default(), |o| (o.step_down, o.leave, o.leave_floor) = (3.0, 0.3, 0.3));
    s.op(OpKind::Parallel, ball, Sight::default(), |o| (o.step_over, o.angle) = (1.5, 90.0));
    let j = s.laid(vec![Sight::default(); 3]);
    let mut p: Vec<Path> = plan(&j, &|_, _| false).into_iter().map(|r| r.1.unwrap()).collect();
    let trial = check::run(&j, &mut p, 160_000, &|_| false).unwrap();
    as_the_program(&j, &p, &trial.left, &[Cutter::flat(4.0), Cutter::flat(4.0), Cutter::ball(3.0)], Post::LinuxCnc);
}

/// Faced about an axis: as round as its stepover says, whatever deep hole the
/// part has.
#[test]
fn faced_round_with_a_deep_hole() {
    let part = shaft(|x, a| if (28.0..32.0).contains(&x) && !(0.1..std::f64::consts::TAU - 0.1).contains(&a) { 2.0 } else { 20.0 });
    let mut s = Shop::rotary(part);
    let t = s.tool(ToolKind::EndMill, 8.0);
    s.op(OpKind::Face, t, Sight::default(), |o| (o.step_down, o.step_over) = (1.0, 0.6));
    s.op(OpKind::Rough, t, Sight::default(), |o| (o.step_down, o.leave, o.leave_floor, o.again) = (2.0, 0.0, 0.0, true));
    let mut j = s.laid(vec![Sight::default(); 2]);
    for only in [0, 1] {
        for (i, o) in j.cam.setups[0].ops.iter_mut().enumerate() { o.suppressed = i != only }
        let mut p: Vec<Path> = plan(&j, &|_, _| false).into_iter().map(|r| r.1.unwrap()).collect();
        let trial = check::run(&j, &mut p, 160_000, &|_| false).unwrap();
        let check::Left::Mill { cell, n, z, roll, .. } = &trial.left else { panic!() };
        let zero = roll.unwrap().zero;
        let top = (0..z.len()).filter(|i| (6.0..=50.0).contains(&((i % n[0]) as f64 * cell)) && i / n[0] > 3 && i / n[0] + 3 < n[1]).map(|i| z[i] as f64 + zero).fold(0.0, f64::max);
        eprintln!("faced to {top}");
        // 4.8 mm apart: flats with edges of 0.14 mm.
        assert!((19.9..20.2).contains(&top), "{top}");
    }
}

/// A slot with square ends; also as one operation with its mirror image.
#[test]
fn a_square_slot() {
    let a = Area::rect(DVec2::new(10.0, 15.0), DVec2::new(20.0, 45.0));
    let (mid, wide) = crate::slot::spine(&a).unwrap();
    eprintln!("{mid:?} {wide}");
    let ends = [mid[0], mid[mid.len() - 1]];
    assert!(ends.iter().any(|p| p.distance(DVec2::new(15.0, 20.0)) < 0.1) && ends.iter().any(|p| p.distance(DVec2::new(15.0, 40.0)) < 0.1), "{ends:?}");
    let other = Area::rect(DVec2::new(80.0, 15.0), DVec2::new(90.0, 45.0));
    let mut part = b(0.0, 0.0, 0.0, 100.0, 60.0, 4.0);
    part.extend(raised(&Area::rect(DVec2::ZERO, DVec2::new(100.0, 60.0)).minus(&a).minus(&other), 4.0, 10.0));
    let mut s = Shop::new(part);
    s.cam.setups[0].stock = Stock::Block([0.0; 6]);
    let t = s.tool(ToolKind::EndMill, 6.0);
    s.op(OpKind::SlotMill, t, Sight { floors: vec![(a, 4.0)], some: true, ..Default::default() }, |o| (o.step_down, o.pattern, o.again, o.copies) = (6.0, Pattern::Adaptive, true, Some(Copies::Mirror { y: false, at: 50.0, alone: false })));
    // (The corners keep the tool's radius.)
    let (_, p, trial) = s.run();
    assert!(trial.problems.iter().all(|p| !p.bad), "{:?}", trial.problems);
    assert!(p[0].steps.len() > 100);
    // Again, or with a mirror line that is not the part's: it is told.
    s.cam.setups[0].ops[0].copies = Some(Copies::Mirror { y: false, at: 45.0, alone: false });
    assert!(s.run().2.problems.iter().any(|p| p.bad));
}
