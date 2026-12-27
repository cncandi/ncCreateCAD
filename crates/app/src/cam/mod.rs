//! The CAM tab: how the open part is cut on a mill or a lathe. The machine,
//! tools, setups and operations are kept with the part; their toolpaths are
//! planned and tried out by mendy-cam on another thread, and are not.
//!
//! Experimental: nobody has cut a part with it yet, and the panel, the view
//! and every program it writes say so.

#[cfg(not(target_arch = "wasm32"))]
pub mod ai;
pub mod report;
pub mod shelf;
mod show;
mod ui;

pub use show::{drag, fixtures, lines, model, overlay, tiles};
#[cfg(test)]
pub use show::{redone, whole};
pub use ui::{editor, ribbon, tree};

use crate::commands::KernelRes;
use crate::state::{Cad, Sel};
use bevy::prelude::{DetectChangesMut, NonSend, ResMut};
use glam::{DVec2, DVec3};
use mendy_cam::area::Area;
use mendy_cam::check::{self, Left, Trial};
use mendy_cam::path::Path;
use mendy_cam::shape::Shape;
use mendy_cam::hold::{self, Solid};
use mendy_cam::{Before, Block, Bore, Frame, Job, Sight, placed, plan, post, round};
use mendy_document::cam::{Cam, Hold, HoldKind, Op, OpKind, Rotary, Setup, SetupKind, Stock, ToolKind};
use mendy_document::simulation::{Toward, Way};
use mendy_document::{EdgeRef, FaceRef, FeatureKind};
use mendy_kernel::Kernel;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};

pub const NOTE: &str = "CAM is experimental: no part has been cut with it yet. Check every program, and run it in the air first.";

/// What the panel changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Machine,
    Tool(usize),
    Setup(usize),
    /// A vise, a clamp...
    Hold(usize, usize),
    Op(usize, usize),
}

/// All of the CAM as it would be with OK.
#[derive(Clone)]
pub struct Edit {
    pub what: What,
    pub cam: Cam,
    /// It is made just now.
    pub fresh: bool,
    pub error: Option<String>,
}

/// The toolpaths of a setup, and how they went.
pub struct Done {
    /// What `off` found, once asked.
    measured: std::sync::OnceLock<(f64, f64)>,
    /// The CAM they were made from, and the `shape_version` of the part.
    pub cam: Cam,
    pub setup: usize,
    version: u64,
    pub frame: Frame,
    pub job: Job,
    /// Those that could be made; `Path::op` tells whose they are.
    pub paths: Vec<Path>,
    /// Operations that could not, and why.
    pub failed: Vec<(usize, String)>,
    /// Those with nothing to do after a thicker tool or an earlier setup.
    pub idle: Vec<(usize, &'static str)>,
    pub trial: Trial,
    /// The part's height (or radius) where the stock is measured.
    pub tops: Vec<f32>,
}

impl Done {
    /// Something that must not be cut like this.
    pub fn bad(&self) -> bool {
        !self.failed.is_empty() || self.trial.problems.iter().any(|p| p.bad)
    }

    /// How much stands over the part, of a stock on the way.
    pub fn over(&self, l: &Left) -> Vec<f32> {
        match l {
            Left::Mill { z, bottom, .. } => z.iter().zip(&self.tops).map(|(z, t)| if z.is_finite() { z.max(*bottom) - t } else { 0.0 }).collect(),
            Left::Bar { out, .. } => out.iter().zip(&self.tops).map(|(r, t)| r - t).collect(),
        }
    }

    /// The most that is left standing on the part and in its holes, and the
    /// deepest cut into it. At a wall the part has two heights: a cell of the
    /// stock is held against all that lie around it.
    pub fn off(&self) -> (f64, f64) {
        *self.measured.get_or_init(|| self.measure())
    }

    fn measure(&self) -> (f64, f64) {
        let (n, left): ([usize; 2], Vec<f32>) = match &self.trial.left {
            Left::Mill { z, bottom, n, .. } => (*n, z.iter().map(|z| if z.is_finite() { z.max(*bottom) } else { f32::NAN }).collect()),
            Left::Bar { out, .. } => ([out.len(), 1], out.clone()),
        };
        let low = match &self.trial.left { Left::Mill { bottom, .. } => *bottom, _ => 0.0 };
        let near = |i: usize| {
            let (x, y) = (i % n[0], i / n[0]);
            (y.saturating_sub(1)..=(y + 1).min(n[1] - 1)).flat_map(move |v| (x.saturating_sub(1)..=(x + 1).min(n[0] - 1)).map(move |u| v * n[0] + u))
        };
        // Beside the part, from the edge of the block inwards: scrap.
        let mut scrap = vec![false; left.len()];
        let mut go: Vec<usize> = (0..left.len()).filter(|i| left[*i].is_nan() || i % n[0] == 0 || i % n[0] == n[0] - 1 || n[1] > 1 && (*i < n[0] || i + n[0] >= left.len())).collect();
        while let Some(i) = go.pop() {
            if !scrap[i] && (left[i].is_nan() || self.tops[i] <= low + 1e-3) {
                scrap[i] = true;
                go.extend(near(i));
            }
        }
        let (mut most, mut deep) = (0f32, 0f32);
        for i in (0..left.len()).filter(|i| !scrap[*i]) {
            let (lo, hi) = near(i).map(|j| self.tops[j]).fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)));
            most = most.max(left[i] - hi);
            deep = deep.max(lo - left[i]);
        }
        (most as f64, deep as f64)
    }

    pub fn minutes(&self) -> f64 {
        self.trial.minutes.iter().sum()
    }
}

type Answer = Result<Vec<Done>, String>;

struct Running {
    setup: usize,
    stop: Arc<AtomicBool>,
    doing: Arc<Mutex<String>>,
    part: Arc<AtomicU32>,
    rx: Mutex<mpsc::Receiver<Answer>>,
    /// In the browser, which has no threads: see `sim::Job`.
    #[cfg(target_arch = "wasm32")]
    later: Mutex<Option<(u8, Box<dyn FnOnce() + Send>)>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

#[derive(Default)]
pub struct Cut {
    /// The setup that is worked on.
    pub open: usize,
    pub edit: Option<Edit>,
    pub naming: Option<(What, String)>,
    /// Toolpaths of this setup are to be made, once the kernel is there.
    pub ask: Option<usize>,
    running: Option<Running>,
    pub done: Vec<Arc<Done>>,
    pub error: Option<String>,
    /// The toolpaths are drawn; of one operation alone?
    pub lines: bool,
    pub only: Option<usize>,
    /// The stock is shown in place of the model, after so many pieces.
    pub stock: bool,
    pub at: usize,
    pub play: bool,
    pub speed: f64,
    /// Time that was not enough for the next piece, minutes.
    rest: f64,
    /// How much of the next piece is done, 0 to 1.
    pub part: f64,
    /// The stock of a setup, after so many pieces and that part of the next.
    now: Option<(usize, usize, f64, Left)>,
    /// Where setups lie, as last asked for.
    lie: Mutex<Vec<(u64, Vec<Setup>, (Frame, Block))>>,
    /// A clamp follows the mouse.
    pub held: bool,
    /// Which program was read last, to be shown.
    pub reading: Option<(String, String)>,
    /// Tools for every part.
    pub shelf: shelf::Shelf,
    /// An operation of the tree on its way to another place.
    pub carry: Option<(usize, usize)>,
    /// Changes whenever what is shown does.
    pub version: u64,
}

impl Cut {
    pub fn busy(&self) -> bool {
        self.running.is_some() || self.ask.is_some()
    }

    pub fn progress(&self) -> Option<(String, f32)> {
        self.running.as_ref().map(|j| (j.doing.lock().map_or(String::new(), |d| d.clone()), f32::from_bits(j.part.load(Relaxed))))
    }

    pub fn stop(&mut self) {
        self.running = None;
        self.ask = None;
    }

    pub fn result(&self) -> Option<&Arc<Done>> {
        self.done.iter().find(|d| d.setup == self.open)
    }

    /// The stock is on the screen in place of the model.
    pub fn showing(&self) -> bool {
        self.stock && self.result().is_some()
    }

