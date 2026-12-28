//! CAM: how a part is cut. Made without any screen: a part as triangles,
//! what was selected of it, a setup and its operations go in; the ways of
//! the tools, a check of them on the stock, and programs come out.
//!
//! What cannot be cut right is refused in words. What is cut is then tried
//! on a model of the stock by code of its own ([`check`]), and nothing is
//! written out that does not pass.

mod adaptive;
pub mod area;
pub mod check;
mod clear;
mod ease;
mod flat;
mod form;
pub mod hold;
mod lathe;
pub mod path;
pub mod post;
mod rest;
pub mod round;
pub mod shape;
mod slot;
pub mod tilt;

pub use adaptive::widest;
use area::Area;
use glam::{DMat3, DVec2, DVec3};
use mendy_document::cam::{Cam, Op, OpKind, Origin, Setup, SetupKind, Stock, Tool};
use path::{Path, Pen};
use round::Roll;
use shape::{Cutter, Shape};

/// How far it is, 0 to 1; true to stop.
pub type Tell<'a> = &'a (dyn Fn(f64) -> bool + Sync);

/// `f` of each number, on all cores.
pub fn many<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        (0..n).into_par_iter().map(f).collect()
    }
    #[cfg(target_arch = "wasm32")]
    (0..n).map(f).collect()
}

/// The space of a setup in that of the part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub axes: DMat3,
    pub at: DVec3,
    /// It turns about X, and is laid out flat. `at` is on that axis.
    pub roll: Option<Roll>,
}

impl Frame {
    pub fn to(&self, p: DVec3) -> DVec3 {
        let p = self.square(p);
        self.roll.map_or(p, |r| r.to(p))
    }
    /// The same not laid out.
    pub fn square(&self, p: DVec3) -> DVec3 {
        self.axes.transpose() * (p - self.at)
    }
    pub fn back(&self, p: DVec3) -> DVec3 {
        self.axes * self.roll.map_or(p, |r| r.back(p)) + self.at
    }
    /// Where a tool stands with its end at a place there: that place, and which
    /// way the tool goes up, in the part's space.
    pub fn stand(&self, p: DVec3, up: DVec3) -> (DVec3, DVec3) {
        (self.back(p), self.axes * self.roll.map_or(up, |r| r.up(p.y)))
    }
}

/// The block it is cut from, in the setup's space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub lo: DVec3,
    pub hi: DVec3,
    /// A round bar: its middle and radius.
    pub bar: Option<(DVec2, f64)>,
    /// How far the part itself goes.
    pub part: (DVec3, DVec3),
}

impl Block {
    pub fn area(&self) -> Area {
        match self.bar {
            Some((c, r)) => Area::disc(c, r),
            None => Area::rect(self.lo.truncate(), self.hi.truncate()),
        }
    }
    pub fn has(&self, p: DVec2) -> bool {
        match self.bar {
            Some((c, r)) => p.distance(c) <= r,
            None => p.cmpge(self.lo.truncate()).all() && p.cmple(self.hi.truncate()).all(),
        }
    }
}

