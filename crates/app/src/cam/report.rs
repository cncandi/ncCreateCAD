//! The job report: for each setup how the stock lies and is held, where its
//! zero is, and what each program does with which tool. A sheet to be printed
//! and taken to the machine.

use super::{Done, NOTE, axes_now, cam, frame_of, fresh, plain, programs_of, standing};
use crate::state::Cad;
use crate::units::len;
use glam::{DMat3, DVec2, DVec3};
use mendy_cam::check::Left;
use mendy_cam::hold::Solid;
use mendy_cam::path::For;
use mendy_cam::{Block, Frame};
use mendy_document::cam::{Cam, Coolant, HoldKind, Setup, SetupKind};
use mendy_document::plot::{self, Dash, Image, Page, Prim, Rgb, text_width};

/// A4, upright; mm.
const SIZE: DVec2 = DVec2::new(210.0, 297.0);
const EDGE: f64 = 12.0;
const WIDE: f64 = SIZE.x - 2.0 * EDGE;

const INK: Rgb = [25, 30, 38];
const GRAY: Rgb = [105, 112, 122];
const BLUE: Rgb = [20, 70, 135];
const RED: Rgb = [190, 25, 25];

/// The side of the part that looks to the spindle, as the views are called.
pub fn side(cad: &Cad, s: &Setup) -> &'static str {
    if s.kind == SetupKind::Lathe {
        return "Turning";
    }
    if s.round {
        return "All round";
    }
    let z = axes_now(cad, s).z_axis;
    [("Right", DVec3::X), ("Left", -DVec3::X), ("Top", DVec3::Y), ("Bottom", -DVec3::Y), ("Front", DVec3::Z), ("Back", -DVec3::Z)].into_iter().find(|(_, d)| z.dot(*d) > 0.99999).map_or("Slanted side", |x| x.0)
}

// ---------------------------------------------------------------------
// The pictures
// ---------------------------------------------------------------------

/// A picture of the setup, in its own space: to the right, up, to the viewer.
struct Shot {
    ax: DMat3,
    mid: DVec2,
    /// Pixels in a mm.
    k: f64,
    w: usize,
    h: usize,
    near: Vec<f32>,
    px: Vec<[f32; 3]>,
}

/// Each pixel of the sheet is so many across here.
const FINE: usize = 2;

impl Shot {
    /// All of `see` fits into `w` x `h`, with a margin for what is written.
    fn new(ax: DMat3, see: &[DVec3], w: usize, h: usize) -> Shot {
        let (w, h) = (w * FINE, h * FINE);
        let turn = ax.transpose();
        let (lo, hi) = see.iter().map(|p| (turn * *p).truncate()).fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(p), b.max(p)));
        let size = (hi - lo).max(DVec2::splat(1e-3));
        let k = (w as f64 * 0.84 / size.x).min(h as f64 * 0.72 / size.y);
        Shot { ax, mid: (lo + hi) / 2.0, k, w, h, near: vec![f32::MIN; w * h], px: vec![[1.0; 3]; w * h] }
    }

    /// Pixels from the upper left, and how near it is. (A little below the
    /// middle: its title is at the top.)
    fn to(&self, p: DVec3) -> DVec3 {
        let q = self.ax.transpose() * p;
        DVec3::new((q.x - self.mid.x) * self.k + self.w as f64 / 2.0, self.h as f64 * 0.55 - (q.y - self.mid.y) * self.k, q.z)
    }

    fn dot(&mut self, i: usize, z: f32, c: [f32; 3], full: f32) {
        if z < self.near[i] {
            return;
        }
        if full >= 1.0 {
            self.near[i] = z;
        }
        for (a, b) in self.px[i].iter_mut().zip(c) {
            *a += (b - *a) * full;
        }
    }

    /// `full`: 1 is solid; less, and what is behind it shows.
    fn tri(&mut self, t: &[DVec3; 3], c: [f32; 3], full: f32) {
        let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        let face = n.dot(self.ax.z_axis);
        if full < 1.0 && face <= 1e-6 {
            return;
        }
        // Light from over the left shoulder; both sides are seen.
        let sun = (self.ax * DVec3::new(-0.35, 0.65, 0.68)).normalize();
        let n = if face < 0.0 { -n } else { n };
        let light = (0.52 + 0.5 * n.dot(sun).max(0.0)) as f32;
        let c = if full < 1.0 { c } else { c.map(|x| (x * light).min(1.0)) };
        let [a, b, d] = t.map(|p| self.to(p));
        let area = (b - a).truncate().perp_dot((d - a).truncate());
        if area.abs() < 1e-9 {
            return;
        }
        let (lo, hi) = (a.min(b).min(d), a.max(b).max(d));
        let r = |v: f64, m: usize| v.clamp(0.0, m as f64) as usize;
        for y in r(lo.y.floor(), self.h)..r(hi.y.ceil(), self.h) {
            for x in r(lo.x.floor(), self.w)..r(hi.x.ceil(), self.w) {
                let q = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                let u = (d - b).truncate().perp_dot(q - b.truncate()) / area;
                let v = (a - d).truncate().perp_dot(q - d.truncate()) / area;
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                    self.dot(y * self.w + x, (a.z * u + b.z * v + d.z * (1.0 - u - v)) as f32, c, full);
                }
            }
        }
    }

    /// `wide` in pixels of the sheet; it lies a little before what it is on.
    fn line(&mut self, a: DVec3, b: DVec3, c: [f32; 3], wide: f64, dash: f64) {
        let (p, q) = (self.to(a), self.to(b));
        let long = p.truncate().distance(q.truncate());
        let r = wide * FINE as f64 / 2.0;
        let before = 2.5 / self.k;
        let steps = (long * 2.0).ceil().max(1.0) as usize;
        for i in 0..=steps {
            let at = p.lerp(q, i as f64 / steps as f64);
            if dash > 0.0 && (long * i as f64 / steps as f64 / (dash * FINE as f64)) as usize % 2 == 1 {
                continue;
            }
            for y in (at.y - r).floor() as i64..=(at.y + r).floor() as i64 {
                for x in (at.x - r).floor() as i64..=(at.x + r).floor() as i64 {
                    if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
                        self.dot(y as usize * self.w + x as usize, (at.z + before) as f32, c, 1.0);
                    }
                }
            }
        }
    }

    fn picture(&self, at: DVec2, size: DVec2) -> Image {
        let (w, h) = (self.w / FINE, self.h / FINE);
        let rgb = (0..w * h).flat_map(|i| {
            let mut s = [0f32; 3];
            for y in 0..FINE {
                for x in 0..FINE {
                    let c = self.px[((i / w) * FINE + y) * self.w + (i % w) * FINE + x];
                    (0..3).for_each(|k| s[k] += c[k]);
                }
            }
            s.map(|x| (x / (FINE * FINE) as f32 * 255.0).round() as u8)
        }).collect();
        Image { at, size, px: [w, h], rgb }
    }
}