    pub fn hide(&mut self) {
        (self.stock, self.play, self.lines, self.only) = (false, false, false, None);
        self.version += 1;
    }
}

/// Is CAM what is being done?
pub fn active(cad: &Cad) -> bool {
    !cad.home && !cad.in_drawing && !cad.in_assembly() && cad.sketch.is_none() && cad.cm_tab == crate::state::CmTab::Cam
}

pub fn cam(cad: &Cad) -> Option<&Cam> {
    cad.doc.cam.as_deref()
}

/// The CAM of the part, or what it begins with.
pub fn cam_or_new(cad: &Cad) -> Cam {
    cam(cad).cloned().unwrap_or_else(|| Cam::new(cad.doc.material.as_deref()))
}

/// Change it, to be undone in one step.
pub fn change(cad: &mut Cad, f: impl FnOnce(&mut Cam)) {
    let mut c = cam_or_new(cad);
    f(&mut c);
    if cam(cad) != Some(&c) {
        cad.checkpoint();
        cad.doc.cam = Some(Box::new(c));
    }
}

/// Were these toolpaths made from the part and the operations as they are?
pub fn fresh(cad: &Cad, d: &Done) -> bool {
    let strip = |s: &Setup| { let mut s = s.clone(); s.name.clear(); s };
    let same = |c: &Cam, i: usize| {
        let used = |c: &Cam| c.setups.get(i).map(|s| s.ops.iter().filter(|o| !o.suppressed).filter_map(|o| c.tool(o.tool).cloned()).collect::<Vec<_>>());
        c.setups.get(i).map(strip) == d.cam.setups.get(i).map(strip) && used(c) == used(&d.cam)
    };
    d.version == cad.shape_version && cam(cad).is_some_and(|c| {
        // With those it goes on from; and what a table turns along with it.
        let table = c.machine.rotary == Rotary::None || c.setups.first().map(|s| &s.holds) == d.cam.setups.first().map(|s| &s.holds);
        c.machine == d.cam.machine && table && same(c, d.setup) && (1..=d.setup).rev().take_while(|i| goes_on(c, *i)).all(|i| same(c, i - 1))
    })
}

/// Does a setup begin with what the one before it left?
pub fn goes_on(c: &Cam, i: usize) -> bool {
    i > 0 && c.setups.get(i).is_some_and(|s| s.stock == Stock::Before)
}

/// The model has another number now, and is the same.
pub fn renumbered(cad: &mut Cad, from: u64) {
    let to = cad.shape_version;
    for d in &mut cad.cam.done {
        if d.version == from && let Some(d) = Arc::get_mut(d) {
            d.version = to;
        }
    }
}

fn begin(cad: &mut Cad, what: What, cam: Cam, fresh: bool) {
    cad.cam.hide();
    cad.selection.clear();
    cad.cam.edit = Some(Edit { what, cam, fresh, error: None });
}

pub fn edit(cad: &mut Cad, what: What) {
    let c = cam_or_new(cad);
    begin(cad, what, c, false);
}

pub fn new_tool(cad: &mut Cad, kind: ToolKind) {
    let mut c = cam_or_new(cad);
    c.add_tool(kind, if kind == ToolKind::FaceMill { 25.0 } else if kind == ToolKind::Grooving { 3.0 } else { 6.0 });
    let i = c.tools.len() - 1;
    begin(cad, What::Tool(i), c, true);
}

pub fn new_setup(cad: &mut Cad, kind: SetupKind) {
    let mut c = cam_or_new(cad);
    let i = c.new_setup(kind);
    c.setups[i].up = lies(cad);
    if kind == SetupKind::Lathe {
        c.setups[i].face = turned_face(cad);
        c.setups[i].stock = Stock::Bar([1.0, 10.0, 1.0]);
    }
    begin(cad, What::Setup(i), c, true);
}

/// The part in a rotary axis, cut all round.
pub fn new_round(cad: &mut Cad) {
    let mut c = cam_or_new(cad);
    let i = c.new_setup(SetupKind::Mill);
    make_round(cad, &mut c, i);
    begin(cad, What::Setup(i), c, true);
}

/// A new setup as one for a rotary axis.
fn make_round(cad: &Cad, c: &mut Cam, i: usize) {
    let s = &mut c.setups[i];
    (s.flip, s.along, s.against, s.turned) = (false, None, false, 0.0);
    s.round = true;
    s.face = turned_face(cad);
    s.up = Way { toward: long_way(cad), reverse: false };
    s.stock = Stock::Bar([1.0, 10.0, 2.0]);
    (s.origin.z, s.origin.x) = (0, 1);
    if !c.machine.rotary.round() {
        c.machine.rotary = Rotary::A;
    }
}

/// The way a part is longest.
fn long_way(cad: &Cad) -> Toward {
    let Some((lo, hi)) = cad.out.bbox else { return Toward::X };
    let s = hi - lo;
    if s.x >= s.max_element() - 1e-9 { Toward::X } else if s.y >= s.max_element() - 1e-9 { Toward::Y } else { Toward::Z }
}

/// Another setup like one there is, the other side up.
pub fn new_opposite(cad: &mut Cad, of: usize) {
    let mut c = cam_or_new(cad);
    let i = c.new_setup(SetupKind::Mill);
    let b = c.setups[of].clone();
    let s = &mut c.setups[i];
    (s.up, s.face, s.flip, s.along, s.against, s.turned) = (b.up, b.face, b.flip, b.along, b.against, b.turned);
    s.turn_over();
    begin(cad, What::Setup(i), c, true);
}

/// Something that holds the stock, where one would put it.
pub fn placed_hold(cad: &Cad, c: &Cam, setup: usize, kind: HoldKind) -> Hold {
    let s = &c.setups[setup];
    let (_, b) = frame_of(cad, c, setup);
    let size = b.hi - b.lo;
    let mut h = Hold { name: s.fresh_hold(kind), ..Hold::new(kind) };
    let tidy = |x: f64| (x * 2.0).round() / 2.0;
    match kind {
        HoldKind::Vise => {
            // It presses across the shorter way.
            let along = if size.x >= size.y { size.x } else { h.turned = 90.0; size.y };
            h.wide = tidy(along * 1.1).clamp(40.0, 200.0);
            h.grip = tidy((size.z * 0.3).clamp(1.0, 8.0));
            h.part = goes_on(c, setup);
        }
        HoldKind::Clamp => {
            // One side after the other.
            let n = s.holds.iter().filter(|h| h.kind == kind).count() % 4;
            h.turned = [180.0, 0.0, 270.0, 90.0][n];
            let u = [DVec2::NEG_X, DVec2::X, DVec2::NEG_Y, DVec2::Y][n];
            let half = size.truncate() / 2.0;
            let on = (half.dot(u.abs()) * 0.3).min(12.0);
            h.at = (u * (half.dot(u.abs()) - on)).to_array().map(tidy);
            h.long = tidy(on + 55.0);
        }
        HoldKind::Screw => h.at = [-size.x / 2.0 + 6.0, -size.y / 2.0 + 6.0].map(tidy),
        HoldKind::Block => {
            h.at = [tidy(size.x / 2.0 + h.long / 2.0), 0.0];
            h.thick = tidy(size.z * 0.5).max(1.0);
            h.down = tidy(size.z * 0.5);
        }
        HoldKind::Chuck => h.wide = tidy(b.bar.map_or(size.x, |b| b.1 * 2.0) + 60.0).max(80.0),
        HoldKind::Tailstock => {}
    }
    if let (HoldKind::Chuck, Stock::Bar(m)) = (kind, s.stock) {
        // Only what stands out of the part at the back, if that is enough.
        h.grip = tidy((m[1] - 1.0).max(3.0));
    }
    h
}

pub fn new_hold(cad: &mut Cad, kind: HoldKind) {
    let mut c = cam_or_new(cad);
    if c.setups.is_empty() {
        cad.set_status("Make a setup first: how the part lies in the machine.");
        return;
    }
    let s = cad.cam.open.min(c.setups.len() - 1);
    if c.setups[s].round {
        cad.set_status("In a rotary axis the bar is held at its end: give the stock more there.");
        return;
    }
    let h = placed_hold(cad, &c, s, kind);
    c.setups[s].holds.push(h);
    let i = c.setups[s].holds.len() - 1;
    begin(cad, What::Hold(s, i), c, true);
}

/// Where something is put by hand: a strap comes from the nearest side.
pub fn put_hold(h: &mut Hold, b: &Block, p: DVec2) {
    let mid = (b.lo + b.hi).truncate() / 2.0;
    let q = p - mid;
    h.at = q.to_array().map(|x| (x * 2.0).round() / 2.0);
    if h.kind == HoldKind::Clamp && h.turned.rem_euclid(90.0) < 1e-6 {
        let half = (b.hi - b.lo).truncate() / 2.0;
        let sides = [(half.x - q.x, 0.0), (half.y - q.y, 90.0), (half.x + q.x, 180.0), (half.y + q.y, 270.0)];
        let (far, turned) = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        h.turned = turned;
        h.long = h.long.max((far + 40.0).round());
    }
}

/// An operation with what is selected in it.
pub fn new_op(cad: &mut Cad, kind: OpKind) {
    let mut c = cam_or_new(cad);
    if c.setups.is_empty() {
        cad.set_status("Make a setup first: how the part lies in the machine.");
        return;
    }
    let s = cad.cam.open.min(c.setups.len() - 1);
    let op = suited(&mut c, s, kind);
    c.setups[s].ops.push(op);
    let i = c.setups[s].ops.len() - 1;
    let picked = std::mem::take(&mut cad.selection);
    begin(cad, What::Op(s, i), c, true);
    cad.selection = picked;
    take_picks(cad);
}

/// A finishing operation whose tool leans along the shape.
pub fn new_leaning(cad: &mut Cad, kind: OpKind) {
    new_op(cad, kind);
    if let Some(e) = &mut cad.cam.edit && let What::Op(i, k) = e.what {
        e.cam.setups[i].ops[k].lean = 45.0;
    }
}

/// An operation to another place, before what is there now; of the same setup
/// or another. Its toolpaths are to be made again.
pub fn move_op(cad: &mut Cad, from: (usize, usize), to: (usize, usize)) {
    let c = cam_or_new(cad);
    let Some(o) = c.setups.get(from.0).and_then(|s| s.ops.get(from.1)) else { return };
    let Some(s) = c.setups.get(to.0) else { return };
    if from.0 == to.0 && (to.1 == from.1 || to.1 == from.1 + 1) {
        return;
    }
    let fits = if s.kind == SetupKind::Lathe { OpKind::LATHE.contains(&o.kind) } else { OpKind::MILL.contains(&o.kind) && (!s.round || o.kind.round()) };
    if !fits {
        cad.set_status(format!("{} is not done in {}.", o.kind.name(), s.name));
        return;
    }
    // Toolpaths tell operations by their number.
    cad.cam.done.retain(|d| d.setup != from.0 && d.setup != to.0);
    cad.cam.hide();
    change(cad, |c| {
        let mut o = c.setups[from.0].ops.remove(from.1);
        let at = if from.0 == to.0 && to.1 > from.1 { to.1 - 1 } else { to.1 };
        let l = &c.setups[to.0];
        if l.ops.iter().any(|x| x.name == o.name) {
            o.name = l.fresh_name(o.kind);
        }
        let l = &mut c.setups[to.0].ops;
        l.insert(at.min(l.len()), o);
    });
}

/// A new operation as one usually has it.
pub fn suited(c: &mut Cam, setup: usize, kind: OpKind) -> Op {
    let t = c.tool_for(kind);
    let mut op = Op::new(kind, t);
    if let Some(t) = c.tool(t) {
        op.suit_in(t, c.stuff, c.setups[setup].round);
    }
    op.name = c.setups[setup].fresh_name(kind);
    op
}

/// Lying flat: up is the way it is thinnest, on the side with more to cut.
fn lies(cad: &Cad) -> Way {
    let usual = Way { toward: Toward::Y, reverse: false };
    let Some((lo, hi)) = cad.out.bbox else { return usual };
    let size = hi - lo;
    let least = size.min_element() * 1.02;
    let toward = if size.y <= least { Toward::Y } else if size.z <= least { Toward::Z } else { Toward::X };
    let up = toward.vector().unwrap_or(DVec3::Y);
    // Floors that lie below the top of their side.
    let deep = |up: DVec3| -> f64 {
        let top = up.dot(if up.max_element() > 0.5 { hi } else { lo });
        cad.out.faces.iter().filter(|f| f.planar && f.normal.dot(up) > 0.999 && f.center.dot(up) < top - 1e-3).map(|f| f.area).sum()
    };
    Way { toward, reverse: deep(-up) > deep(up) + 1e-3 }
}

/// The round face a part is turned about: the one with the most area about
/// one axis.
fn turned_face(cad: &Cad) -> Option<FaceRef> {
    let f = &cad.out.faces;
    let round = |i: usize| f[i].axis.map(|(p, d)| (p, d.normalize_or_zero()));
    let same = |a: (DVec3, DVec3), b: (DVec3, DVec3)| a.1.dot(b.1).abs() > 0.9999 && (b.0 - a.0).cross(a.1).length() < 1e-2;
    (0..f.len()).filter_map(|i| Some((i, round(i)?))).max_by(|a, b| {
        let all = |x: &(usize, (DVec3, DVec3))| (0..f.len()).filter(|j| round(*j).is_some_and(|o| same(x.1, o))).map(|j| f[j].area).sum::<f64>();
        all(a).total_cmp(&all(b))
    }).map(|x| f[x.0].face_ref())
}

fn is_sketch(cad: &Cad, id: mendy_document::FeatureId) -> bool {
    cad.doc.features.iter().any(|f| f.id == id && matches!(f.kind, FeatureKind::Sketch { .. }))
}

/// What is clicked while the panel is open goes into it, or out again.
pub fn take_picks(cad: &mut Cad) {
    let Some(mut e) = cad.cam.edit.take() else { return };
    for s in std::mem::take(&mut cad.selection) {
        match (e.what, s) {
            (What::Setup(i), Sel::Face(f)) => {
                let (r, x) = (cad.out.faces[f].face_ref(), &cad.out.faces[f]);
                let s = &mut e.cam.setups[i];
                if (s.kind == SetupKind::Lathe || s.round) && x.axis.is_none() {
                    e.error = Some("Select a round face: the part turns about its axis.".into());
                } else if !x.planar && x.axis.is_none() {
                    e.error = Some("Select a flat or a round face.".into());
                } else {
                    s.face = if s.face.is_some_and(|o| crate::scene::find_face(cad, &o) == Some(f)) { None } else { Some(r) };
                    s.flip = false;
                    e.error = None;
                }
            }
            // X goes along an edge.
            (What::Setup(i), Sel::Edge(x)) if e.cam.setups[i].kind == SetupKind::Mill && !e.cam.setups[i].round => {
                let (r, s) = (cad.out.edges[x].edge_ref(), &mut e.cam.setups[i]);
                if !{ let p = &cad.out.edges[x].points; p.iter().all(|q| (*q - r.a).cross((r.b - r.a).normalize_or_zero()).length() < 1e-3) && r.a.distance(r.b) > 1e-3 } {
                    e.error = Some("Select a straight edge for X.".into());
                } else {
                    s.along = if s.along.is_some_and(|o| edge_now(cad, &o) == Some(x)) { None } else { Some(r) };
                    e.error = None;
                }
            }
            // The jaws press on the side that is clicked.
            (What::Hold(i, k), Sel::Face(f)) if e.cam.setups[i].holds[k].kind == HoldKind::Vise => {
                let (frame, _) = frame_of(cad, &e.cam, i);
                let n = frame.axes.transpose() * cad.out.faces[f].normal;
                if cad.out.faces[f].planar && n.z.abs() < 0.01 {
                    e.cam.setups[i].holds[k].turned = (n.y.atan2(n.x).to_degrees() - 90.0).rem_euclid(180.0);
                    e.error = None;
                } else {
                    e.error = Some("Select an upright, flat side for the jaws.".into());
                }
            }
            (What::Op(a, b), s) => {
                let op = &mut e.cam.setups[a].ops[b];
                e.error = None;
                match s {
                    Sel::Face(f) => match op.faces.iter().position(|r| crate::scene::find_face(cad, r) == Some(f)) {
                        Some(i) => { op.faces.remove(i); }
                        None => op.faces.push(cad.out.faces[f].face_ref()),
                    },
                    Sel::Edge(x) => match op.edges.iter().position(|r| crate::scene::find_edge(cad, r) == Some(x)) {
                        Some(i) => { op.edges.remove(i); }
                        None => op.edges.push(cad.out.edges[x].edge_ref()),
                    },
                    Sel::Feature(id) | Sel::SketchLine(id, _) | Sel::SketchPoint(id, _) if is_sketch(cad, id) => match op.sketches.iter().position(|s| *s == id) {
                        Some(i) => { op.sketches.remove(i); }
                        None => op.sketches.push(id),
                    },
                    _ => {}
                }
            }
            _ => {}
        }
    }
    cad.cam.edit = Some(e);
}

/// OK: what the panel shows is kept.
pub fn accept(cad: &mut Cad) {
    let Some(mut e) = cad.cam.edit.take() else { return };
    if let Err(w) = sound(&e) {
        e.error = Some(w);
        cad.cam.edit = Some(e);
        return;
    }
    if let What::Setup(i) | What::Op(i, _) | What::Hold(i, _) = e.what {
        cad.cam.open = i;
    }
    if cam(cad) != Some(&e.cam) {
        cad.checkpoint();
        cad.doc.cam = Some(Box::new(e.cam));
    }
}

fn sound(e: &Edit) -> Result<(), String> {
    let c = &e.cam;
    match e.what {
        What::Tool(i) => {
            let t = &c.tools[i];
            if c.tools.iter().enumerate().any(|(j, o)| j != i && o.number == t.number) {
                return Err(format!("There is another tool {}.", t.number));
            }
            if t.diameter <= 0.0 || t.rpm <= 0.0 || t.feed <= 0.0 || t.plunge <= 0.0 {
                return Err("Its size, speed and feeds must be more than 0.".into());
            }
            if t.kind == ToolKind::BullNose && t.corner * 2.0 > t.diameter + 1e-9 {
                return Err("Its corner radius is more than half of it.".into());
            }
            if t.flute > t.length + 1e-9 {
                return Err("It cuts higher than it stands out of its holder.".into());
            }
        }
        What::Setup(i) if i == 0 && c.setups[i].stock == Stock::Before => return Err("There is no setup before this one: choose its stock.".into()),
        What::Hold(i, k) => {
            let h = &c.setups[i].holds[k];
            if c.setups[i].round {
                return Err("In a rotary axis the bar is held at its end: give the stock more there. Fixtures are for a table.".into());
            }
            if !(HoldKind::MILL.contains(&h.kind) && c.setups[i].kind == SetupKind::Mill || HoldKind::LATHE.contains(&h.kind) && c.setups[i].kind == SetupKind::Lathe) {
                return Err(format!("A {} does not go on this machine.", h.kind.name().to_lowercase()));
            }
            if h.wide <= 0.0 || matches!(h.kind, HoldKind::Vise | HoldKind::Chuck) && h.grip <= 0.0 {
                return Err("Its size and its grip must be more than 0.".into());
            }
        }
        What::Setup(i) if c.setups[i].kind == SetupKind::Lathe && !matches!(c.setups[i].stock, Stock::Bar(_)) => return Err("A lathe turns a round bar.".into()),
        What::Setup(i) if c.setups[i].round && !matches!(c.setups[i].stock, Stock::Bar(_)) => return Err("In a rotary axis it is cut from a round bar.".into()),
        _ => {}
    }
    Ok(())
}

/// The faces and edges the panel holds, to be lit.
pub fn lit(cad: &Cad) -> (Vec<usize>, Vec<usize>) {
    let op = |o: &Op| (o.faces.iter().filter_map(|f| crate::scene::find_face(cad, f)).collect(), o.edges.iter().filter_map(|e| crate::scene::find_edge(cad, e)).collect());
    match &cad.cam.edit {
        Some(e) => match e.what {
            What::Setup(i) => (e.cam.setups[i].face.iter().filter_map(|f| crate::scene::find_face(cad, f)).collect(), e.cam.setups[i].along.iter().filter_map(|x| edge_now(cad, x)).collect()),
            What::Op(a, b) => op(&e.cam.setups[a].ops[b]),
            _ => Default::default(),
        },
        None => Default::default(),
    }
}

/// An edge that was selected, as far as it is still there.
fn edge_now(cad: &Cad, e: &EdgeRef) -> Option<usize> {
    crate::scene::find_edge(cad, e).filter(|x| cad.out.edges[*x].edge_ref().mid.distance(e.mid) < 1e-3 + cad.model_extent() as f64 * 0.05)
}

/// Where a setup is in the part, and its block; of the drawn mesh.
pub fn frame_of(cad: &Cad, c: &Cam, i: usize) -> (Frame, Block) {
    // (Asked for each frame, and a model may have a million corners.)
    let from = (1..=i).rev().take_while(|k| goes_on(c, *k)).last().map_or(i, |k| k - 1);
    let key: Vec<Setup> = c.setups[from..=i].iter().map(|s| Setup { name: String::new(), ops: vec![], holds: vec![], ..s.clone() }).collect();
    if let Ok(l) = cad.cam.lie.lock() && let Some(x) = l.iter().find(|x| x.0 == cad.shape_version && x.1 == key) {
        return x.2;
    }
    let p: Vec<DVec3> = cad.out.mesh.positions.iter().map(|p| DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64)).collect();
    let got = place(cad, c, i, &p);
    if let Ok(mut l) = cad.cam.lie.lock() {
        l.truncate(5);
        l.insert(0, (cad.shape_version, key, got));
    }
    got
}