/// Where a setup's zero is in the part, and its stock. `axis`: a point on the
/// axis of the round face it is about, and its way (lathes). `before`: the
/// setup it goes on from.
pub fn placed(s: &Setup, points: impl Iterator<Item = DVec3>, axis: Option<(DVec3, DVec3)>, before: Option<(Frame, Block)>) -> (Frame, Block) {
    if s.round {
        return about(s, points, axis);
    }
    let axes = s.axes(axis.map(|a| a.1));
    let turn = axes.transpose();
    let mid = axis.map(|a| (turn * a.0).truncate());
    let (mut lo, mut hi, mut r) = (DVec3::MAX, DVec3::MIN, 0f64);
    let all: Vec<DVec3> = points.map(|p| turn * p).collect();
    for p in &all {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    if all.is_empty() {
        (lo, hi) = (DVec3::ZERO, DVec3::ONE);
    }
    let c = mid.unwrap_or((lo + hi).truncate() / 2.0);
    for p in &all {
        r = r.max(p.truncate().distance(c));
    }
    let block = |m: [f64; 6]| Block { lo: lo - DVec3::new(m[0], m[2], m[4]), hi: hi + DVec3::new(m[1], m[3], m[5]), bar: None, part: (lo, hi) };
    let mut b = match (s.stock, before) {
        (Stock::Block(m), _) => block(m),
        (Stock::Bar(m), _) => {
            let r = r + m[0];
            Block { lo: (c - r).extend(lo.z - m[1]), hi: (c + r).extend(hi.z + m[2]), bar: Some((c, r)), part: (lo, hi) }
        }
        (Stock::Before, None) => { let Stock::Block(m) = Stock::default() else { unreachable!() }; block(m) }
        (Stock::Before, Some((f, b))) => {
            // The same block, seen from here; of a bar in a rotary axis what is
            // about it.
            let (l, h) = f.roll.map_or((b.lo, b.hi), |r| { let far = b.hi.z + r.zero; (DVec3::new(b.lo.x, -far, -far), DVec3::new(b.hi.x, far, far)) });
            let p = (0..8).map(|i| turn * (f.axes * DVec3::new(if i & 1 == 0 { l.x } else { h.x }, if i & 2 == 0 { l.y } else { h.y }, if i & 4 == 0 { l.z } else { h.z }) + f.at));
            let (l, h) = p.fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
            let bar = b.bar.filter(|_| f.axes.z_axis.dot(axes.z_axis).abs() > 0.9999).map(|(c, r)| ((turn * f.back(c.extend(0.0))).truncate(), r));
            // (A bar that lies: no wider than it is.)
            Block { lo: l, hi: h, bar, part: (lo, hi) }
        }
    };
    let Origin { x, y, z, stock } = s.origin;
    let (a, e) = if stock { (b.lo, b.hi) } else { (lo, hi) };
    let k = |n: i8, a: f64, e: f64| match n { -1 => a, 0 => (a + e) / 2.0, _ => e };
    let mut at = DVec3::new(k(x, a.x, e.x), k(y, a.y, e.y), k(z, a.z, e.z));
    if s.kind == SetupKind::Lathe {
        // (X counts from the axis there.)
        at = c.extend(at.z);
    }
    b.lo -= at;
    b.hi -= at;
    b.part = (b.part.0 - at, b.part.1 - at);
    b.bar = b.bar.map(|(c, r)| (c - at.truncate(), r));
    (Frame { axes, at: axes * at, roll: None }, b)
}

/// The same of a part that turns in a rotary axis, with a round bar for stock.
fn about(s: &Setup, points: impl Iterator<Item = DVec3>, axis: Option<(DVec3, DVec3)>) -> (Frame, Block) {
    let axes = s.axes(axis.map(|a| a.1));
    let turn = axes.transpose();
    let all: Vec<DVec3> = points.map(|p| turn * p).collect();
    let (lo, hi) = all.iter().fold((DVec3::MAX, DVec3::MIN), |s, p| (s.0.min(*p), s.1.max(*p)));
    let (lo, hi) = if all.is_empty() { (DVec3::ZERO, DVec3::ONE) } else { (lo, hi) };
    let c = axis.map_or((lo + hi) / 2.0, |a| turn * a.0);
    let far = all.iter().map(|p| (p.y - c.y).hypot(p.z - c.z)).fold(0.0, f64::max).max(0.01);
    let m = match s.stock { Stock::Bar(m) => m, _ => [1.0, 2.0, 2.0] };
    let r = far + m[0].max(0.0);
    let Origin { x, z, stock, .. } = s.origin;
    let (a, e) = if stock { (lo.x - m[1], hi.x + m[2]) } else { (lo.x, hi.x) };
    let x0 = match x { -1 => a, 0 => (a + e) / 2.0, _ => e };
    let zero = if z > 0 { if stock { r } else { far } } else { 0.0 };
    let roll = Roll { r, zero };
    let y = std::f64::consts::PI * r + round::OVER;
    let b = Block {
        lo: DVec3::new(lo.x - m[1] - x0, -y, -zero),
        hi: DVec3::new(hi.x + m[2] - x0, y, r - zero),
        bar: None,
        part: (DVec3::new(lo.x - x0, -y, -zero), DVec3::new(hi.x - x0, y, far - zero)),
    };
    (Frame { axes, at: axes * DVec3::new(x0, c.y, c.z), roll: Some(roll) }, b)
}

/// A round hole that looks up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bore {
    pub at: DVec2,
    pub r: f64,
    pub top: f64,
    pub bottom: f64,
}

