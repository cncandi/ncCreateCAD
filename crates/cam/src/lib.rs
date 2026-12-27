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
mod flat;
mod form;
pub mod hold;
mod lathe;
pub mod path;
pub mod post;
pub mod shape;

pub use adaptive::widest;
use area::Area;
use glam::{DMat3, DVec2, DVec3};
use mendy_document::cam::{Cam, Op, OpKind, Origin, Setup, SetupKind, Stock, Tool};
use path::{Path, Pen};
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
}

impl Frame {
    pub fn to(&self, p: DVec3) -> DVec3 {
        self.axes.transpose() * (p - self.at)
    }
    pub fn back(&self, p: DVec3) -> DVec3 {
        self.axes * p + self.at
    }
    /// This one, given in the space of another: it takes places from there
    /// to here.
    pub fn seen_from(&self, other: &Frame) -> Frame {
        Frame { axes: other.axes.transpose() * self.axes, at: other.to(self.at) }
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
            // The same block, seen from here.
            let p = (0..8).map(|i| turn * f.back(DVec3::new(if i & 1 == 0 { b.lo.x } else { b.hi.x }, if i & 2 == 0 { b.lo.y } else { b.hi.y }, if i & 4 == 0 { b.lo.z } else { b.hi.z })));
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
    (Frame { axes, at: axes * at }, b)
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
    /// What the setup before left, and its frame as seen from this setup.
    pub before: Option<(check::Left, Frame)>,
}

impl Job {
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
    /// The stock as it begins, where that is not a whole block.
    pub begun: Option<&'a check::Left>,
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
        if out.empty() { a } else { a.minus(&out) }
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

/// The same after an earlier setup.
pub const GONE: &str = "The setup before leaves nothing for this one: it is left out.";

/// The ways of all operations of a setup: each one, or why there is none.
pub fn plan(job: &Job, tell: &(dyn Fn(usize, f64) -> bool + Sync)) -> Vec<(usize, Result<Path, String>)> {
    let s = &job.cam.setups[job.setup];
    let mut out = vec![];
    // (Coarse: only to know where there is something.)
    let begun = job.before.is_some().then(|| check::Left::new(job, 60_000));
    let mut top = begun.as_ref().map_or(job.block.hi.z, |b| b.top().min(job.block.hi.z));
    for (i, op) in s.ops.iter().enumerate().filter(|o| !o.1.suppressed) {
        let r = one(job, i, op, top, begun.as_ref(), &|f| tell(i, f));
        if let (OpKind::Face, Ok(p)) = (op.kind, &r) {
            // All of it, if the whole stock was faced.
            if job.sights[i].floors.is_empty() {
                top = p.steps.iter().filter_map(|s| if let path::Step::Go(m) = s { Some(m.to.z) } else { None }).fold(top, f64::min);
            }
        }
        let stop = matches!(&r, Err(e) if e == "Stopped.");
        out.push((i, r));
        if stop {
            break;
        }
    }
    out
}

fn one(job: &Job, i: usize, op: &Op, top: f64, begun: Option<&check::Left>, tell: Tell) -> Result<Path, String> {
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
    match s.kind {
        SetupKind::Lathe => lathe::cut(&mut w)?,
        SetupKind::Mill => match op.kind {
            OpKind::Face => flat::face(&mut w)?,
            OpKind::Pocket => flat::pocket(&mut w)?,
            OpKind::Contour => flat::contour(&mut w)?,
            OpKind::Drill => flat::drill(&mut w)?,
            OpKind::Chamfer => flat::chamfer(&mut w)?,
            OpKind::ThreadMill => flat::thread(&mut w)?,
            OpKind::Engrave => flat::engrave(&mut w)?,
            OpKind::VCarve => flat::carve(&mut w)?,
            OpKind::Rough => form::rough(&mut w)?,
            k if k.follows() => form::finish(&mut w)?,
            k => return Err(format!("{} is for a lathe.", k.name())),
        },
    }
    if tell(1.0) {
        return Err("Stopped.".into());
    }
    if s.kind == SetupKind::Mill {
        w.pen.up();
        let (gap, plunge) = (w.apart, w.pen.plunge);
        let a = hold::around(&mut w.pen.steps, &job.holds, &w.stem, gap, over, plunge);
        if a.holes > 0 {
            w.note(format!("{} hole(s) lie under what holds the stock, and are left out.", a.holes));
        }
        if !a.names.is_empty() && a.holes == 0 {
            w.note(format!("It is lifted over {}: what lies there is left standing.", a.names.join(", ")));
        }
        if !w.pen.steps.iter().any(|s| matches!(s, path::Step::Hole(_) | path::Step::Go(path::Move { why: path::For::Cut, .. }))) && !a.names.is_empty() {
            return Err(format!("All of it lies at {}: hold the stock another way.", a.names.join(", ")));
        }
    }
    if w.pen.steps.is_empty() {
        return Err("There is nothing to cut.".into());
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

#[cfg(test)]
mod tests;