fn place(cad: &Cad, c: &Cam, i: usize, points: &[DVec3]) -> (Frame, Block) {
    let before = goes_on(c, i).then(|| place(cad, c, i - 1, points));
    let (s, axis) = held(cad, &c.setups[i]);
    placed(&s, points.iter().copied(), axis, before)
}

/// What stands about the stock of a setup: its own vise and clamps, and those
/// of the first where a table turns it all.
pub fn standing(c: &Cam, i: usize, at: &(Frame, Block), first: impl FnOnce() -> (Frame, Block)) -> Vec<Solid> {
    let s = &c.setups[i];
    let mut l = hold::solids(&s.holds, &at.1, s.kind);
    if i > 0 && c.machine.rotary != Rotary::None && s.kind == SetupKind::Mill && !s.round && c.setups[0].kind == SetupKind::Mill && !c.setups[0].round {
        let (f, b) = first();
        l.extend(hold::solids(&c.setups[0].holds, &b, SetupKind::Mill).into_iter().map(|h| Solid { of: h.of + 1000, ..h.turned(&f, &at.0) }));
    }
    l
}

/// Which way a setup's X, Y and Z go.
pub fn axes_now(cad: &Cad, s: &Setup) -> glam::DMat3 {
    let (s, a) = held(cad, s);
    s.axes(a.map(|a| a.1))
}