/// What an operation was given, in the setup's space.
#[derive(Clone, Debug, Default)]
pub struct Sight {
    /// Flat faces, at their heights.
    pub floors: Vec<(Area, f64)>,
    /// Faces of any kind, seen from above.
    pub faces: Area,
    /// Lines; closed ones end where they begin. Sketches may cross no part.
    pub lines: Vec<Vec<DVec3>>,
    pub bores: Vec<Bore>,
    /// Round faces along a lathe's axis: from, to, radius.
    pub spans: Vec<(f64, f64, f64)>,
    /// Something was selected.
    pub some: bool,
    /// Where the middle of the tool has to stay, and what the tool stays out
    /// of.
    pub contain: Option<Area>,
    pub avoid: Option<Area>,
    /// The triangles of each face, for walls that lean.
    pub walls: Vec<Vec<[DVec3; 3]>>,
}

/// What the setup before left, with its frame and this one's.
#[derive(Clone)]
pub struct Before {
    pub left: check::Left,
    pub was: Frame,
    pub now: Frame,
}

/// All that is needed for one setup.
pub struct Job {
    pub cam: Cam,
    pub setup: usize,
    pub part: Shape,
    pub block: Block,
    /// One for each operation.
    pub sights: Vec<Sight>,
    /// What stands about it.
    pub holds: Vec<hold::Solid>,
    pub before: Option<Before>,
    /// The part turns about X, and is laid out flat.
    pub roll: Option<Roll>,
    /// Its skin as points, once that is asked for.
    pub cloud: std::sync::OnceLock<tilt::Cloud>,
}

impl Job {
    pub fn cloud(&self) -> &tilt::Cloud {
        self.cloud.get_or_init(|| tilt::Cloud::new(&self.part, self.roll.as_ref()))
    }

    /// The height a tool goes about at, over everything.
    pub fn over(&self) -> f64 {
        let top = self.holds.iter().map(|h| h.hi).fold(self.block.hi.z.max(self.part.hi.z), f64::max);
        top + self.cam.setups[self.setup].clearance.max(1.0)
    }
}

/// One operation at work.
pub(crate) struct Work<'a> {
    pub op: &'a Op,
    pub tool: &'a Tool,
    pub cut: Cutter,
    pub r: f64,
    pub sight: &'a Sight,
    pub part: &'a Shape,
    pub block: &'a Block,
    /// Down to here the stock is gone already.
    pub top: f64,
    pub retract: f64,
    pub holds: &'a [hold::Solid],
    pub stem: hold::Stem,
    pub apart: f64,
    /// The stock as the operations and setups before left it; None if that
    /// is a whole block, or if all is to be cut again.
    pub begun: Option<&'a check::Left>,
    pub cuts: &'a rest::Cuts,
    /// What the operations before left on walls, at most.
    pub skin: f64,
    /// It goes on from another setup.
    pub carried: bool,
    pub roll: Option<Roll>,
    pub pen: Pen,
    pub notes: Vec<String>,
    pub tell: Tell<'a>,
}