/// The setup, ready to be drawn.
struct Scene {
    model: Vec<[DVec3; 3]>,
    edges: Vec<Vec<DVec3>>,
    holds: Vec<Solid>,
    block: Block,
    /// A bar that lies along X: its radius, and how far its axis is below zero.
    bar: Option<(f64, f64)>,
    /// The stock where it is no whole block any more, before and after.
    begun: Option<Vec<[DVec3; 3]>>,
    after: Option<Vec<[DVec3; 3]>>,
}

fn skin(l: &Left, roll: &Option<mendy_cam::round::Roll>) -> Vec<[DVec3; 3]> {
    let s = l.skin(None);
    let p: Vec<DVec3> = s.points.iter().map(|p| roll.map_or(*p, |r| r.back(*p) - DVec3::Z * r.zero)).collect();
    s.tris.iter().map(|t| t.map(|i| p[i as usize])).collect()
}

fn round(b: &Block) -> Option<Vec<DVec2>> {
    b.bar.map(|(c, r)| (0..48).map(|i| c + DVec2::from_angle(i as f64 / 48.0 * std::f64::consts::TAU) * r).collect())
}

/// The block as a piece like those that hold it.
fn solid(b: &Block) -> Solid {
    let ring = round(b).unwrap_or_else(|| vec![b.lo.truncate(), DVec2::new(b.hi.x, b.lo.y), b.hi.truncate(), DVec2::new(b.lo.x, b.hi.y)]);
    Solid { ring, lo: b.lo.z, hi: b.hi.z, low: 1.0, of: 0, name: String::new() }
}

/// The edges of an upright piece: its two outlines, and lines between where
/// it has corners.
fn frame_lines(s: &Solid) -> Vec<[DVec3; 2]> {
    let k = s.ring.len();
    (0..k).flat_map(|i| {
        let (a, b) = (s.ring[i], s.ring[(i + 1) % k]);
        let mut l = vec![[a.extend(s.hi), b.extend(s.hi)]];
        if s.low == 1.0 {
            l.push([a.extend(s.lo), b.extend(s.lo)]);
            if k < 9 {
                l.push([a.extend(s.lo), a.extend(s.hi)]);
            }
        }
        l
    }).collect()
}

impl Scene {
    fn new(cad: &Cad, f: &Frame, block: Block, holds: Vec<Solid>, d: Option<&Done>) -> Scene {
        let m = &cad.out.mesh;
        // (One in a rotary axis is drawn as it lies there.)
        let to = |p: DVec3| f.square(p) - DVec3::Z * f.roll.map_or(0.0, |r| r.zero);
        let at = |i: u32| { let [x, y, z] = m.positions[i as usize]; to(DVec3::new(x as f64, y as f64, z as f64)) };
        let seen = |i: usize| cad.out.faces.get(i).is_none_or(|x| !cad.body_hidden(x.solid));
        let model = m.indices.chunks_exact(3).zip(&m.tri_face).filter(|(_, i)| seen(**i)).map(|(t, _)| [at(t[0]), at(t[1]), at(t[2])]).collect();
        let edges = cad.out.edges.iter().filter(|e| !cad.body_hidden(e.solid)).map(|e| e.points.iter().map(|p| to(*p)).collect()).collect();
        let begun = d.filter(|d| d.job.before.is_some()).map(|d| skin(&Left::new(&d.job, 60_000), &f.roll));
        let after = d.map(|d| skin(&d.trial.left, &f.roll));
        Scene { model, edges, holds, block, bar: f.roll.map(|r| (block.hi.z + r.zero, r.zero)), begun, after }
    }