/// The setup with its face as that is now, and the axis if it is round.
fn held(cad: &Cad, s: &Setup) -> (Setup, Option<(DVec3, DVec3)>) {
    let mut s = s.clone();
    s.along = s.along.and_then(|e| edge_now(cad, &e)).map(|e| cad.out.edges[e].edge_ref());
    let Some(f) = s.face.and_then(|f| crate::scene::find_face(cad, &f)).map(|f| &cad.out.faces[f]) else {
        s.face = None;
        return (s, None);
    };
    s.face = Some(f.face_ref());
    let axis = f.axis.map(|(p, d)| {
        let d = d.normalize_or(DVec3::Y);
        let m = d.abs().max_element();
        let d = if d.to_array().iter().any(|x| *x == -m) { -d } else { d };
        (p, if s.kind == SetupKind::Lathe && s.up.reverse { -d } else { d })
    });
    (s, axis)
}

/// Pieces of lines put end to end, as long as they go on. Closed ones end
/// where they begin.
pub fn chained(mut l: Vec<Vec<DVec3>>) -> Vec<Vec<DVec3>> {
    let near = |a: DVec3, b: DVec3| a.distance_squared(b) < 1e-6;
    let mut out = vec![];
    l.retain(|l| l.len() > 1);
    while let Some(mut c) = l.pop() {
        loop {
            let (a, b) = (c[0], c[c.len() - 1]);
            if c.len() > 2 && near(a, b) {
                break;
            }
            let Some((i, end, flip)) = l.iter().enumerate().find_map(|(i, x)| {
                let (p, q) = (x[0], x[x.len() - 1]);
                if near(b, p) { Some((i, true, false)) } else if near(b, q) { Some((i, true, true)) } else if near(a, q) { Some((i, false, false)) } else if near(a, p) { Some((i, false, true)) } else { None }
            }) else { break };
            let mut x = l.swap_remove(i);
            if flip {
                x.reverse();
            }
            if end {
                c.extend_from_slice(&x[1..]);
            } else {
                x.pop();
                x.extend(c);
                c = x;
            }
        }
        let k = c.len() - 1;
        if near(c[0], c[k]) {
            c[k] = c[0];
        }
        out.push(c);
    }
    out
}

/// The lines of a sketch in the part's space, its letters too.
fn sketched(cad: &Cad, id: mendy_document::FeatureId) -> Vec<Vec<DVec3>> {
    let Some(f) = cad.out.frames.get(&id) else { return vec![] };
    let Some(FeatureKind::Sketch { sketch, .. }) = cad.doc.features.iter().find(|x| x.id == id).map(|x| &x.kind) else { return vec![] };
    let world = |l: Vec<DVec2>| -> Vec<DVec3> { l.into_iter().map(|p| f.to_world(p)).collect() };
    let all: Vec<Vec<DVec3>> = sketch.live_entities().filter(|(_, x)| !x.construction && x.reference.is_none()).map(|(e, _)| {
        let l = mendy_document::silhouette::sample(sketch, e);
        world(if l.is_empty() { mendy_document::sketch_ops::entity_samples(sketch, e) } else { l })
    }).collect();
    let mut out = chained(all);
    for (_, t) in sketch.live_texts() {
        for mut l in sketch.text_outlines(t) {
            if l.len() > 2 {
                if l[0].distance(l[l.len() - 1]) > 1e-6 {
                    l.push(l[0]);
                }
                out.push(world(l));
            }
        }
    }
    out
}

struct Seen<'a> {
    cad: &'a Cad,
    frame: &'a Frame,
    /// The triangles of each face, in the setup's space; about an axis they
    /// are not laid out yet.
    tris: Vec<Vec<[DVec3; 3]>>,
}

