use super::*;
use crate::path::{For, How, Step};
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
        }).collect();
        let holds = hold::solids(&self.cam.setups[0].holds, &block, self.cam.setups[0].kind);
        Job { cam: self.cam.clone(), setup: 0, part, block, sights, holds, before: self.before.as_ref().map(|b| (b.2.clone(), b.0.seen_from(&f))) }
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
        let left = match &t.left {
            check::Left::Mill { n, .. } => {
                let near = |i: usize| { let (x, y) = (i % n[0], i / n[0]); x > 1 && y > 1 && x + 2 < n[0] && y + 2 < n[1] && (y - 2..=y + 2).all(|y| (x - 2..=x + 2).all(|x| (o[y * n[0] + x] - o[i]).abs() < most)) };
                (0..o.len()).filter(|i| o[*i] > most && near(*i)).count() as f64 / o.len() as f64
            }
            _ => o[1..o.len() - 1].iter().filter(|o| **o > most).count() as f64 / o.len() as f64,
        };
        eprintln!("left: {:.3} %", left * 100.0);
        assert!(left < 0.004, "{} % is left", left * 100.0);
        assert!(o.iter().skip(1).all(|o| *o > -0.05) || matches!(t.left, check::Left::Bar { .. }), "{:?}", o.iter().copied().fold(0f32, f32::min));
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
            s.op(OpKind::Pocket, e, floor(8.0), |o| { o.pattern = pattern; o.entry = entry; o.climb = climb; o.step_down = 3.0; });
            // The island's own top.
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
    let check::Left::Mill { lo, cell, n, z, bottom } = &t.left else { panic!() };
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
    s.cam.setups[0].holds.push(Hold { name: "Tailstock1".into(), ..Hold::new(HoldKind::Tailstock) });
    let (_, _, t) = s.run();
    assert!(t.problems.iter().any(|p| p.bad && p.text.contains("Tailstock1")), "{:?}", t.problems);
}