    /// The outlines of the stock, and its skin.
    fn own(&self) -> (Vec<[DVec3; 2]>, Vec<[DVec3; 3]>) {
        let Some((r, zero)) = self.bar else {
            let s = solid(&self.block);
            return (frame_lines(&s), s.skin());
        };
        let (x0, x1) = (self.block.lo.x, self.block.hi.x);
        let at = |i: usize, x: f64| { let a = i as f64 / 48.0 * std::f64::consts::TAU; DVec3::new(x, r * a.sin(), r * a.cos() - zero) };
        let mid = |x: f64| DVec3::new(x, 0.0, -zero);
        let l = (0..48).flat_map(|i| [[at(i, x0), at(i + 1, x0)], [at(i, x1), at(i + 1, x1)]]).chain([[at(0, x0), at(0, x1)], [at(24, x0), at(24, x1)]]).collect();
        let t = (0..48).flat_map(|i| [[at(i, x0), at(i, x1), at(i + 1, x1)], [at(i, x0), at(i + 1, x1), at(i + 1, x0)], [mid(x1), at(i + 1, x1), at(i, x1)], [mid(x0), at(i, x0), at(i + 1, x0)]]).collect();
        (l, t)
    }

    fn all(&self) -> Vec<DVec3> {
        let mut l: Vec<DVec3> = self.own().0.concat();
        l.extend(self.holds.iter().flat_map(|h| frame_lines(h).concat()));
        l.push(DVec3::ZERO);
        l
    }

    fn draw(&self, ax: DMat3, w: usize, h: usize, after: bool) -> Shot {
        let mut s = Shot::new(ax, &self.all(), w, h);
        let dark = [0.12, 0.16, 0.24];
        if let Some(l) = self.after.as_ref().filter(|_| after) {
            l.iter().for_each(|t| s.tri(t, [0.86, 0.78, 0.62], 1.0));
        } else {
            self.model.iter().for_each(|t| s.tri(t, [0.40, 0.66, 1.0], 1.0));
            for e in &self.edges {
                e.windows(2).for_each(|p| s.line(p[0], p[1], dark, 1.2, 0.0));
            }
        }
        for h in &self.holds {
            h.skin().iter().for_each(|t| s.tri(t, [0.72, 0.74, 0.77], 1.0));
            frame_lines(h).iter().for_each(|l| s.line(l[0], l[1], [0.30, 0.32, 0.36], 1.0, 0.0));
        }
        if !after {
            // The stock is seen through.
            let brown = [0.72, 0.50, 0.22];
            let (own, skin) = self.own();
            let l = self.begun.clone().unwrap_or(skin);
            l.iter().for_each(|t| s.tri(t, [0.93, 0.76, 0.46], 0.20));
            own.iter().for_each(|l| s.line(l[0], l[1], brown, 1.4, if self.begun.is_some() { 5.0 } else { 0.0 }));
        }
        s
    }
}

// ---------------------------------------------------------------------
// The sheets
// ---------------------------------------------------------------------

struct Sheet {
    pages: Vec<(Page, Vec<Image>)>,
    /// From the top of the page.
    y: f64,
    /// Said again at the top of the pages that follow.
    title: String,
}

impl Sheet {
    fn put(&mut self, p: Prim) {
        self.pages.last_mut().unwrap().0.prims.push(p);
    }

    fn fill(&mut self, x: f64, y: f64, w: f64, h: f64, color: Rgb) {
        let (a, b) = (DVec2::new(x, SIZE.y - y - h), DVec2::new(x + w, SIZE.y - y));
        self.put(Prim::Fill { polys: vec![vec![a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)]], color });
    }

    fn line(&mut self, pts: Vec<DVec2>, width: f64, color: Rgb) {
        self.put(Prim::Line { pts: pts.into_iter().map(|p| DVec2::new(p.x, SIZE.y - p.y)).collect(), width, dash: Dash::Solid, color });
    }

    fn frame(&mut self, x: f64, y: f64, w: f64, h: f64, color: Rgb) {
        let p = |a, b| DVec2::new(a, b);
        self.line(vec![p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h), p(x, y)], 0.2, color);
    }

    /// `y` is its foot; `align` 0 left, 1 right.
    fn text(&mut self, x: f64, y: f64, height: f64, text: &str, align: f64, color: Rgb, thick: bool) {
        let at = DVec2::new(x, SIZE.y - y);
        if thick {
            for mut pts in plot::text_polys(at, height, text, 0.0, align) {
                pts.extend(pts.first().copied());
                self.put(Prim::Line { pts, width: height * 0.09, dash: Dash::Solid, color });
            }
        }
        self.put(Prim::Text { at, height, text: text.into(), angle: 0.0, align, color });
    }

    /// Lines that are no wider than that; how far down they went.
    fn wrapped(&mut self, x: f64, y: f64, w: f64, height: f64, text: &str, color: Rgb) -> f64 {
        let l = wrap(text, height, w);
        for (i, t) in l.iter().enumerate() {
            self.text(x, y + height + i as f64 * height * 1.75, height, t, 0.0, color, false);
        }
        l.len() as f64 * height * 1.75
    }

    /// Another page, if so much does not fit on this one.
    fn room(&mut self, h: f64) {
        if self.y + h <= SIZE.y - 16.0 {
            return;
        }
        self.pages.push((Page { size: SIZE, prims: vec![] }, vec![]));
        self.y = EDGE;
        let t = format!("{} (continued)", self.title);
        self.text(EDGE, self.y + 3.0, 2.6, &t, 0.0, GRAY, false);
        self.y += 8.0;
    }

    fn head(&mut self, text: &str) {
        self.room(20.0);
        let y = self.y;
        self.text(EDGE, y + 3.4, 3.0, text, 0.0, BLUE, true);
        self.line(vec![DVec2::new(EDGE, y + 5.4), DVec2::new(EDGE + WIDE, y + 5.4)], 0.35, BLUE);
        self.y += 8.0;
    }

    /// A table; `at`: where each column begins, and whether it is of numbers.
    fn table(&mut self, cols: &[(&str, f64, bool)], rows: &[Vec<String>]) {
        const H: f64 = 2.1;
        let all: f64 = cols.iter().map(|c| c.1).sum();
        let k = WIDE / all;
        let mut x = EDGE;
        let cells: Vec<(f64, f64, bool)> = cols.iter().map(|c| { let at = (x, c.1 * k, c.2); x += c.1 * k; at }).collect();
        let place = |(x, w, num): (f64, f64, bool)| if num { (x + w - 1.5, 1.0) } else { (x + 1.5, 0.0) };
        let heads = |s: &mut Sheet| {
            let y = s.y;
            s.fill(EDGE, y, WIDE, 6.0, [226, 233, 242]);
            for (c, at) in cols.iter().zip(&cells) {
                let (x, align) = place(*at);
                s.text(x, y + 4.0, H, c.0, align, BLUE, false);
            }
            s.y += 6.0;
        };
        self.room(14.0);
        heads(self);
        for r in rows {
            let lines: Vec<Vec<String>> = r.iter().zip(&cells).map(|(t, c)| wrap(t, H, c.1 - 3.0)).collect();
            let h = lines.iter().map(Vec::len).max().unwrap_or(1) as f64 * 3.8 + 2.0;
            let was = self.pages.len();
            self.room(h);
            if self.pages.len() > was {
                heads(self);
            }
            let y = self.y;
            for (l, at) in lines.iter().zip(&cells) {
                let (x, align) = place(*at);
                for (i, t) in l.iter().enumerate() {
                    self.text(x, y + 4.0 + i as f64 * 3.8, H, t, align, INK, false);
                }
            }
            self.y += h;
            let y = self.y;
            self.line(vec![DVec2::new(EDGE, y), DVec2::new(EDGE + WIDE, y)], 0.12, [190, 196, 205]);
        }
        self.y += 4.0;
    }
}