impl<'a> Seen<'a> {
    fn new(cad: &'a Cad, frame: &'a Frame) -> Seen<'a> {
        let m = &cad.out.mesh;
        let at = |i: u32| { let [x, y, z] = m.positions[i as usize]; frame.square(DVec3::new(x as f64, y as f64, z as f64)) };
        let mut tris = vec![vec![]; cad.out.faces.len()];
        for (t, f) in m.indices.chunks_exact(3).zip(&m.tri_face) {
            if let Some(l) = tris.get_mut(*f) {
                l.push([at(t[0]), at(t[1]), at(t[2])]);
            }
        }
        Seen { cad, frame, tris }
    }

    /// The holes that a drill gets into from above, all through the part.
    fn open_bores(&self, part: &Shape) -> Vec<Bore> {
        let all: Vec<usize> = (0..self.cad.out.faces.len()).collect();
        let mut b = self.bores(&all);
        if self.frame.roll.is_some() {
            return b;
        }
        // (Not those that something lies over.)
        b.retain(|b| part.top(b.at).is_none_or(|t| t < b.top - 1e-3));
        b
    }

    fn floor(&self, f: usize) -> Option<(Area, f64)> {
        let x = &self.cad.out.faces[f];
        if let Some(roll) = &self.frame.roll {
            // Round about the axis, and looking away from it.
            let (p, d) = x.axis?;
            let r = x.radius.filter(|r| *r > 0.0 && !x.cone)?;
            let p = self.frame.square(p);
            if d.normalize_or_zero().dot(self.frame.axes.x_axis).abs() < 0.9999 || p.y.hypot(p.z) > 1e-2 {
                return None;
            }
            let out: f64 = self.tris[f].iter().map(|t| { let (n, m) = ((t[1] - t[0]).cross(t[2] - t[0]), (t[0] + t[1] + t[2]) / 3.0); n.y * m.y + n.z * m.z }).sum();
            return (out > 0.0).then(|| (round::seen(&self.tris[f], roll), r - roll.zero));
        }
        let up = self.frame.axes.z_axis;
        if !x.planar || x.normal.dot(up) < 0.9999 {
            return None;
        }
        let l: Vec<Vec<DVec2>> = self.tris[f].iter().map(|t| t.map(|p| p.truncate()).to_vec()).collect();
        Some((Area::joined(&l), self.frame.to(x.center).z))
    }

    /// What faces cover, seen from the spindle.
    fn cover(&self, faces: &[usize]) -> Area {
        match &self.frame.roll {
            Some(r) => faces.iter().fold(Area::default(), |a, f| a.union(&round::seen(&self.tris[*f], r))),
            None => Area::joined(&faces.iter().flat_map(|f| self.seen(*f)).collect::<Vec<_>>()),
        }
    }

    fn seen(&self, f: usize) -> Vec<Vec<DVec2>> {
        self.tris[f].iter().filter_map(|t| {
            let mut l = t.map(|p| p.truncate()).to_vec();
            let a = (l[1] - l[0]).perp_dot(l[2] - l[0]);
            if a < 0.0 {
                l.reverse();
            }
            (a.abs() > 1e-9).then_some(l)
        }).collect()
    }

    /// Low and high end, radius, and whether it is a hole.
    fn round(&self, f: usize) -> Option<(DVec2, f64, f64, f64, bool)> {
        let x = &self.cad.out.faces[f];
        let (p, d) = x.axis?;
        let r = x.radius.filter(|r| *r > 0.0 && !x.cone)?;
        if let Some(roll) = &self.frame.roll {
            // A hole that looks straight away from the axis.
            let (p, u) = (self.frame.square(p), self.frame.axes.transpose() * d.normalize_or_zero());
            let off = p - DVec3::X * p.x - u * (p - DVec3::X * p.x).dot(u);
            if u.x.abs() > 0.01 || off.length() > 0.02 {
                return None;
            }
            let all = || self.tris[f].iter().flatten();
            let mid = all().map(|q| q.dot(u)).fold((f64::MAX, f64::MIN), |s, x| (s.0.min(x), s.1.max(x)));
            let u = if mid.0 + mid.1 < -1e-6 { -u } else { u };
            let (lo, hi) = all().map(|q| q.dot(u)).fold((f64::MAX, f64::MIN), |s, x| (s.0.min(x), s.1.max(x)));
            let into: f64 = self.tris[f].iter().map(|t| { let q = (t[0] + t[1] + t[2]) / 3.0; (t[1] - t[0]).cross(t[2] - t[0]).dot(q - DVec3::X * p.x - u * q.dot(u)) }).sum();
            let at = roll.to(DVec3::new(p.x, u.y, u.z));
            return Some((at.truncate(), r, lo - roll.zero, hi - roll.zero, into < 0.0));
        }
        if d.normalize_or_zero().dot(self.frame.axes.z_axis).abs() < 0.9999 {
            return None;
        }
        let c = self.frame.to(p).truncate();
        let (mut lo, mut hi, mut into) = (f64::MAX, f64::MIN, 0.0);
        for t in &self.tris[f] {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            into += n.truncate().dot((t[0] + t[1] + t[2]).truncate() / 3.0 - c);
            for q in t {
                lo = lo.min(q.z);
                hi = hi.max(q.z);
            }
        }
        Some((c, r, lo, hi, into < 0.0))
    }

    /// The round holes, halves of one put together.
    fn bores(&self, some: &[usize]) -> Vec<Bore> {
        let mut out: Vec<Bore> = vec![];
        for (at, r, bottom, top, hole) in some.iter().filter_map(|f| self.round(*f)) {
            if !hole {
                continue;
            }
            match out.iter_mut().find(|b| b.at.distance(at) < 1e-3 && (b.r - r).abs() < 1e-3 && bottom <= b.top + 1e-3 && top >= b.bottom - 1e-3) {
                Some(b) => (b.top, b.bottom) = (b.top.max(top), b.bottom.min(bottom)),
                None => out.push(Bore { at, r, top, bottom }),
            }
        }
        out
    }

    /// A line on the part, in the setup's space.
    fn laid(&self, l: &[DVec3]) -> Vec<DVec3> {
        let l: Vec<DVec3> = l.iter().map(|p| self.frame.square(*p)).collect();
        self.frame.roll.map_or(l.clone(), |r| round::line(&l, &r))
    }

    /// The lines of a sketch there; about an axis they are wrapped around the
    /// part, as long as they are drawn.
    fn drawn(&self, id: mendy_document::FeatureId, part: &Shape) -> Result<Vec<Vec<DVec3>>, String> {
        let all = sketched(self.cad, id);
        let Some(roll) = self.frame.roll else { return Ok(all.iter().map(|l| self.laid(l)).collect()) };
        let Some(f) = self.cad.out.frames.get(&id) else { return Ok(vec![]) };
        let mut n = self.frame.axes.transpose() * f.normal();
        if n.x.abs() > 0.01 {
            return Err("A sketch to be wrapped around the part has to lie along its axis, as on a plane beside it.".into());
        }
        // The side of the axis its plane is on.
        if self.frame.square(f.origin).dot(n) < -1e-6 {
            n = -n;
        }
        let r = part.hi.z + roll.zero;
        let mid = roll.to(DVec3::new(0.0, n.y, n.z)).y;
        let across = DVec3::new(0.0, n.z, -n.y);
        Ok(all.into_iter().map(|l| l.into_iter().map(|p| { let p = self.frame.square(p); DVec3::new(p.x, mid + p.dot(across) / r * roll.r, part.hi.z) }).collect()).collect())
    }

    fn sight(&self, op: &Op, part: &Shape, lathe: bool) -> Result<Sight, String> {
        let cad = self.cad;
        let gone = |what: &str| format!("{what} it was given is gone from the part. Edit it.");
        let near = |a: DVec3, b: DVec3| a.distance(b) < 1e-3 + cad.model_extent() as f64 * 0.05;
        let faces = op.faces.iter().map(|f| crate::scene::find_face(cad, f).ok_or_else(|| gone("A face"))).collect::<Result<Vec<_>, _>>()?;
        let edges = op.edges.iter().map(|e: &EdgeRef| crate::scene::find_edge(cad, e).filter(|x| near(cad.out.edges[*x].edge_ref().mid, e.mid)).ok_or_else(|| gone("An edge"))).collect::<Result<Vec<_>, _>>()?;
        let mut s = Sight { some: !(faces.is_empty() && edges.is_empty() && op.sketches.is_empty()), ..Default::default() };
        s.floors = faces.iter().filter_map(|f| self.floor(*f)).collect();
        s.faces = self.cover(&faces);
        s.bores = self.bores(&faces);
        // A drill is also told by the round edge of a hole.
        if matches!(op.kind, OpKind::Drill | OpKind::ThreadMill | OpKind::HelixBore) {
            for e in &edges {
                let on: Vec<usize> = (0..cad.out.faces.len()).filter(|f| cad.out.faces[*f].edges.contains(e)).collect();
                s.bores.extend(self.bores(&on));
            }
        }
        if !s.some && matches!(op.kind, OpKind::Drill | OpKind::HelixBore) && !lathe {
            s.bores = self.open_bores(part);
        }
        s.spans = faces.iter().filter_map(|f| self.round(*f)).map(|(_, r, lo, hi, _)| (lo, hi, r)).collect();
        let own = |e: &usize| { let e = &cad.out.edges[*e]; if e.fine.len() > e.points.len() { e.fine.clone() } else { e.points.clone() } };
        s.lines = chained(edges.iter().map(own).collect());
        s.lines.iter_mut().for_each(|l| *l = self.laid(l));
        for id in &op.sketches {
            let l = self.drawn(*id, part)?;
            if l.is_empty() {
                return Err(gone("A sketch"));
            }
            s.lines.extend(l);
        }
        if op.kind == OpKind::Swarf {
            s.walls = faces.iter().map(|f| self.tris[*f].clone()).collect();
        }
        if self.frame.roll.is_some() && !faces.is_empty() && s.floors.is_empty() && matches!(op.kind, OpKind::Pocket | OpKind::SlotMill | OpKind::PeelMill | OpKind::Contour | OpKind::Face) {
            return Err("In a rotary axis a floor is a round face about that axis. For other shapes take Area Clearance and a finishing cut.".into());
        }
        let area = |id: &Option<mendy_document::FeatureId>, what: &str| match id {
            None => Ok(None),
            Some(id) => {
                let l: Vec<Vec<DVec2>> = self.drawn(*id, part)?.into_iter().filter(|l| l.len() > 3 && l[0].distance(l[l.len() - 1]) < 1e-3).map(|l| l[..l.len() - 1].iter().map(|p| p.truncate()).collect()).collect();
                let a = Area::of(&l);
                if a.empty() { Err(format!("The sketch of its {what} has no closed shape, seen from above. Edit it.")) } else { Ok(Some(a)) }
            }
        };
        s.contain = area(&op.contain, "Contain Area")?;
        s.avoid = area(&op.avoid, "Avoid Area")?;
        Ok(s)
    }
}

/// One setup to be made: its job, where it is, and operations that lost
/// what they were given.
type Todo = (Job, Frame, Vec<(usize, String)>);

/// All that a setup needs, taken from the model; first those it goes on
/// from, as far as they are not made yet.
fn gather(cad: &Cad, kernel: &Kernel, setup: usize) -> Result<Vec<Todo>, String> {
    if cad.in_assembly() {
        return Err("CAM is for parts: open the part itself.".into());
    }
    let cam = cam(cad).ok_or("Make a setup first.")?.clone();
    let s = cam.setups.get(setup).ok_or("Make a setup first.")?.clone();
    if s.ops.iter().all(|o| o.suppressed) {
        return Err("There is no operation yet: add one from the CAM tab.".into());
    }
    let ready = |i: usize| cad.cam.done.iter().find(|d| d.setup == i && fresh(cad, d));
    let mut from = setup;
    while goes_on(&cam, from) && ready(from - 1).is_none() {
        from -= 1;
    }
    for s in &cam.setups[from..=setup] {
        if s.face.is_some_and(|f| crate::scene::find_face(cad, &f).is_none()) {
            return Err(format!("{}: the face it was given is gone. Edit it.", s.name));
        }
        if s.along.is_some_and(|e| edge_now(cad, &e).is_none()) {
            return Err(format!("{}: the edge for its X is gone. Edit it.", s.name));
        }
    }
    let bodies: Vec<usize> = (0..cad.out.bodies.len()).filter(|b| !cad.out.bodies[*b].surface && !cad.body_hidden(*b)).collect();
    if bodies.is_empty() {
        return Err("There is no solid body to cut.".into());
    }
    let fine = kernel.mesh_fine(&bodies, 0.01).map_err(|e| format!("The part could not be divided into triangles: {e}"))?;
    let points: Vec<DVec3> = fine.iter().flat_map(|t| t.0).collect();
    let mut out = vec![];
    for i in from..=setup {
        let mut t: Todo = one(cad, &cam, i, &fine, &points)?;
        if i == from && goes_on(&cam, i) {
            t.0.before = ready(i - 1).map(|d| Before { left: d.trial.left.clone(), was: d.frame, now: t.1 });
        }
        out.push(t);
    }
    Ok(out)
}