impl Work<'_> {
    pub fn note(&mut self, s: impl Into<String>) {
        let s = s.into();
        if !self.notes.contains(&s) {
            self.notes.push(s);
        }
    }

    /// An area without what stands in it at a height.
    pub fn free(&self, a: Area, z: f64) -> Area {
        // (A little more than the ways are then led around it.)
        let out = self.stem.out(self.holds, z, self.apart + 0.05);
        self.kept(if out.empty() { a } else { a.minus(&out) })
    }

    /// An area within the sketches it was given for that.
    pub fn kept(&self, a: Area) -> Area {
        let a = match &self.sight.contain { Some(k) => a.and(k), None => a };
        // (What turns is cut once round.)
        let a = match &self.roll { Some(r) => a.and(&round::sheet(r, [self.block.lo.x - 1e3, self.block.hi.x + 1e3])), None => a };
        match &self.sight.avoid { Some(k) => a.minus(&k.grow(self.r)), None => a }
    }

    /// Walls for the middle of the tool, and what it was told to stay out of.
    pub fn barred(&self, a: Area) -> Area {
        let a = match &self.sight.contain {
            Some(k) => {
                let far = 10.0 * self.r + 100.0;
                a.union(&Area::rect(self.block.lo.truncate() - far, self.block.hi.truncate() + far).minus(k))
            }
            None => a,
        };
        match &self.sight.avoid { Some(k) => a.union(&k.grow(self.r - 5e-3)), None => a }
    }

    pub fn how(&self) -> clear::How {
        clear::How {
            r: self.r,
            over: (self.op.step_over * 2.0 * self.r).clamp(0.02 * self.r, 1.9 * self.r),
            pattern: self.op.pattern,
            climb: self.op.climb,
            entry: self.op.entry,
            ramp: self.op.ramp.clamp(0.3, 60.0).to_radians().tan(),
            angle: self.op.angle,
            tol: self.op.tolerance.clamp(0.001, 0.2),
        }
    }
}