fn wrap(text: &str, height: f64, w: f64) -> Vec<String> {
    let mut l: Vec<String> = vec![];
    for word in text.split_whitespace() {
        match l.last_mut() {
            Some(t) if text_width(&format!("{t} {word}"), height) <= w => { t.push(' '); t.push_str(word); }
            _ => l.push(word.into()),
        }
    }
    if l.is_empty() { l.push(String::new()) }
    l
}

fn clock(min: f64) -> String {
    let s = (min * 60.0).round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// A place as the machine's screen shows it.
fn coord(c: &Cam, mm: f64) -> String {
    if c.machine.inch { format!("{:.4}", mm / 25.4 + 0.0) } else { format!("{:.3}", mm + 0.0) }.replace("-0.000", "0.000").replace("0.0000", "0.000")
}

fn feed(c: &Cam, f: f64) -> String {
    if c.machine.inch { format!("{:.1}", f / 25.4) } else { format!("{f:.0}") }
}

/// Where the zero is, in words: axis, on what, and how far from its sides.
fn zero(c: &Cam, s: &Setup, f: &Frame, b: &Block) -> Vec<[String; 2]> {
    let s_zero = f.roll.map_or(0.0, |r| r.zero);
    let on = if s.origin.stock { "stock" } else { "part" };
    let place = |n: i8, w: [&str; 3]| format!("{} of the {on}", w[(n + 1) as usize]);
    let mut l = vec![["Work offset".into(), format!("G{}", 53 + s.offset.clamp(1, 6))]];
    if s.kind == SetupKind::Lathe {
        l.push(["X0".into(), "On the axis of the bar".into()]);
        l.push(["Z0".into(), format!("{} of the part, {} behind the front of the bar", if s.origin.z < 0 { "Back" } else { "Front" }, len(b.hi.z))]);
        return l;
    }
    if s.round {
        let r = b.hi.z + s_zero;
        l.push(["X0".into(), format!("{}, {} from the free end of the bar", place(s.origin.x, ["Held end", "Middle", "Free end"]), len(b.hi.x))]);
        l.push(["Y0".into(), "On the axis it turns about".into()]);
        l.push(["Z0".into(), if s_zero.abs() < 1e-9 { format!("On the axis, {} below the top of the bar", len(r)) } else { format!("{} below the top of the bar, {} over the axis", len(b.hi.z), len(s_zero)) }]);
        l.push([format!("{}0", c.machine.rotary.letter()), "As the part lies in the picture".into()]);
        return l;
    }
    l.push(["X0".into(), if s.origin.stock && s.origin.x < 0 { "Left side of the stock".into() } else { format!("{}, {} from the left side of the stock", place(s.origin.x, ["Left side", "Middle", "Right side"]), len(-b.lo.x)) }]);
    l.push(["Y0".into(), if s.origin.stock && s.origin.y < 0 { "Front of the stock".into() } else { format!("{}, {} from the front of the stock", place(s.origin.y, ["Front", "Middle", "Back"]), len(-b.lo.y)) }]);
    let top = if b.hi.z.abs() < 1e-6 { "touch off there".to_string() } else { format!("{} {} the top of the stock", len(b.hi.z.abs()), if b.hi.z > 0.0 { "below" } else { "above" }) };
    l.push(["Z0".into(), format!("{}, {top}", place(s.origin.z, ["Bottom", "Middle", "Top"]))]);
    l.push(["Stock".into(), format!("bottom at Z {}, top at Z {}", coord(c, b.lo.z), coord(c, b.hi.z))]);
    l
}

fn setup(cad: &Cad, c: &Cam, i: usize, out: &mut Vec<(Page, Vec<Image>)>) {
    let s = &c.setups[i];
    let (f, b) = frame_of(cad, c, i);
    let holds = standing(c, i, &(f, b), || frame_of(cad, c, 0));
    let d = cad.cam.done.iter().find(|d| d.setup == i).filter(|d| fresh(cad, d)).map(|d| &**d);
    let lathe = s.kind == SetupKind::Lathe;
    let what = format!("Setup {} of {}: {}", i + 1, c.setups.len(), if lathe { "Turning".into() } else if s.round { "in the rotary axis".into() } else { format!("{} up", side(cad, s)) });
    let mut p = Sheet { pages: vec![(Page { size: SIZE, prims: vec![] }, vec![])], y: EDGE, title: format!("{}, {what}", cad.doc.name) };

    // What it is.
    p.fill(EDGE, EDGE, WIDE, 17.0, BLUE);
    let white = [255, 255, 255];
    p.text(EDGE + 4.0, EDGE + 7.4, 4.2, &what, 0.0, white, true);
    p.text(EDGE + 4.0, EDGE + 13.4, 2.6, &format!("{}  |  {}", cad.doc.name, s.name), 0.0, [205, 220, 240], false);
    p.text(EDGE + WIDE - 4.0, EDGE + 7.0, 3.0, "CAM JOB REPORT", 1.0, white, false);
    p.text(EDGE + WIDE - 4.0, EDGE + 13.4, 2.6, &d.map_or("No toolpaths yet".into(), |d| format!("Cutting time about {} min", clock(d.minutes()))), 1.0, [205, 220, 240], false);
    p.y = EDGE + 19.0;
    let mut say = |p: &mut Sheet, t: &str, back: Rgb, ink: Rgb| {
        let h = wrap(t, 2.2, WIDE - 6.0).len() as f64 * 3.85 + 2.6;
        let y = p.y;
        p.fill(EDGE, y, WIDE, h, back);
        p.wrapped(EDGE + 3.0, y + 1.9, WIDE - 6.0, 2.2, t, ink);
        p.y += h + 1.5;
    };
    say(&mut p, NOTE, [255, 240, 205], [110, 65, 0]);
    let programs = d.map(|d| programs_of(cad, d));
    match &programs {
        None => say(&mut p, "Not ready: the toolpaths of this setup are not generated, or something has changed since. Times and depths are missing.", [253, 224, 224], RED),
        Some(Err(e)) => say(&mut p, &format!("Not ready, no program is written: {e}"), [253, 224, 224], RED),
        _ => {}
    }

    // How it looks. (On a lathe the bar lies, its free end to the right.)
    let scene = Scene::new(cad, &f, b, holds.clone(), d);
    let look = |to: DVec3, up: DVec3| { let z = to.normalize(); let x = up.cross(z).normalize(); DMat3::from_cols(x, z.cross(x), z) };
    let iso = if lathe { look(DVec3::new(0.45, 1.0, 0.75), DVec3::X) } else { look(DVec3::new(0.75, -1.0, 0.8), DVec3::Z) };
    let above = if lathe { look(DVec3::Y, DVec3::X) } else { DMat3::IDENTITY };
    let y = p.y;
    let (tall, left) = (84.0, 118.0);
    let right = WIDE - left - 3.0;
    let small = if scene.after.is_some() { (tall - 3.0) / 2.0 } else { tall };
    let mut view = |p: &mut Sheet, ax: DMat3, x: f64, y: f64, w: f64, h: f64, after: bool, title: &str| {
        let shot = scene.draw(ax, (w * 8.0) as usize, (h * 8.0) as usize, after);
        let img = shot.picture(DVec2::new(x, SIZE.y - y - h), DVec2::new(w, h));
        p.pages.last_mut().unwrap().1.push(img);
        p.frame(x, y, w, h, [170, 178, 190]);
        p.fill(x + 0.4, y + 0.4, text_width(title, 2.2) + 3.0, 5.2, [255, 255, 255]);
        p.text(x + 2.0, y + 4.0, 2.2, title, 0.0, GRAY, false);
        if after {
            return;
        }
        let at = |q: DVec3| { let q = shot.to(q); DVec2::new(x + q.x / shot.w as f64 * w, y + q.y / shot.h as f64 * h) };
        let o = at(DVec3::ZERO);
        // Away from the middle, one name for each fixture.
        let mut told: Vec<usize> = vec![];
        for s in &scene.holds {
            if told.contains(&s.of) {
                continue;
            }
            told.push(s.of);
            // The piece that is nearest to who looks, for a vise has two jaws.
            let mid = |s: &Solid| (s.ring.iter().sum::<DVec2>() / s.ring.len() as f64).extend((s.lo + s.hi) / 2.0);
            let best = scene.holds.iter().filter(|x| x.of == s.of).max_by(|a, b| mid(a).dot(ax.z_axis).total_cmp(&mid(b).dot(ax.z_axis))).unwrap();
            let q = at(mid(best));
            let w = text_width(&s.name, 2.3);
            p.fill(q.x - w / 2.0 - 1.0, q.y - 2.2, w + 2.0, 4.2, [250, 250, 250]);
            p.frame(q.x - w / 2.0 - 1.0, q.y - 2.2, w + 2.0, 4.2, GRAY);
            p.text(q.x, q.y + 1.1, 2.3, &s.name, 0.5, INK, false);
        }
        let long = w * 0.15 * shot.w as f64 / w / shot.k;
        for (d, n, c) in [(DVec3::X, "X", [205, 35, 35]), (DVec3::Y, "Y", [25, 140, 45]), (DVec3::Z, "Z", [35, 75, 215])] {
            if lathe && n == "Y" {
                continue;
            }
            let e = at(d * long);
            let l = o.distance(e);
            if l < 2.0 {
                continue;
            }
            let u = (e - o) / l;
            let v = u.perp();
            p.line(vec![o, e - u * 2.0], 0.6, c);
            let flip = |q: DVec2| DVec2::new(q.x, SIZE.y - q.y);
            p.put(Prim::Fill { polys: vec![vec![flip(e), flip(e - u * 3.2 + v * 1.1), flip(e - u * 3.2 - v * 1.1)]], color: c });
            let t = e + u * 2.4;
            p.text(t.x, t.y + 1.3, 2.8, n, 0.5, c, true);
        }
        let ring = |r: f64| (0..=24).map(|i| o + DVec2::from_angle(i as f64 / 24.0 * std::f64::consts::TAU) * r).collect::<Vec<_>>();
        let flip = |l: Vec<DVec2>| l.into_iter().map(|q| DVec2::new(q.x, SIZE.y - q.y)).collect::<Vec<_>>();
        p.put(Prim::Fill { polys: vec![flip(ring(1.3))], color: [255, 255, 255] });
        p.line(ring(1.3), 0.45, INK);
        p.put(Prim::Fill { polys: vec![flip(ring(0.5))], color: INK });
        let name = format!("Zero G{}", 53 + c.setups[i].offset.clamp(1, 6));
        let tw = text_width(&name, 2.3);
        let tx = (o.x - tw - 3.0).max(x + 1.6);
        p.fill(tx - 0.8, o.y + 2.0, tw + 1.6, 3.9, [255, 255, 255]);
        p.text(tx, o.y + 4.9, 2.3, &name, 0.0, INK, true);
    };
    view(&mut p, iso, EDGE, y, left, tall, false, "How it stands in the machine");
    view(&mut p, above, EDGE + left + 3.0, y, right, small, false, if lathe { "From the side" } else { "Seen from the spindle" });
    if scene.after.is_some() {
        view(&mut p, iso, EDGE + left + 3.0, y + small + 3.0, right, small, true, "What is left after this setup");
    }
    p.y = y + tall + 1.0;
    let y = p.y;
    let mut x = EDGE;
    for (color, t) in [([115, 170, 235], "Part"), ([240, 205, 140], "Stock"), ([184, 189, 196], "Vise, clamps, chuck")] {
        p.fill(x, y + 0.6, 3.0, 3.0, color);
        p.text(x + 4.2, y + 3.2, 2.1, t, 0.0, GRAY, false);
        x += 10.0 + text_width(t, 2.1);
    }
    p.y += 7.5;

    // Zero, stock, machine; and what holds it.
    p.room(50.0);
    let (y, half) = (p.y, WIDE / 2.0 - 2.0);
    let mut rows = zero(c, s, &f, &b);
    let size = b.hi - b.lo;
    let block = match b.bar { _ if f.roll.is_some() => format!("Bar, diameter {}, {} long", len((b.hi.z + f.roll.unwrap().zero) * 2.0), len(size.x)), Some((_, r)) => format!("Bar, diameter {}, {} long", len(r * 2.0), len(size.z)), None => format!("{} x {} x {} (X, Y, Z)", len(size.x), len(size.y), len(size.z)) };
    rows.push(["Size".into(), block]);
    rows.push(["It begins with".into(), if d.is_some_and(|d| d.job.before.is_some()) || super::goes_on(c, i) { format!("What {} leaves", c.setups[i - 1].name) } else { "Whole stock".into() }]);
    rows.push(["Material".into(), c.stuff.name().into()]);
    rows.push(["Machine".into(), format!("{}, program in {}", c.machine.post.name(), if c.machine.inch { "inches" } else { "mm" })]);
    if !lathe {
        rows.push(["Goes about at".into(), format!("Z {}", coord(c, holds.iter().map(|h| h.hi).fold(b.hi.z.max(b.part.1.z), f64::max) + s.clearance.max(1.0)))]);
    }
    let column = |p: &mut Sheet, x: f64, title: &str, rows: &[[String; 2]]| {
        p.text(x, y + 3.4, 3.0, title, 0.0, BLUE, true);
        p.line(vec![DVec2::new(x, y + 5.4), DVec2::new(x + half, y + 5.4)], 0.35, BLUE);
        let mut at = y + 7.5;
        for [a, t] in rows {
            p.text(x, at + 2.2, 2.2, a, 0.0, GRAY, false);
            at += p.wrapped(x + 26.0, at, half - 26.0, 2.2, t, INK) + 0.7;
        }
        at
    };
    let a = column(&mut p, EDGE, "Zero and stock", &rows);
    let mut l: Vec<[String; 2]> = vec![];
    for h in s.holds.iter().filter(|h| !h.suppressed) {
        let k = holds.iter().filter(|x| s.holds.get(x.of).is_some_and(|y| std::ptr::eq(y, h)));
        let top = k.map(|x| x.hi).fold(f64::MIN, f64::max);
        let jaws = holds.iter().find(|x| s.holds.get(x.of).is_some_and(|y| std::ptr::eq(y, h))).map_or(top, |x| x.hi);
        let mid = (b.lo + b.hi).truncate() / 2.0 + DVec2::from(h.at);
        l.push([h.name.clone(), match h.kind {
            HoldKind::Vise => format!("Presses along {}, holds {} of the {}. Top of the jaws at Z {}", match h.turned.rem_euclid(180.0) { t if t < 0.01 || t > 179.99 => "Y".to_string(), t if (t - 90.0).abs() < 0.01 => "X".into(), t => format!("Y, turned {t:.1}°") }, len(h.grip), if h.part { "finished part" } else { "stock" }, coord(c, jaws)),
            HoldKind::Clamp => format!("Its end at X {} Y {}, from {:.0}°. Highest at Z {}", coord(c, mid.x), coord(c, mid.y), h.turned.rem_euclid(360.0), coord(c, top)),
            HoldKind::Screw | HoldKind::Block => format!("At X {} Y {}. Highest at Z {}", coord(c, mid.x), coord(c, mid.y), coord(c, top)),
            HoldKind::Chuck => format!("Holds {} of the bar", len(h.grip)),
            HoldKind::Tailstock => "In the free end of the bar".into(),
        }]);
    }
    if l.is_empty() {
        l.push(if s.round { ["Rotary axis".into(), format!("At its end, X {}. The tools were not checked against the chuck: keep the first cut clear of it.", coord(c, b.lo.x))] } else { ["None given".into(), "Nothing was checked against a vise or clamps. Look yourself where the tool goes.".into()] });
    }
    let e = column(&mut p, EDGE + half + 4.0, "Held by", &l);
    // What to look at first, beneath it.
    let mut at = e + 3.0;
    p.text(EDGE + half + 4.0, at + 3.4, 3.0, "Before it starts", 0.0, BLUE, true);
    p.line(vec![DVec2::new(EDGE + half + 4.0, at + 5.4), DVec2::new(EDGE + WIDE, at + 5.4)], 0.35, BLUE);
    at += 8.0;
    for t in ["The stock is as given here, and held as in the picture", "X, Y and Z zero are found, and stored in the work offset", "Each tool is the right one, and stands out as in the table", "The program has run in the air, well above the stock", "Goggles on, hand on the stop"] {
        p.frame(EDGE + half + 4.5, at, 3.0, 3.0, INK);
        at += p.wrapped(EDGE + half + 10.0, at + 0.2, half - 7.0, 2.2, t, INK).max(3.8) + 1.0;
    }
    p.y = a.max(at) + 3.0;

    // The programs, one after the other.
    let ext = c.machine.post.ext();
    let name = plain(&format!("{} {}", cad.doc.name, s.name));
    let per = if c.machine.inch { "in/min" } else { "mm/min" };
    let cols = [("#", 6.0, false), ("Operation", 34.0, false), ("Tool", 44.0, false), ("Stickout", 18.0, true), ("Speed", 17.0, true), ("Feed", 17.0, true), ("Plunge", 17.0, true), ("Lowest Z", 18.0, true), ("Coolant", 16.0, false), ("Time", 15.0, true)];
    let row = |n: usize, k: usize, path: Option<usize>| -> Vec<String> {
        let o = &s.ops[k];
        let t = c.tool(o.tool);
        let low = path.zip(d).map(|(x, d)| d.trial.bits.iter().filter(|b| b.path as usize == x && matches!(b.why, For::Cut | For::Plunge)).map(|b| b.to.z).fold(f64::MAX, f64::min)).filter(|z| *z < f64::MAX);
        vec![
            n.to_string(),
            o.name.clone(),
            format!("T{} {}", o.tool, t.map_or("(missing)", |t| &t.name)),
            t.map_or(String::new(), |t| len(t.length)),
            t.map_or(String::new(), |t| format!("{:.0}", path.zip(d).map_or(o.rpm.unwrap_or(t.rpm), |(x, d)| d.paths[x].rpm))),
            t.map_or(String::new(), |t| feed(c, o.feed.unwrap_or(t.feed))),
            t.map_or(String::new(), |t| feed(c, o.plunge.unwrap_or(t.plunge))),
            low.map_or("-".into(), |z| coord(c, z)),
            match o.coolant { Coolant::Off => "Off", Coolant::Flood => "Flood", Coolant::Mist => "Mist" }.into(),
            path.zip(d).map_or("-".into(), |(x, d)| clock(d.trial.minutes[x])),
        ]
    };
    if let (Some(d), Some(Ok(l))) = (d, &programs) {
        let mut n = 0;
        for (k, g) in l.iter().enumerate() {
            let time: f64 = g.paths.clone().map(|x| d.trial.minutes[x]).sum();
            p.head(&format!("Program {} of {}: {name}{}.{ext}  ({} min)", k + 1, l.len(), g.tail, clock(time)));
            let touch = if k > 0 { "Put this tool in, and find Z0 again: X0 and Y0 stay.".to_string() } else if l.len() > 1 { "This machine does not change tools by itself: one program for each tool, in this order. Zero X, Y and Z as above.".into() } else { "Zero as above, before it starts.".into() };
            let touch = format!("{touch} Speeds in rpm, feeds in {per}, times in minutes.");
            let y = p.y;
            p.y += p.wrapped(EDGE, y - 0.5, WIDE, 2.1, &touch, GRAY) + 0.8;
            let rows: Vec<Vec<String>> = g.paths.clone().map(|x| { n += 1; row(n, d.paths[x].op, Some(x)) }).collect();
            p.table(&cols, &rows);
        }
    } else {
        p.head("Operations");
        let rows: Vec<Vec<String>> = s.ops.iter().enumerate().filter(|o| !o.1.suppressed).enumerate().map(|(n, (k, _))| row(n + 1, k, d.and_then(|d| d.paths.iter().position(|x| x.op == k)))).collect();
        p.table(&cols, &rows);
    }

    // The tools it needs.
    let mut used: Vec<u32> = s.ops.iter().filter(|o| !o.suppressed).map(|o| o.tool).collect();
    used.sort();
    used.dedup();
    p.head("Tools to get ready");
    let rows: Vec<Vec<String>> = used.iter().filter_map(|n| c.tool(*n)).map(|t| {
        let or = |on: bool, v: String| if on { v } else { "-".into() };
        vec![format!("T{}", t.number), t.name.clone(), t.kind.name().into(), len(t.diameter), or(t.corner > 0.0, len(t.corner)), or(!t.kind.lathe(), t.flutes.to_string()), or(!t.kind.lathe(), len(t.flute)), len(t.length), or(!t.kind.lathe(), len(t.holder))]
    }).collect();
    p.table(&[("Tool", 10.0, false), ("Name", 46.0, false), ("Type", 26.0, false), ("Diameter", 19.0, true), ("Corner R", 18.0, true), ("Flutes", 13.0, true), ("Flute length", 21.0, true), ("Stickout", 19.0, true), ("Holder dia.", 20.0, true)], &rows);

    // What one should know.
    if let Some(d) = d {
        let mut l: Vec<String> = d.paths.iter().flat_map(|x| x.notes.iter().map(move |n| format!("{}: {n}", x.name))).collect();
        l.extend(d.idle.iter().map(|(k, why)| format!("{}: {why}", s.ops[*k].name)));
        l.extend(d.trial.problems.iter().filter(|x| !x.bad).map(|x| format!("{}: {}", d.paths[x.path].name, x.text)));
        let (most, _) = d.off();
        if most > 0.1 {
            l.push(format!("Up to {} is left on the part after this setup.", len(most)));
        }
        if !l.is_empty() {
            p.head("Notes");
            for t in l {
                p.room(9.0);
                let y = p.y;
                p.text(EDGE + 1.0, y + 2.2, 2.2, "-", 0.0, INK, false);
                p.y += p.wrapped(EDGE + 4.0, y, WIDE - 4.0, 2.2, &t, INK) + 0.6;
            }
            p.y += 3.0;
        }
    }
    out.extend(p.pages);
}

/// The report of one setup, or of all of them, as PDF.
pub fn pdf(cad: &Cad, only: Option<usize>) -> Result<Vec<u8>, String> {
    let c = cam(cad).filter(|c| !c.setups.is_empty()).ok_or("There is no setup yet.")?;
    let mut l = vec![];
    for i in (0..c.setups.len()).filter(|i| only.is_none_or(|o| o == *i)) {
        setup(cad, c, i, &mut l);
    }
    if l.is_empty() {
        return Err("There is no such setup.".into());
    }
    let n = l.len();
    for (i, (p, _)) in l.iter_mut().enumerate() {
        let mut say = |x: f64, text: String, align: f64| p.prims.push(Prim::Text { at: DVec2::new(x, 8.0), height: 2.0, text, angle: 0.0, align, color: GRAY });
        say(EDGE, format!("ncCreateCAD {}, {}", env!("CARGO_PKG_VERSION"), crate::platform::today()), 0.0);
        say(SIZE.x - EDGE, format!("Page {} of {n}", i + 1), 1.0);
    }
    Ok(plot::pdf_with(&l))
}

fn file(cad: &Cad, only: Option<usize>) -> String {
    let of = only.and_then(|i| cam(cad)?.setups.get(i)).map_or("Job".into(), |s| s.name.clone());
    plain(&format!("{} {of} Report", cad.doc.name))
}

/// Shown by the system's PDF viewer, to be printed from there.
pub fn print(cad: &mut Cad, only: Option<usize>) {
    let r = pdf(cad, only).and_then(|b| crate::platform::show_pdf(&format!("{}.pdf", file(cad, only)), &b));
    match r {
        Ok(()) => cad.set_status("Print the job report from the PDF viewer."),
        Err(e) => cad.set_status(format!("Print failed: {e}")),
    }
}

pub fn save(cad: &mut Cad, only: Option<usize>) {
    let name = file(cad, only);
    let b = match pdf(cad, only) {
        Ok(b) => b,
        Err(e) => return cad.set_status(e),
    };
    if crate::platform::WEB {
        crate::platform::download(&format!("{name}.pdf"), &b);
        return cad.set_status(format!("Downloaded {name}.pdf"));
    }
    let Some(to) = crate::platform::save_path("PDF", "pdf", &name) else { return };
    match crate::platform::write_atomic(&to, b) {
        Ok(()) => cad.set_status(format!("Saved {}", to.display())),
        Err(e) => cad.set_status(format!("Could not save: {e}")),
    }
}