fn one(cad: &Cad, cam: &Cam, setup: usize, fine: &[([DVec3; 3], u64)], points: &[DVec3]) -> Result<Todo, String> {
    let s = cam.setups[setup].clone();
    let (frame, block) = place(cad, cam, setup, points);
    let holds = standing(cam, setup, &(frame, block), || place(cad, cam, 0, points));
    // About an axis it is laid out flat.
    let square: Vec<[DVec3; 3]> = fine.iter().map(|t| t.0.map(|p| frame.square(p))).collect();
    let part = Shape::new(match &frame.roll { Some(r) => round::unrolled(&square, r), None => square });
    let mut seen = Seen::new(cad, &frame);
    // As fine as the part is held against, or walls and outlines do not lie
    // on each other.
    let of: std::collections::HashMap<u64, usize> = cad.out.faces.iter().enumerate().map(|(i, f)| (f.id, i)).collect();
    let mut tris = vec![vec![]; cad.out.faces.len()];
    for (t, id) in fine {
        if let Some(f) = of.get(id) {
            tris[*f].push(t.map(|p| frame.square(p)));
        }
    }
    for (own, t) in seen.tris.iter_mut().zip(tris) {
        if !t.is_empty() {
            *own = t;
        }
    }
    let mut lost = vec![];
    let mut cam = cam.clone();
    let sights = s.ops.iter().enumerate().map(|(i, o)| {
        if o.suppressed {
            return Sight::default();
        }
        seen.sight(o, &part, s.kind == SetupKind::Lathe).unwrap_or_else(|e| {
            lost.push((i, e));
            cam.setups[setup].ops[i].suppressed = true;
            Sight::default()
        })
    }).collect();
    Ok((Job { cam, setup, part, block, sights, holds, before: None, roll: frame.roll, cloud: Default::default() }, frame, lost))
}

/// Make the toolpaths of a setup, once the kernel is free.
pub fn ask(cad: &mut Cad, setup: usize) {
    cad.cam.error = None;
    cad.cam.hide();
    cad.cam.running = None;
    cad.cam.ask = Some(setup);
}

pub fn system(mut cad: ResMut<Cad>, kernel: NonSend<KernelRes>) {
    let c = cad.bypass_change_detection();
    if c.cam.ask.is_none() || c.lent || c.needs_rebuild {
        return;
    }
    start(&mut cad, &kernel.0);
}