pub fn n(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Why an operation for what a thicker tool left has none: no fault.
pub const NOTHING: &str = "The thicker tool leaves nothing for this one: it is left out.";

/// There was nothing in its way.
pub(crate) const EMPTY: &str = "There is nothing to cut.";

/// The same after what was cut before, in this setup or an earlier one.
pub const GONE: &str = "What comes before leaves nothing for this one: it is left out.";

/// The ways of all operations of a setup: each one, or why there is none.
pub fn plan(job: &Job, tell: &(dyn Fn(usize, f64) -> bool + Sync)) -> Vec<(usize, Result<Path, String>)> {
    let s = &job.cam.setups[job.setup];
    let mut out = vec![];
    // The stock, less what each operation takes: the next one is only sent
    // for what is left of it.
    let mut left = check::Left::new(job, if cfg!(target_arch = "wasm32") { 60_000 } else { 160_000 });
    let mut top = if job.before.is_some() { left.top().min(job.block.hi.z) } else { job.block.hi.z };
    let first = top;
    let (mut cuts, mut skin, mut any) = (rest::Cuts::default(), 0f64, job.before.is_some());
    let last = s.ops.iter().rposition(|o| !o.suppressed);
    // Laid out as wide as it is at the depth of an operation.
    let mut wide: Vec<(f64, Job)> = vec![];
    for (i, op) in s.ops.iter().enumerate().filter(|o| !o.1.suppressed) {
        let begun = (any && !op.again).then_some(&left);
        let from = if op.again { first } else { top };
        let r = match job.roll {
            None => one(job, i, op, from, (begun, &cuts, skin), &|f| tell(i, f)),
            Some(_) if !op.kind.round() => Err(format!("{} is not done on a part that turns in a rotary axis.", op.kind.name())),
            Some(roll) => {
                let k = round::floor_of(job, i) / roll.r;
                let at = wide.iter().position(|w| (w.0 - k).abs() < 1e-9).unwrap_or_else(|| { wide.push((k, job.stretched(k))); wide.len() - 1 });
                let left = begun.map(|l| l.stretched(k));
                // Higher up its ways are further apart: as near there as told.
                let near = Op { step_over: op.step_over * if op.kind == OpKind::Parallel && (op.angle.to_radians().sin().abs() > 0.99) { 1.0 } else { k }, ..op.clone() };
                one(&wide[at].1, i, &near, from, (left.as_ref(), &rest::Cuts::default(), 0.0), &|f| tell(i, f)).map(|mut p| {
                    round::settle(job, op, &mut p.steps, k);
                    p
                })
            }
        };
        if let (OpKind::Face, Ok(p)) = (op.kind, &r) {
            // All of it, if the whole stock was faced.
            if job.sights[i].floors.is_empty() {
                top = p.steps.iter().filter_map(|s| if let path::Step::Go(m) = s { Some(m.to.z) } else { None }).fold(top, f64::min);
            }
        }
        if let (Ok(p), true) = (&r, last != Some(i)) {
            let b = check::bits(std::slice::from_ref(p));
            check::advance(job, std::slice::from_ref(p), &b, &mut left, 0, b.len());
            if s.kind == SetupKind::Mill {
                if job.cam.tool(p.tool).is_some_and(|t| t.kind.mills()) && !op.kind.follows() {
                    skin = skin.max(op.leave);
                }
                cuts.add(b.into_iter().filter(|b| b.why != path::For::Rapid).collect(), job.cam.tool(p.tool).map_or(Cutter::flat(0.5), Cutter::of));
            }
            top = top.min((left.top() * 1e4).round() / 1e4);
            any = true;
        }
        let stop = matches!(&r, Err(e) if e == "Stopped.");
        out.push((i, r));
        if stop {
            break;
        }
    }
    out
}

type Begun<'a> = (Option<&'a check::Left>, &'a rest::Cuts, f64);

/// An operation, and what it does on the other side of a mirror.
fn one(job: &Job, i: usize, op: &Op, top: f64, begun: Begun, tell: Tell) -> Result<Path, String> {
    let Some(mendy_document::cam::Copies::Mirror { y, at, alone }) = op.copies else { return single(job, i, op, top, begun, None, tell) };
    let own = Op { copies: None, ..op.clone() };
    // Mirrored, what climbs would no longer, and a thread would be left-handed:
    // so it is made the other way round first.
    let other = Op { climb: !op.climb, left_hand: op.left_hand != (op.kind == OpKind::ThreadMill), ..own.clone() };
    let mut b = single(job, i, &other, top, begun, Some((y, at)), tell)?;
    if alone {
        return Ok(b);
    }
    let mut a = single(job, i, &own, top, begun, None, tell)?;
    a.steps.append(&mut b.steps);
    b.notes.retain(|n| !a.notes.contains(n));
    a.notes.append(&mut b.notes);
    Ok(a)
}

fn single(job: &Job, i: usize, op: &Op, top: f64, (begun, cuts, skin): Begun, mirror: Option<(bool, f64)>, tell: Tell) -> Result<Path, String> {
    let s = &job.cam.setups[job.setup];
    let tool = job.cam.tool(op.tool).ok_or_else(|| format!("There is no tool {}.", op.tool))?;
    if !op.kind.tools().contains(&tool.kind) {
        let l: Vec<&str> = op.kind.tools().iter().map(|k| k.name()).collect();
        return Err(format!("{} cannot be done with a {}. Use: {}.", op.kind.name(), tool.kind.name(), l.join(", ")));
    }
    let numbers = [tool.diameter, tool.flute, tool.length, op.step_down, op.step_over, op.leave, op.leave_floor, op.depth.unwrap_or(0.0), op.through, op.tolerance, op.rpm.unwrap_or(tool.rpm), op.feed.unwrap_or(tool.feed), op.plunge.unwrap_or(tool.plunge)];
    if numbers.iter().any(|x| !x.is_finite()) || tool.diameter <= 0.0 {
        return Err("One of its values is no number, or its tool has no size.".into());
    }
    let (rpm, feed, plunge) = (op.rpm.unwrap_or(tool.rpm), op.feed.unwrap_or(tool.feed), op.plunge.unwrap_or(tool.plunge));
    if rpm <= 0.0 || feed <= 0.0 || plunge <= 0.0 {
        return Err("Its speed and feeds must be more than 0.".into());
    }
    let m = &job.cam.machine;
    let over = job.over();
    // What a boring bar goes into: the thickest hole drilled before it.
    let mut own = job.sights[i].clone();
    if matches!(op.kind, OpKind::BoreRough | OpKind::BoreFinish) {
        let r = s.ops[..i].iter().filter(|o| o.kind == OpKind::Drill && !o.suppressed).filter_map(|o| job.cam.tool(o.tool)).map(|t| t.diameter / 2.0).fold(0.0, f64::max);
        own.bores = vec![Bore { at: DVec2::ZERO, r, top: 0.0, bottom: 0.0 }];
    }
    let mut w = Work {
        op,
        tool,
        cut: Cutter::of(tool),
        r: tool.diameter / 2.0,
        sight: &own,
        part: &job.part,
        block: &job.block,
        top,
        retract: s.retract.max(0.5),
        holds: &job.holds,
        stem: hold::Stem::of(tool),
        apart: s.apart.max(0.2),
        begun,
        cuts,
        skin,
        carried: job.before.is_some(),
        roll: job.roll,
        pen: Pen::new(over, feed.min(m.max_feed), plunge.min(m.max_feed), op.tolerance),
        notes: vec![],
        tell,
    };
    if rpm > m.max_rpm * 1.0001 {
        w.note(format!("The machine turns at most {} rpm: it is run at that.", n(m.max_rpm)));
    }
    if feed > m.max_feed * 1.0001 {
        w.note(format!("The machine feeds at most {} mm/min: it is run at that.", n(m.max_feed)));
    }
    let done = match s.kind {
        SetupKind::Lathe => lathe::cut(&mut w),
        SetupKind::Mill => match op.kind {
            OpKind::Face => flat::face(&mut w),
            OpKind::Pocket => flat::pocket(&mut w),
            OpKind::Contour => flat::contour(&mut w),
            OpKind::Drill => flat::drill(&mut w),
            OpKind::Chamfer => flat::chamfer(&mut w),
            OpKind::ThreadMill => flat::thread(&mut w),
            OpKind::Engrave => flat::engrave(&mut w),
            OpKind::VCarve => flat::carve(&mut w),
            OpKind::HelixBore => flat::helix(&mut w),
            OpKind::FlatArea => flat::pocket(&mut w),
            OpKind::SlotMill | OpKind::PeelMill => slot::slot(&mut w),
            OpKind::Swarf => tilt::swarf(&mut w),
            OpKind::Pencil => form::pencil(&mut w),
            OpKind::Project => form::project(&mut w),
            OpKind::Rough => form::rough(&mut w),
            k if k.follows() => form::finish(&mut w),
            k => Err(format!("{} is for a lathe.", k.name())),
        },
    };
    if let Err(e) = done {
        return Err(if e == EMPTY && begun.is_some() { GONE.into() } else { e });
    }
    if tell(1.0) {
        return Err("Stopped.".into());
    }
    if s.kind == SetupKind::Mill {
        w.pen.up();
        let loops = matches!(op.kind, OpKind::SlotMill | OpKind::PeelMill | OpKind::Pocket | OpKind::Rough | OpKind::FlatArea | OpKind::Face) && op.pattern == mendy_document::cam::Pattern::Adaptive || op.kind == OpKind::PeelMill;
        if op.corner_feed < 99.9 && op.corner_feed > 0.0 && !loops && matches!(op.kind, OpKind::Pocket | OpKind::Contour | OpKind::Rough | OpKind::FlatArea | OpKind::SlotMill | OpKind::Waterline) {
            // Climbing, the material is on the right: a corner in it turns left.
            let side = if matches!(op.pattern, mendy_document::cam::Pattern::Zigzag) && op.kind != OpKind::Contour { None } else { Some(op.climb) };
            ease::corners(&mut w.pen.steps, w.r, op.corner_feed / 100.0, side);
        }
        if op.lean > 0.0 && op.kind.leans() && job.roll.is_none() {
            tilt::lean(&mut w, job.cloud())?;
        }
        if let Some((y, at)) = mirror {
            mirrored(&mut w.pen.steps, y, at);
        }
        if let Some(c) = &op.copies {
            copied(&mut w.pen.steps, c, over)?;
        }
        let leans = w.pen.steps.iter().any(|s| matches!(s, path::Step::Go(path::Move { how: path::How::Lean(_), .. })));
        if leans && !job.holds.is_empty() {
            w.note("With a tool that leans nothing is led around what holds the stock: the check tells if it touches that.");
        }
        let (gap, plunge) = (w.apart, w.pen.plunge);
        let a = if leans { Default::default() } else { hold::around(&mut w.pen.steps, &job.holds, &w.stem, gap, over, plunge) };
        if a.holes > 0 {
            w.note(format!("{} hole(s) lie under what holds the stock, and are left out.", a.holes));
        }
        if !a.names.is_empty() && a.holes == 0 {
            if w.pen.steps.iter().any(|s| matches!(s, path::Step::Wear(_))) {
                w.pen.steps.retain(|s| !matches!(s, path::Step::Wear(_)));
                w.note("Without wear compensation, for it is lifted over what holds the stock.");
            }
            w.note(format!("It is lifted over {}: what lies there is left standing.", a.names.join(", ")));
        }
        if !w.pen.steps.iter().any(|s| matches!(s, path::Step::Hole(_) | path::Step::Go(path::Move { why: path::For::Cut, .. }))) && !a.names.is_empty() {
            return Err(format!("All of it lies at {}: hold the stock another way.", a.names.join(", ")));
        }
    }
    if w.pen.steps.is_empty() {
        return Err(if begun.is_some() { GONE } else { EMPTY }.into());
    }
    // From over the first hole, so that it is over all things between them.
    if s.kind == SetupKind::Mill && let Some(path::Step::Hole(h)) = w.pen.steps.first() {
        let to = h.at.extend(over);
        w.pen.steps.insert(0, path::Step::Go(path::Move { to, how: path::How::Line, why: path::For::Rapid, feed: 0.0 }));
    }
    Ok(Path {
        name: op.name.clone(),
        kind: op.kind,
        op: i,
        tool: tool.number,
        rpm: rpm.clamp(m.min_rpm.min(m.max_rpm), m.max_rpm).round(),
        ccw: tool.kind == mendy_document::cam::ToolKind::Tap && op.left_hand,
        coolant: op.coolant,
        steps: w.pen.steps,
        notes: w.notes,
    })
}

/// The other side of a line across X (or Y).
fn mirrored(steps: &mut [path::Step], y: bool, at: f64) {
    use path::{How, Step};
    let to = |p: DVec2| if y { DVec2::new(p.x, 2.0 * at - p.y) } else { DVec2::new(2.0 * at - p.x, p.y) };
    let off = to(DVec2::ZERO);
    for s in steps {
        match s {
            Step::Go(m) => {
                m.to = to(m.to.truncate()).extend(m.to.z);
                match &mut m.how {
                    How::Arc { center, cw } => (*center, *cw) = (to(*center), !*cw),
                    How::Lean(a) => *a = (to(a.truncate()) - off).extend(a.z),
                    _ => {}
                }
            }
            Step::Hole(h) => h.at = to(h.at),
            Step::Wear(Some(left)) => *left = !*left,
            Step::Wear(None) => {}
        }
    }
}

/// The same steps at each of the places, one after the other.
fn copied(steps: &mut Vec<path::Step>, c: &mendy_document::cam::Copies, over: f64) -> Result<(), String> {
    use path::{For, How, Move, Step};
    let places = c.places();
    if places.len() * steps.len() > 4_000_000 {
        return Err("So many copies are too much.".into());
    }
    let own = std::mem::take(steps);
    for (turn, about, by) in places {
        let (u, about, by) = (DVec2::from_angle(turn.to_radians()), DVec2::from(about), DVec2::from(by));
        let to = |p: DVec2| about + u.rotate(p - about) + by;
        let mut first = !steps.is_empty();
        for s in &own {
            let new = match *s {
                Step::Go(m) => {
                    let p = to(m.to.truncate());
                    if std::mem::take(&mut first) && m.to.z < over - 1e-6 {
                        steps.push(Step::Go(Move { to: p.extend(over), how: How::Line, why: For::Rapid, feed: 0.0 }));
                    }
                    Step::Go(Move { to: p.extend(m.to.z), how: match m.how { How::Arc { center, cw } => How::Arc { center: to(center), cw }, How::Lean(a) => How::Lean(u.rotate(a.truncate()).extend(a.z)), h => h }, ..m })
                }
                Step::Hole(h) => Step::Hole(path::Hole { at: to(h.at), ..h }),
                s => s,
            };
            steps.push(new);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