/// The kernel is at hand: take what is needed, and set to work.
pub fn start(cad: &mut Cad, kernel: &Kernel) {
    let Some(setup) = cad.cam.ask.take() else { return };
    let todo = match gather(cad, kernel, setup) {
        Ok(g) => g,
        Err(e) => {
            cad.cam.error = Some(e);
            return;
        }
    };
    let (tx, rx) = mpsc::channel();
    let (stop, doing, part) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(if cfg!(target_arch = "wasm32") { "Calculating. The page stands still until it is done." } else { "Generating toolpaths" }.to_string())), Arc::new(AtomicU32::new(0)));
    let (s, d, p) = (stop.clone(), doing.clone(), part.clone());
    let whole = cam(cad).cloned().unwrap_or_default();
    let version = cad.shape_version;
    let work = move || {
        let tell = |what: &str, at: f64| {
            if let Ok(mut d) = d.lock() && *d != what {
                *d = what.into();
            }
            p.store((at as f32).to_bits(), Relaxed);
            s.load(Relaxed)
        };
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| all(todo, whole, version, &tell))).unwrap_or_else(|_| Err("The toolpaths could not be made: something went wrong inside.".into()));
        let _ = tx.send(answer);
        crate::platform::wake();
    };
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(e) = std::thread::Builder::new().name("cam".into()).stack_size(16 << 20).spawn(work) {
        cad.cam.error = Some(format!("No thread for the toolpaths: {e}"));
        return;
    }
    cad.cam.running = Some(Running { setup, stop, doing, part, rx: Mutex::new(rx), #[cfg(target_arch = "wasm32")] later: Mutex::new(Some((3, Box::new(work)))) });
}

/// The setups one after the other, each with what the last one left.
fn all(todo: Vec<Todo>, cam: Cam, version: u64, tell: &(dyn Fn(&str, f64) -> bool + Sync)) -> Answer {
    let many = todo.len() as f64;
    let mut out: Vec<Done> = vec![];
    for (i, (mut job, frame, lost)) in todo.into_iter().enumerate() {
        if let Some(d) = out.last() {
            job.before = Some(Before { left: d.trial.left.clone(), was: d.frame, now: frame });
        }
        let name = if many > 1.0 { format!("{}: ", cam.setups[job.setup].name) } else { String::new() };
        out.push(made(job, frame, cam.clone(), version, lost, &|what, f| tell(&format!("{name}{what}"), (i as f64 + f) / many))?);
    }
    Ok(out)
}

/// The work itself, on its own thread.
fn made(job: Job, frame: Frame, cam: Cam, version: u64, lost: Vec<(usize, String)>, tell: &(dyn Fn(&str, f64) -> bool + Sync)) -> Result<Done, String> {
    let ops = &job.cam.setups[job.setup].ops;
    let many = ops.len().max(1) as f64;
    let mut failed = lost;
    let (mut paths, mut idle) = (vec![], vec![]);
    for (i, r) in plan(&job, &|i, f| tell(&format!("Generating {}", ops[i].name), (i as f64 + f) / many * 0.8)) {
        match r {
            Ok(p) => paths.push(p),
            Err(e) if e == "Stopped." => return Err(e),
            Err(e) if e == mendy_cam::NOTHING => idle.push((i, mendy_cam::NOTHING)),
            Err(e) if e == mendy_cam::GONE => idle.push((i, mendy_cam::GONE)),
            Err(e) => failed.push((i, e)),
        }
    }
    failed.sort_by_key(|f| f.0);
    let fine = if cfg!(target_arch = "wasm32") { 60_000 } else { 160_000 };
    let trial = check::run(&job, &mut paths, fine, &|f| tell("Trying them out", 0.8 + 0.2 * f)).ok_or("Stopped.")?;
    let over = trial.left.over(&job.part);
    let tops = match &trial.left {
        Left::Mill { z, bottom, .. } => z.iter().zip(&over).map(|(z, o)| if z.is_finite() { z.max(*bottom) - o } else { 0.0 }).collect(),
        Left::Bar { out, .. } => out.iter().zip(&over).map(|(r, o)| r - o).collect(),
    };
    Ok(Done { measured: Default::default(), setup: job.setup, cam, version, frame, job, paths, failed, idle, trial, tops })
}

/// Each frame: results that came, what was clicked, the simulation.
pub fn frame(ctx: &bevy_egui::egui::Context, cad: &mut Cad) {
    poll(cad);
    if cad.cam.edit.is_some() {
        if cad.pm.is_some() || cad.sketch.is_some() || cad.in_assembly() || cad.home || cad.in_drawing {
            cad.cam.edit = None;
        } else {
            if !cad.selection.is_empty() {
                take_picks(cad);
            }
            // Enter in a field only ends the typing.
            use bevy_egui::egui::{Id, Key};
            let typing = Id::new("cam_typing");
            let was = ctx.data(|d| d.get_temp::<bool>(typing)).unwrap_or(false);
            let now = ctx.text_edit_focused();
            ctx.data_mut(|d| d.insert_temp(typing, now));
            if !was && !now {
                let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                if enter {
                    accept(cad);
                } else if esc {
                    cad.cam.edit = None;
                }
            }
        }
    }
    if cad.cam.showing() && !active(cad) {
        cad.cam.hide();
    }
    if cad.cam.play && cad.cam.showing() {
        go_on(cad, ctx.input(|i| i.stable_dt).min(0.2) as f64);
        ctx.request_repaint();
    }
    stock_now(cad);
}

/// The simulation, so many seconds further.
fn go_on(cad: &mut Cad, seconds: f64) {
    let Some(d) = cad.cam.result().cloned() else { return };
    let c = &mut cad.cam;
    let rapid = d.cam.machine.rapid.max(1.0);
    c.rest += seconds / 60.0 * c.speed.max(0.1);
    let from = c.at;
    c.part = 0.0;
    while c.at < d.trial.bits.len() {
        let b = &d.trial.bits[c.at];
        let time = check::long(&d.job.roll, b) / if b.feed > 0.0 { b.feed } else { rapid };
        if time > c.rest {
            // It is on its way there.
            c.part = c.rest / time;
            break;
        }
        c.rest -= time;
        c.at += 1;
    }
    if c.at >= d.trial.bits.len() {
        c.play = false;
        c.rest = 0.0;
    }
    if c.at != from || !c.play || matches!(d.trial.left, Left::Bar { .. }) {
        c.version += 1;
    }
}

/// The stock at the place the simulation is at.
pub fn stock_now(cad: &mut Cad) {
    if !cad.cam.showing() {
        cad.cam.now = None;
        return;
    }
    let Some(d) = cad.cam.result().cloned() else { return };
    let c = &mut cad.cam;
    c.at = c.at.min(d.trial.bits.len());
    if c.at == d.trial.bits.len() {
        c.part = 0.0;
    }
    if c.now.as_ref().is_some_and(|n| (n.0, n.1, n.2) == (d.setup, c.at, c.part)) {
        return;
    }
    let (mut from, mut left) = match c.now.take().filter(|n| n.0 == d.setup && (n.1, n.2) <= (c.at, c.part)) {
        Some((_, at, _, l)) => (at, l),
        None => (usize::MAX, d.trial.left.clone()),
    };
    if c.at == d.trial.bits.len() {
        c.now = Some((d.setup, c.at, 0.0, d.trial.left.clone()));
        return;
    }
    let mark = d.trial.marks.iter().rev().find(|m| m.0 <= c.at);
    if let Some((k, l)) = mark && (from == usize::MAX || *k > from) {
        (from, left) = (*k, l.clone());
    }
    check::advance(&d.job, &d.paths, &d.trial.bits, &mut left, from, c.at);
    if c.part > 0.0 {
        check::begin(&d.job, &d.paths, &d.trial.bits[c.at], &mut left, c.part);
    }
    c.now = Some((d.setup, c.at, c.part, left));
}

/// Take what has been made, once it is there.
fn poll(cad: &mut Cad) {
    let Some(j) = &cad.cam.running else { return };
    #[cfg(target_arch = "wasm32")]
    {
        crate::platform::wake();
        let ready = j.later.lock().ok().and_then(|mut l| {
            let left = l.as_mut()?;
            left.0 -= 1;
            if left.0 == 0 { l.take() } else { None }
        });
        if let Some((_, work)) = ready {
            work();
        }
    }
    let got = match j.rx.lock().map(|r| r.try_recv()) {
        Ok(Ok(r)) => r,
        Ok(Err(mpsc::TryRecvError::Empty)) => return,
        _ => Err("The toolpaths stopped unexpectedly.".into()),
    };
    let setup = cad.cam.running.take().map_or(0, |j| j.setup);
    match got {
        Ok(l) => {
            let made: Vec<usize> = l.iter().map(|d| d.setup).collect();
            cad.cam.done.retain(|d| !made.contains(&d.setup));
            cad.cam.done.extend(l.into_iter().map(Arc::new));
            let Some(d) = cad.cam.done.iter().find(|d| d.setup == setup).cloned() else { return };
            cad.set_status(match (d.failed.len(), d.trial.problems.iter().filter(|p| p.bad).count()) {
                (0, 0) => format!("Toolpaths are ready: {}.", clock(d.minutes())),
                (0, n) => format!("{n} problem(s) in the toolpaths: see the CAM tree."),
                (n, _) => format!("{n} operation(s) could not be made: see the CAM tree."),
            });
            cad.cam.open = setup;
            cad.cam.lines = true;
            cad.cam.now = None;
            cad.cam.version += 1;
        }
        Err(e) if e == "Stopped." => {}
        Err(e) => cad.cam.error = Some(e),
    }
}

/// 1 h 05 min, 3 min 20 s.
pub fn clock(minutes: f64) -> String {
    let s = (minutes * 60.0).round() as u64;
    if s >= 3600 { format!("{} h {:02} min", s / 3600, s / 60 % 60) } else if s >= 60 { format!("{} min {:02} s", s / 60, s % 60) } else { format!("{s} s") }
}

/// The programs of the open setup, or in words why there are none.
pub fn programs(cad: &Cad) -> Result<Vec<post::Program>, String> {
    programs_of(cad, cad.cam.result().ok_or("Generate the toolpaths first.")?)
}

/// Those of any setup, from its toolpaths.
pub fn programs_of(cad: &Cad, d: &Done) -> Result<Vec<post::Program>, String> {
    if !fresh(cad, d) {
        return Err("The part or its operations have changed: generate the toolpaths again.".into());
    }
    if let Some((i, e)) = d.failed.first() {
        return Err(format!("{}: {e} Mend it, or suppress it.", d.cam.setups[d.setup].ops[*i].name));
    }
    if let Some(p) = d.trial.problems.iter().find(|p| p.bad) {
        return Err(format!("{}: {} No program is written for that.", d.paths[p.path].name, p.text));
    }
    // A table that turns: how it gets from the first setup to this one.
    let tilt = match d.cam.setups[0].kind {
        SetupKind::Mill if d.setup > 0 && d.cam.setups[d.setup].kind == SetupKind::Mill && ![0, d.setup].iter().any(|i| d.cam.setups[*i].round) => {
            let t = post::turned(axes_now(cad, &d.cam.setups[0]), axes_now(cad, &d.cam.setups[d.setup]), d.cam.machine.rotary);
            // (What one axis cannot do is clamped anew by hand.)
            if d.cam.machine.rotary.round() { t.unwrap_or(None) } else { t? }
        }
        _ => None,
    };
    post::write(&d.job, &d.paths, &plain(&format!("{} {}", cad.doc.name, d.cam.setups[d.setup].name)), tilt)
}

/// A name for a file that every control can read.
fn plain(n: &str) -> String {
    let s: String = n.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    s.split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_")
}

/// Post Process: write them to files.
pub fn save(cad: &mut Cad) {
    let p = match programs(cad) {
        Ok(p) => p,
        Err(e) => {
            cad.cam.error = Some(e);
            return;
        }
    };
    cad.cam.error = None;
    let ext = cam(cad).map_or("nc", |c| c.machine.post.ext());
    let d = cad.cam.result().unwrap();
    let name = plain(&format!("{} {}", cad.doc.name, d.cam.setups[d.setup].name));
    #[cfg(target_arch = "wasm32")]
    {
        for x in &p {
            crate::platform::download(&format!("{name}{}.{ext}", x.tail), x.text.as_bytes());
        }
        cad.set_status(format!("{} program(s) written. {NOTE}", p.len()));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(to) = crate::platform::save_path("G-code", ext, &name) else { return };
        match write_all(&to, &p) {
            Ok(l) => cad.set_status(format!("Saved {} {NOTE}", l.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "))),
            Err(e) => cad.cam.error = Some(e),
        }
    }
    cad.cam.reading = p.into_iter().next().map(|x| (format!("{name}{}.{ext}", x.tail), x.text));
}

/// One file, or one for each tool with its number behind the name.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_all(to: &std::path::Path, p: &[post::Program]) -> Result<Vec<std::path::PathBuf>, String> {
    let (stem, ext) = (to.file_stem().map_or("Program".into(), |s| s.to_string_lossy().into_owned()), to.extension().map_or("nc".into(), |s| s.to_string_lossy().into_owned()));
    p.iter().map(|x| {
        let f = to.with_file_name(format!("{stem}{}.{ext}", x.tail));
        crate::platform::write_atomic(&f, x.text.as_bytes()).map(|()| f).map_err(|e| format!("Could not save: {e}"))
    }).collect()
}

/// Operations one would usually make of this part, for a setup that has
/// none: what is cleared, finished and drilled.
pub fn propose(cad: &Cad, c: &mut Cam, setup: usize) -> Vec<Op> {
    let s = c.setups[setup].clone();
    let mut out: Vec<Op> = vec![];
    let add = |c: &mut Cam, out: &mut Vec<Op>, k: OpKind, with: &dyn Fn(&mut Op)| {
        let mut o = suited(c, setup, k);
        o.name = (1..).map(|n| format!("{}{n}", k.name())).find(|n| !out.iter().any(|o| o.name == *n)).unwrap();
        with(&mut o);
        out.push(o);
    };
    if s.kind == SetupKind::Lathe {
        for k in [OpKind::TurnFace, OpKind::TurnRough, OpKind::TurnFinish] {
            add(c, &mut out, k, &|_| {});
        }
        return out;
    }
    let (frame, block) = frame_of(cad, c, setup);
    let seen = Seen::new(cad, &frame);
    if let Some(r) = &frame.roll {
        let thick = (r.r * 0.4).clamp(3.0, 12.0).floor();
        let own = |c: &mut Cam, k: ToolKind, d: f64| c.tools.iter().find(|t| t.kind == k && (t.diameter - d).abs() < 0.02).map(|t| t.number).unwrap_or_else(|| c.add_tool(k, d));
        let (mill, ball) = (own(c, ToolKind::EndMill, thick), own(c, ToolKind::BallEnd, (thick / 2.0).max(2.0)));
        for (k, t) in [(OpKind::Rough, mill), (OpKind::Parallel, ball)] {
            let c2 = c.clone();
            add(c, &mut out, k, &|o| {
                o.tool = t;
                if let Some(t) = c2.tool(t) { o.suit(t, c2.stuff) }
                // All round, step by step along the axis.
                if k == OpKind::Parallel { o.angle = 90.0 }
            });
        }
        let faces: Vec<usize> = (0..cad.out.faces.len()).collect();
        let mut had: Vec<f64> = vec![];
        for b in seen.bores(&faces) {
            if !had.iter().any(|r| (r - b.r).abs() < 0.01) && b.r <= 10.0 {
                had.push(b.r);
                let t = own(c, ToolKind::Drill, b.r * 2.0);
                let c2 = c.clone();
                add(c, &mut out, OpKind::Drill, &|o| {
                    o.tool = t;
                    if let Some(t) = c2.tool(t) { o.suit(t, c2.stuff) }
                });
            }
        }
        return out;
    }
    let part = Shape::new(seen.tris.concat());
    let f = &cad.out.faces;
    let (top, low) = (part.hi.z, part.lo.z);
    let deep = top - low;
    let size = (part.hi - part.lo).truncate().max_element();
    // As thick as the size of the part wants it, and not much longer than it
    // is thick: thin ones bend.
    const SIZES: [f64; 10] = [2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0];
    let least = |d: f64, most: f64| SIZES.iter().copied().find(|s| *s >= d - 1e-6).unwrap_or(20.0).min(most);
    let own = |c: &mut Cam, kind: ToolKind, d: f64, long: f64| -> u32 {
        if let Some(t) = c.tools.iter().find(|t| t.kind == kind && (t.diameter - d).abs() < 0.02 && t.length >= long) {
            return t.number;
        }
        let n = c.add_tool(kind, d);
        if let Some(t) = c.tools.iter_mut().find(|t| t.number == n && t.length < long) {
            t.length = long.ceil();
        }
        n
    };
    let with = |c: &Cam, o: &mut Op, n: u32| {
        o.tool = n;
        if let Some(t) = c.tool(n) { o.suit(t, c.stuff) }
    };
    // No deeper than the jaws let it, and not again what a setup before did.
    let jaws = standing(c, setup, &(frame, block), || frame_of(cad, c, 0)).iter().filter(|h| s.holds.get(h.of).is_some_and(|h| h.kind == HoldKind::Vise)).map(|h| h.hi + s.apart).fold(f64::MIN, f64::max);
    let outlined = (1..=setup).rev().take_while(|i| goes_on(c, *i)).any(|i| c.setups[i - 1].ops.iter().any(|o| o.kind == OpKind::Contour && !o.suppressed && o.side == mendy_document::cam::Side::Outside && o.faces.is_empty() && o.edges.is_empty() && o.sketches.is_empty()));
    let thick = least((deep / 5.0).max(size / 20.0).max(6.0), 20.0);
    let mill = own(c, ToolKind::EndMill, thick, block.hi.z - low + 3.0);
    let flat: Vec<(usize, Area, f64)> = (0..f.len()).filter_map(|i| seen.floor(i).map(|(a, z)| (i, a, z))).collect();
    if block.hi.z - top > 0.01 && flat.iter().any(|x| (x.2 - top).abs() < 1e-3) {
        let t = c.tools.iter().find(|t| t.kind == ToolKind::FaceMill).map_or(mill, |t| t.number);
        let c2 = c.clone();
        add(c, &mut out, OpKind::Face, &|o| with(&c2, o, t));
    }
    // Most of it, down to the floors; a skin at the bottom holds the part.
    let skin = 0.3f64.min(deep * 0.1);
    let bite = c.stuff.bite();
    let clear = |c: &mut Cam, out: &mut Vec<Op>, n: u32, d: f64, rest: f64| {
        let c2 = c.clone();
        add(c, out, OpKind::Rough, &|o| {
            with(&c2, o, n);
            o.pattern = mendy_document::cam::Pattern::Adaptive;
            (o.step_over, o.step_down) = (0.2, (d * bite * 1.5 * 20.0).round() / 20.0);
            (o.leave_floor, o.depth, o.rest) = (0.0, Some((deep - skin).min((top - jaws).max(0.1))), rest);
        });
    };
    clear(c, &mut out, mill, thick, 0.0);
    let thin = least(deep / 8.0, thick).max(3.0);
    if thin < thick * 0.75 {
        let n = own(c, ToolKind::EndMill, thin, block.hi.z - low + 3.0);
        // (It goes only where the thick one left something.)
        clear(c, &mut out, n, thin, 0.0);
    }
    // The walls about floors and openings, with the thickest that gets in.
    let bores = seen.open_bores(&part);
    let drilled = |a: &Area| a.bounds().is_some_and(|(lo, hi)| bores.iter().any(|b| b.r <= 6.6 && b.at.distance((lo + hi) / 2.0) < 0.1 && (hi - lo).max_element() < 2.0 * b.r + 0.2));
    let fits = |a: &Area, z: f64| SIZES.iter().rev().copied().find(|d| *d <= thick && *d >= (block.hi.z - z) / 8.0 && {
        let walls = part.above(z + 1e-3).grow(d / 2.0 - 0.01).rim();
        a.grow(-d / 2.0 - 0.05).loops().flatten().any(|p| !walls.has(p))
    });
    let mut d = thick;
    let (mut faces, mut edges) = (vec![], vec![]);
    for (i, a, z) in flat.iter().filter(|x| x.2 < top - 1e-3) {
        // (With a wall about it: at least a part of its rim.)
        let walled = !part.above(z + 0.05).and(&a.grow(0.05)).empty();
        if walled && !drilled(&a.filled()) && let Some(s) = fits(a, *z) {
            d = d.min(s);
            faces.push(f[*i].face_ref());
        }
    }
    let base = part.above(low);
    for l in base.filled().minus(&base).0 {
        let a = Area(vec![l]).filled();
        let through = a.loops().next().is_some_and(|l| l.iter().all(|p| part.top(*p + (a.bounds().map_or(*p, |b| (b.0 + b.1) / 2.0) - *p).normalize_or_zero() * 0.05).is_none()));
        if drilled(&a) || !through { continue }
        let Some(s) = fits(&a, low) else { continue };
        d = d.min(s);
        let rim = a.rim();
        edges.extend(cad.out.edges.iter().filter(|e| !e.points.is_empty() && e.points.iter().all(|p| { let q = frame.to(*p); (q.z - low).abs() < 1e-3 && rim.nearest(q.truncate(), 0.1).is_some() })).map(|e| e.edge_ref()));
    }
    if !faces.is_empty() || !edges.is_empty() {
        let n = own(c, ToolKind::EndMill, d, block.hi.z - low + 3.0);
        let c2 = c.clone();
        add(c, &mut out, OpKind::Contour, &|o| {
            with(&c2, o, n);
            o.side = mendy_document::cam::Side::Inside;
            (o.faces, o.edges) = (faces.clone(), edges.clone());
        });
    }
    // Neither flat nor upright, and to be seen from above.
    let leans: Vec<usize> = (0..f.len()).filter(|i| {
        let hole = f[*i].cone && f[*i].radius.is_some_and(|r| r < 7.0);
        let (mut some, mut all) = (0.0, 0.0);
        for t in &seen.tris[*i] {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            all += n.length();
            if n.z > 0.02 * n.length() && n.z < 0.9998 * n.length() { some += n.length() }
        }
        !hole && some > 0.02 * all
    }).collect();
    if !leans.is_empty() {
        let bottom = leans.iter().flat_map(|i| &seen.tris[*i]).flatten().map(|p| p.z).fold(top, f64::min);
        let d = least(((top - bottom) / 8.0).max(size / 40.0).max(3.0), 12.0);
        let n = own(c, ToolKind::BallEnd, d, top - bottom + 3.0);
        let c2 = c.clone();
        add(c, &mut out, OpKind::Scallop, &|o| {
            with(&c2, o, n);
            o.faces = leans.iter().map(|i| f[*i].face_ref()).collect();
        });
    }
    // Holes a drill makes, thickest first.
    let mut holes: Vec<f64> = vec![];
    for b in &bores {
        if b.r <= 6.6 && !holes.iter().any(|h| (h - 2.0 * b.r).abs() < 0.02) {
            holes.push((2000.0 * b.r).round() / 1000.0);
        }
    }
    holes.sort_by(|a, b| b.total_cmp(a));
    if !holes.is_empty() {
        let start = bores.iter().filter(|b| b.r <= 6.6).map(|b| b.top).fold(top, f64::min);
        let n = own(c, ToolKind::SpotDrill, 6.0, block.hi.z - start + 8.0);
        add(c, &mut out, OpKind::Drill, &|o| (o.tool, o.name) = (n, "Center Drill1".into()));
    }
    for d in holes {
        let n = own(c, ToolKind::Drill, d, block.hi.z - low + 5.0);
        if let Some(t) = c.tools.iter_mut().find(|t| t.number == n) {
            t.flute = t.flute.max(t.length - 5.0);
        }
        add(c, &mut out, OpKind::Drill, &|o| (o.tool, o.peck) = (n, d));
    }
    // Last, what holds it: the outline, with tabs.
    let c2 = c.clone();
    if !outlined {
        add(c, &mut out, OpKind::Contour, &|o| {
            with(&c2, o, mill);
            // (In a vise it is not cut out, but down to the jaws.)
            if jaws > low { o.depth = Some((top - jaws).max(0.1)) } else { o.tabs = 4 }
        });
    }
    out
}

/// Generate Operation Plan: the usual operations, all in one step to undo.
pub fn plan_usual(cad: &mut Cad) {
    let mut c = cam_or_new(cad);
    if c.setups.is_empty() {
        let i = c.new_setup(SetupKind::Mill);
        c.setups[i].up = lies(cad);
    }
    let i = cad.cam.open.min(c.setups.len() - 1);
    cad.cam.open = i;
    let ops = propose(cad, &mut c, i);
    c.setups[i].ops.extend(ops);
    change(cad, |x| *x = c);
}
