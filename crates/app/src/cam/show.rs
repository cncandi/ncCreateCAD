//! CAM on the model: the toolpaths, the stock as it is cut, the tool, the
//! setup's zero, and what goes wrong.

use super::{Done, NOTE, What, active, cam, frame_of};
use crate::state::Cad;
use crate::view::ViewInfo;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::{Color, ColorToComponents, Mesh};
use bevy_egui::egui::{self, Align2, Color32, FontId, Pos2, Stroke, pos2, vec2};
use glam::DVec3;
use mendy_cam::check::Left;
use mendy_cam::path::For;
use mendy_cam::{Block, Frame};
use mendy_cam::hold::Solid;
use mendy_document::cam::{Cam, HoldKind, SetupKind, Tool, ToolKind};

/// What is left of the stock, colored by how much it is over the part.
fn color(over: f32) -> [f32; 3] {
    match over {
        o if o < -0.06 => [0.85, 0.10, 0.10],
        o if o <= 0.06 => [0.45, 0.75, 0.50],
        o if o <= 0.6 => [0.86, 0.80, 0.45],
        _ => [0.62, 0.68, 0.76],
    }
}

/// The stock as it is just now.
fn left_now<'a>(cad: &'a Cad, d: &'a Done) -> &'a Left {
    cad.cam.now.as_ref().filter(|n| n.0 == d.setup).map_or(&d.trial.left, |n| &n.3)
}

/// Corners, normals and colors of a mesh, and its triangles.
#[derive(Default)]
struct Raw {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    ids: Vec<u32>,
}

impl Raw {
    fn mesh(self) -> Mesh {
        let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        m.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.pos);
        m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor);
        m.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.col);
        m.insert_indices(Indices::U32(self.ids));
        m
    }

    fn quad(&mut self, p: [DVec3; 4], c: [[f32; 4]; 4]) {
        let n = (p[2] - p[0]).cross(p[3] - p[1]).normalize_or_zero().as_vec3().to_array();
        let k = self.pos.len() as u32;
        self.pos.extend(p.map(|p| p.as_vec3().to_array()));
        self.nor.extend([n; 4]);
        self.col.extend(c);
        self.ids.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
    }
}

fn shade(over: f32) -> [f32; 4] {
    let c = color(over);
    Color::srgb(c[0], c[1], c[2]).to_linear().to_f32_array()
}

/// The stock in place of the model. That of a mill is drawn by `tiles`.
pub fn model(cad: &Cad) -> Option<Mesh> {
    if !cad.cam.showing() {
        return None;
    }
    let d = cad.cam.result()?;
    let left = left_now(cad, d);
    let mut r = Raw::default();
    if let Left::Bar { .. } = left {
        let s = left.skin(Some(&d.over(left)));
        let at: Vec<DVec3> = s.points.iter().map(|p| d.frame.back(*p)).collect();
        for t in &s.tris {
            let p = t.map(|i| at[i as usize]);
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero().as_vec3().to_array();
            for (q, i) in p.iter().zip(t) {
                r.ids.push(r.pos.len() as u32);
                r.pos.push(q.as_vec3().to_array());
                r.nor.push(n);
                r.col.push(shade(s.over[*i as usize]));
            }
        }
    }
    Some(r.mesh())
}

/// So many cells of the stock are one mesh, across and along: only those that
/// a tool has been in are made anew.
const TILE: usize = 40;

/// The tiles of a grid with so many places.
fn tiled(n: [usize; 2]) -> [usize; 2] {
    n.map(|n| n.saturating_sub(1).div_ceil(TILE))
}

/// One tile of the stock of a mill, closed towards the outside.
fn tile(d: &Done, l: &Left, at: [usize; 2]) -> Raw {
    let Left::Mill { lo, cell, n, z, bottom, .. } = l else { return Raw::default() };
    let mut r = Raw::default();
    // (As `color` has them, from the deepest on.)
    let shades = [shade(-1.0), shade(0.0), shade(0.3), shade(1.0)];
    let shade = |i: usize| { let o = z[i].max(*bottom) - d.tops[i]; shades[if o < -0.06 { 0 } else if o <= 0.06 { 1 } else if o <= 0.6 { 2 } else { 3 }] };
    let place = |i: usize, h: f32| d.frame.back(DVec3::new(lo.x + (i % n[0]) as f64 * cell, lo.y + (i / n[0]) as f64 * cell, h as f64));
    let top = |i: usize| place(i, z[i].max(*bottom));
    let there = |x: usize, y: usize| {
        let i = y * n[0] + x;
        let c = [z[i], z[i + 1], z[i + n[0]], z[i + n[0] + 1]];
        c.iter().filter(|z| **z > *bottom + 1e-4).count() >= 2 && c.iter().all(|z| *z != f32::NEG_INFINITY)
    };
    let ends = |k: usize| (at[k] * TILE, ((at[k] + 1) * TILE).min(n[k] - 1));
    let ((x0, x1), (y0, y1)) = (ends(0), ends(1));
    for y in y0..y1 {
        // Where the row began that is open below.
        let mut from = None;
        for x in x0..=x1 {
            let on = x < x1 && there(x, y);
            if let Some(f) = from.filter(|_| !on && d.frame.roll.is_none()) {
                let (a, b) = (y * n[0] + f, y * n[0] + x);
                r.quad([place(a, *bottom), place(a + n[0], *bottom), place(b + n[0], *bottom), place(b, *bottom)], [shades[1]; 4]);
                from = None;
            }
            if !on {
                continue;
            }
            from = from.or(Some(x));
            let i = y * n[0] + x;
            let c = [i, i + 1, i + 1 + n[0], i + n[0]];
            r.quad(c.map(top), c.map(shade));
            // Its outside walls, down to the bottom.
            for (open, a, b) in [(y == 0 || !there(x, y - 1), i, i + 1), (x + 2 >= n[0] || !there(x + 1, y), i + 1, i + 1 + n[0]), (y + 2 >= n[1] || !there(x, y + 1), i + 1 + n[0], i + n[0]), (x == 0 || !there(x - 1, y), i + n[0], i)] {
                if open {
                    r.quad([place(a, *bottom), place(b, *bottom), top(b), top(a)], [shades[1]; 4]);
                }
            }
        }
    }
    r
}

/// All of the stock of a mill.
#[cfg(test)]
pub fn whole(cad: &Cad) -> Vec<Mesh> {
    let Some(d) = cad.cam.result() else { return vec![] };
    let l = left_now(cad, d);
    let Left::Mill { n, .. } = l else { return vec![] };
    let [w, h] = tiled(*n);
    (0..w * h).map(|k| tile(d, l, [k % w, k / w]).mesh()).collect()
}

/// Which tiles are not as they were, by the heights then and now.
fn changed(was: &[f32], now: &[f32], n: [usize; 2]) -> Vec<bool> {
    let [w, h] = tiled(n);
    let mut out = vec![was.len() != now.len(); w * h];
    if was.len() != now.len() {
        return out;
    }
    // A cell has its walls from those around it: two places further.
    for (y, (a, b)) in was.chunks(n[0]).zip(now.chunks(n[0])).enumerate() {
        if a == b {
            continue;
        }
        let rows = (y.saturating_sub(2) / TILE)..=((y + 1) / TILE).min(h - 1);
        for t in 0..w {
            let (from, to) = ((t * TILE).saturating_sub(1), ((t + 1) * TILE + 2).min(n[0]));
            if a[from..to] != b[from..to] {
                rows.clone().for_each(|r| out[r * w + t] = true);
            }
        }
    }
    out
}

/// How many tiles are made again now, and of how many.
#[cfg(test)]
pub fn redone(cad: &Cad, was: &mut Vec<f32>) -> (usize, usize) {
    let d = cad.cam.result().unwrap();
    let l = left_now(cad, d);
    let Left::Mill { n, z, .. } = l else { panic!() };
    let (w, c) = (tiled(*n)[0], changed(was, z, *n));
    let k = c.iter().enumerate().filter(|x| *x.1).map(|x| std::hint::black_box(tile(d, l, [x.0 % w, x.0 / w]).mesh())).count();
    was.clone_from(z);
    (k, c.len())
}

/// What `tiles` has in the scene: whose it is, the heights, and the meshes.
#[derive(Default)]
pub struct Tiles {
    of: usize,
    was: Vec<f32>,
    there: Vec<(bevy::prelude::Entity, bevy::prelude::Handle<Mesh>)>,
}

/// The stock of a mill in the scene.
pub fn tiles(
    cad: bevy::prelude::Res<Cad>,
    mut commands: bevy::prelude::Commands,
    mut meshes: bevy::prelude::ResMut<bevy::prelude::Assets<Mesh>>,
    body: bevy::prelude::Query<&bevy::prelude::MeshMaterial3d<bevy::prelude::StandardMaterial>, bevy::prelude::With<crate::scene::BodyMesh>>,
    mut t: bevy::prelude::Local<Tiles>,
) {
    let d = cad.cam.result().filter(|_| cad.cam.showing());
    let of = d.map_or(0, |d| std::sync::Arc::as_ptr(d) as usize);
    if of != t.of {
        for (e, _) in t.there.drain(..) {
            commands.entity(e).despawn();
        }
        (t.of, t.was) = (of, vec![]);
    }
    let (Some(d), Ok(look)) = (d, body.single()) else { return };
    let l = left_now(&cad, d);
    let Left::Mill { n, z, .. } = l else { return };
    let w = tiled(*n)[0];
    for k in changed(&t.was, z, *n).into_iter().enumerate().filter(|x| x.1).map(|x| x.0) {
        let mesh = crate::scene::non_empty(tile(d, l, [k % w, k / w]).mesh());
        if let Some((_, h)) = t.there.get(k) {
            let _ = meshes.insert(h.id(), mesh);
        } else {
            let h = meshes.add(mesh);
            let e = commands.spawn((bevy::prelude::Mesh3d(h.clone()), look.clone(), bevy::camera::visibility::NoFrustumCulling)).id();
            t.there.push((e, h));
        }
    }
    t.was.clone_from(z);
}

/// Runs of the toolpaths that have one color.
pub fn lines(cad: &Cad) -> Vec<(Vec<bevy::math::Vec3>, Color)> {
    let Some(d) = cad.cam.result().filter(|_| cad.cam.lines && active(cad)) else { return vec![] };
    let shade = |w: For| match w {
        For::Rapid => Color::srgba(0.90, 0.35, 0.10, 0.55),
        For::Plunge => Color::srgb(0.05, 0.60, 0.25),
        For::Lead | For::Link => Color::srgb(0.55, 0.35, 0.80),
        For::Cut => Color::srgb(0.05, 0.35, 0.90),
    };
    // While it runs: only what is done.
    let to = if cad.cam.stock { cad.cam.at } else { usize::MAX };
    // And as it runs only the last of them, or it would be slower and slower.
    let from = if cad.cam.stock && cad.cam.play { to.saturating_sub(3000) } else { 0 };
    let mut out: Vec<(Vec<bevy::math::Vec3>, Color)> = vec![];
    let mut last: Option<(DVec3, For, u32)> = None;
    for b in d.trial.bits.iter().take(to).skip(from).filter(|b| cad.cam.only.is_none_or(|o| d.paths[b.path as usize].op == o)) {
        // (The first way of all comes from nowhere.)
        if last.is_none_or(|l| l.0.distance_squared(b.from) > 1e-12 || l.1 != b.why || l.2 != b.path) {
            out.push((vec![d.frame.back(b.from).as_vec3()], shade(b.why)));
        }
        // (About an axis a way is bent.)
        let k = d.frame.roll.map_or(1, |r| ((b.to.y - b.from.y).abs() / r.r / 0.06).ceil().max(1.0) as usize);
        out.last_mut().unwrap().0.extend((1..=k).map(|i| d.frame.back(b.from.lerp(b.to, i as f64 / k as f64)).as_vec3()));
        last = Some((b.to, b.why, b.path));
    }
    out
}

fn arrow(p: &egui::Painter, a: Pos2, b: Pos2, c: Color32) {
    let u = (b - a).normalized();
    let n = vec2(-u.y, u.x);
    p.line_segment([a, b - u * 6.0], Stroke::new(2.0, c));
    p.add(egui::Shape::convex_polygon(vec![b, b - u * 9.0 + n * 3.5, b - u * 9.0 - n * 3.5], c, Stroke::NONE));
}

/// The outline of points on the screen.
fn hull(mut p: Vec<Pos2>) -> Vec<Pos2> {
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup_by(|a, b| a.distance(*b) < 0.01);
    if p.len() < 3 {
        return p;
    }
    let half = |l: &mut dyn Iterator<Item = &Pos2>| {
        let mut h: Vec<Pos2> = vec![];
        for q in l {
            while h.len() > 1 && { let (a, b) = (h[h.len() - 2], h[h.len() - 1]); (b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x) <= 0.0 } {
                h.pop();
            }
            h.push(*q);
        }
        h.pop();
        h
    };
    let mut a = half(&mut p.iter());
    a.extend(half(&mut p.iter().rev()));
    a
}

/// The tool with its shank and holder, its end at a place.
fn tool(p: &egui::Painter, f: &Frame, at: DVec3, up: DVec3, t: &Tool, to: &dyn Fn(DVec3) -> Pos2) {
    // (Its end at the place, itself along the way it leans.)
    let (o, u) = f.stand(at, up);
    let x = u.any_orthonormal_vector();
    let y = u.cross(x);
    let ring = |r: f64, z: f64| -> Vec<Pos2> { (0..28).map(|i| { let a = i as f64 / 28.0 * std::f64::consts::TAU; to(o + x * (r * a.cos()) + y * (r * a.sin()) + u * z) }).collect() };
    let body = |rings: Vec<Vec<Pos2>>, c: Color32| { p.add(egui::Shape::convex_polygon(hull(rings.concat()), c, Stroke::new(1.0, Color32::from_black_alpha(110)))); };
    if t.kind.lathe() {
        // The insert, and its bar away from the axis.
        let w = |x: f64, z: f64| to(f.back(at + DVec3::new(x, 0.0, z)));
        p.add(egui::Shape::convex_polygon(vec![w(0.0, 0.0), w(6.0, 2.0), w(6.0, 6.0), w(1.0, 6.0)], Color32::from_rgba_unmultiplied(225, 185, 40, 230), Stroke::new(1.0, Color32::from_black_alpha(140))));
        p.add(egui::Shape::convex_polygon(vec![w(4.0, 1.5), w(30.0, 1.5), w(30.0, 11.0), w(4.0, 11.0)], Color32::from_rgba_unmultiplied(90, 100, 115, 170), Stroke::NONE));
        return;
    }
    let r = t.diameter / 2.0;
    let cut = mendy_cam::shape::Cutter::of(t);
    let round = |z: f64| (0..=6).map(|i| i as f64 / 6.0 * r).filter(|x| cut.up(*x) <= z + 1e-9).fold(0.0, f64::max);
    let mut end: Vec<Vec<Pos2>> = (0..=6).map(|i| { let x = i as f64 / 6.0 * r; ring(x, cut.up(x)) }).collect();
    let flute = t.flute.max(cut.up(r));
    end.push(ring(round(flute).max(r), flute));
    body(vec![ring(t.holder / 2.0, t.length), ring(t.holder / 2.0, t.length + 25.0)], Color32::from_rgba_unmultiplied(70, 78, 92, 120));
    body(vec![ring(t.shank / 2.0, flute), ring(t.shank / 2.0, t.length)], Color32::from_rgba_unmultiplied(150, 158, 170, 170));
    body(end, Color32::from_rgba_unmultiplied(225, 185, 40, 190));
}

/// Its block and its zero.
fn stand(p: &egui::Painter, f: &Frame, b: &Block, to: &dyn Fn(DVec3) -> Pos2, long: f64) {
    let brown = Stroke::new(1.0, Color32::from_rgb(150, 100, 40));
    // A bar about X is drawn as it lies.
    let q = |v: DVec3| to(f.axes * v + f.at);
    let line = |a: DVec3, c: DVec3| p.extend(egui::Shape::dashed_line(&[q(a), q(c)], brown, 6.0, 4.0));
    match b.bar {
        _ if f.roll.is_some() => {
            let r = b.hi.z + f.roll.unwrap().zero;
            let at = |i: usize, x: f64| { let a = i as f64 / 48.0 * std::f64::consts::TAU; DVec3::new(x, r * a.sin(), r * a.cos()) };
            for i in 0..48 {
                line(at(i, b.lo.x), at(i + 1, b.lo.x));
                line(at(i, b.hi.x), at(i + 1, b.hi.x));
                if i % 12 == 0 {
                    line(at(i, b.lo.x), at(i, b.hi.x));
                }
            }
        }
        Some((c, r)) => {
            let at = |i: usize, z: f64| { let a = i as f64 / 48.0 * std::f64::consts::TAU; DVec3::new(c.x + r * a.cos(), c.y + r * a.sin(), z) };
            for i in 0..48 {
                line(at(i, b.lo.z), at(i + 1, b.lo.z));
                line(at(i, b.hi.z), at(i + 1, b.hi.z));
                if i % 12 == 0 {
                    line(at(i, b.lo.z), at(i, b.hi.z));
                }
            }
        }
        None => {
            let c = |i: usize| DVec3::new(if i & 1 == 0 { b.lo.x } else { b.hi.x }, if i & 2 == 0 { b.lo.y } else { b.hi.y }, if i & 4 == 0 { b.lo.z } else { b.hi.z });
            for (a, e) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
                line(c(a), c(e));
            }
        }
    }
    let o = f.at + f.axes.z_axis * f.roll.map_or(0.0, |r| r.zero);
    let zero = to(o);
    for (d, c, n) in [(f.axes.x_axis, Color32::from_rgb(210, 40, 40), "X"), (f.axes.y_axis, Color32::from_rgb(30, 150, 50), "Y"), (f.axes.z_axis, Color32::from_rgb(40, 80, 220), "Z")] {
        let e = to(o + d * long);
        if zero.distance(e) > 8.0 {
            arrow(p, zero, e, c);
            p.text(e + (e - zero).normalized() * 9.0, Align2::CENTER_CENTER, n, FontId::proportional(13.0), c);
        }
    }
    p.circle(zero, 4.0, Color32::WHITE, Stroke::new(2.0, Color32::from_rgb(30, 30, 30)));
}

pub fn overlay(ctx: &egui::Context, vp: egui::Rect, cad: &mut Cad, vi: &ViewInfo) {
    if !active(cad) {
        return;
    }
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("cam_overlay"))).with_clip_rect(vp);
    let to = |q: DVec3| { let s = vi.to_screen_d(q); pos2(s.x, s.y) };
    let long = 60.0 * vi.scale as f64;
    if let Some((c, open)) = shown(cad).filter(|_| !cad.cam.stock) {
        let (f, b) = frame_of(cad, c, open);
        stand(&p, &f, &b, &to, long);
        // Where a clamp can be taken.
        if let Some(e) = &cad.cam.edit && let What::Hold(i, k) = e.what && by_hand(e.cam.setups[i].holds[k].kind) {
            let h = &e.cam.setups[i].holds[k];
            let q = to(f.back(((b.lo + b.hi).truncate() / 2.0 + glam::DVec2::from(h.at)).extend(b.hi.z - h.down)));
            p.circle(q, if cad.cam.held { 8.0 } else { 6.0 }, Color32::from_rgb(30, 110, 220), Stroke::new(2.0, Color32::WHITE));
        }
    }
    if let Some(d) = cad.cam.result().cloned() {
        if cad.cam.stock && let Some(b) = d.trial.bits.get(cad.cam.at) {
            if let Some(t) = d.job.cam.tool(d.paths[b.path as usize].tool) {
                tool(&p, &d.frame, b.from.lerp(b.to, cad.cam.part), b.up[0].lerp(b.up[1], cad.cam.part).normalize_or(DVec3::Z), t, &to);
            }
        }
        if cad.cam.lines || cad.cam.stock {
            for x in d.trial.problems.iter().filter(|x| x.bad) {
                let q = to(d.frame.back(x.at));
                p.circle_stroke(q, 9.0, Stroke::new(2.5, Color32::from_rgb(215, 20, 20)));
                p.line_segment([q - vec2(4.0, 4.0), q + vec2(4.0, 4.0)], Stroke::new(2.0, Color32::from_rgb(215, 20, 20)));
                p.line_segment([q + vec2(-4.0, 4.0), q + vec2(4.0, -4.0)], Stroke::new(2.0, Color32::from_rgb(215, 20, 20)));
            }
        }
        if cad.cam.stock {
            legend(&p, vp, &d);
        }
    }
    super::shelf::window(ctx, cad);
    // Always there: it is experimental.
    let g = p.layout(NOTE.into(), FontId::proportional(12.0), Color32::from_rgb(90, 55, 0), (vp.width() * 0.6).max(200.0));
    let r = egui::Rect::from_min_size(pos2(vp.left() + 110.0, vp.bottom() - g.size().y - 24.0), g.size() + vec2(16.0, 10.0));
    p.rect(r, 4.0, Color32::from_rgb(255, 236, 190), Stroke::new(1.0, Color32::from_rgb(225, 170, 60)), egui::StrokeKind::Inside);
    p.galley(r.min + vec2(8.0, 5.0), g, Color32::BLACK);
}

fn legend(p: &egui::Painter, vp: egui::Rect, d: &Done) {
    let lathe = d.job.cam.setups[d.setup].kind == SetupKind::Lathe;
    let rows = [(1.0, "Still to be cut"), (0.3, "A little is left"), (0.0, "As the part is"), (-1.0, if lathe { "Cut into the part or its grooves" } else { "Cut into the part" })];
    let at = pos2(vp.right() - 224.0, vp.bottom() - 100.0);
    p.rect_filled(egui::Rect::from_min_size(at - vec2(8.0, 8.0), vec2(224.0, 88.0)), 4.0, Color32::from_white_alpha(225));
    for (i, (o, n)) in rows.into_iter().enumerate() {
        let c = color(o).map(|x| (x * 255.0) as u8);
        let q = at + vec2(0.0, i as f32 * 19.0);
        p.rect_filled(egui::Rect::from_min_size(q, vec2(14.0, 14.0)), 2.0, Color32::from_rgb(c[0], c[1], c[2]));
        p.text(q + vec2(22.0, 7.0), Align2::LEFT_CENTER, n, FontId::proportional(12.0), Color32::from_rgb(30, 30, 30));
    }
}

/// A small picture of a tool, for the tree and the menus.
pub fn sign(p: &egui::Painter, r: egui::Rect, k: ToolKind) {
    let at = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let (gold, steel) = (Color32::from_rgb(215, 165, 30), Color32::from_rgb(120, 130, 145));
    let shape = |l: Vec<Pos2>, c: Color32| { p.add(egui::Shape::convex_polygon(l, c, Stroke::new(1.0, Color32::from_rgb(70, 76, 88)))); };
    if k.lathe() {
        shape(vec![at(0.45, 0.2), at(0.95, 0.2), at(0.95, 0.5), at(0.45, 0.5)], steel);
        shape(vec![at(0.1, 0.85), at(0.2, 0.3), at(0.55, 0.25), at(0.55, 0.55)], gold);
        return;
    }
    let (a, b) = if k == ToolKind::FaceMill { (0.12, 0.88) } else { (0.3, 0.7) };
    shape(vec![at(0.36, 0.02), at(0.64, 0.02), at(0.64, 0.45), at(0.36, 0.45)], steel);
    let top = if k == ToolKind::FaceMill { 0.62 } else { 0.4 };
    let end: Vec<Pos2> = match k {
        ToolKind::BallEnd => (0..=8).map(|i| { let t = i as f32 / 8.0 * std::f32::consts::PI; at(0.5 + 0.2 * t.cos(), 0.76 + 0.2 * t.sin()) }).collect(),
        ToolKind::Drill | ToolKind::SpotDrill => vec![at(b, 0.8), at(0.5, 0.97), at(a, 0.8)],
        ToolKind::VBit => vec![at(b, 0.6), at(0.5, 0.97), at(a, 0.6)],
        ToolKind::BullNose => vec![at(b, 0.86), at(b - 0.08, 0.95), at(a + 0.08, 0.95), at(a, 0.86)],
        _ => vec![at(b, 0.95), at(a, 0.95)],
    };
    shape([vec![at(a, top), at(b, top)], end].concat(), gold);
    if matches!(k, ToolKind::Tap | ToolKind::ThreadMill) {
        for i in 0..4 {
            let y = 0.5 + i as f32 * 0.12;
            p.line_segment([at(a, y), at(b, y - 0.06)], Stroke::new(1.0, Color32::from_rgb(70, 76, 88)));
        }
    }
}

/// The CAM that is on the screen, and its open setup: as the panel has it.
fn shown(cad: &Cad) -> Option<(&Cam, usize)> {
    let (c, i) = match &cad.cam.edit {
        Some(e) => (&e.cam, if let What::Setup(i) | What::Op(i, _) | What::Hold(i, _) = e.what { i } else { cad.cam.open }),
        None => (cam(cad)?, cad.cam.open),
    };
    (i < c.setups.len()).then_some((c, i))
}

/// Those that are put in their place with the mouse.
fn by_hand(k: HoldKind) -> bool {
    matches!(k, HoldKind::Clamp | HoldKind::Screw | HoldKind::Block)
}

/// While a clamp is edited: it goes where the stock is clicked, and along
/// with the mouse. True while it has the mouse.
pub fn drag(cad: &mut Cad, vi: &ViewInfo, cur: bevy::math::Vec2, buttons: &bevy::prelude::ButtonInput<bevy::prelude::MouseButton>) -> bool {
    use bevy::prelude::MouseButton::Left;
    if !buttons.pressed(Left) {
        cad.cam.held = false;
    }
    let Some(e) = cad.cam.edit.as_ref().filter(|_| active(cad)) else { return false };
    let What::Hold(i, k) = e.what else { return false };
    if !by_hand(e.cam.setups[i].holds[k].kind) || !buttons.pressed(Left) {
        return false;
    }
    // On the top of the stock.
    let (f, b) = frame_of(cad, &e.cam, i);
    let (o, d) = vi.ray(cur);
    let (o, d) = (f.to(o.as_dvec3()), f.axes.transpose() * d.as_dvec3());
    if d.z.abs() < 1e-3 {
        return false;
    }
    let p = (o + d * ((b.hi.z - e.cam.setups[i].holds[k].down - o.z) / d.z)).truncate();
    let far = p.distance(p.clamp(b.lo.truncate(), b.hi.truncate()));
    if buttons.just_pressed(Left) && vi.over_viewport && far < 60.0 {
        cad.cam.held = true;
    }
    if cad.cam.held {
        super::put_hold(&mut cad.cam.edit.as_mut().unwrap().cam.setups[i].holds[k], &b, p);
    }
    cad.cam.held
}

#[derive(bevy::prelude::Component)]
pub struct Fixtures;

/// The vise and the clamps in the scene, beside the model or the stock.
pub fn fixtures(
    cad: bevy::prelude::Res<Cad>,
    mut commands: bevy::prelude::Commands,
    mut meshes: bevy::prelude::ResMut<bevy::prelude::Assets<Mesh>>,
    mut mats: bevy::prelude::ResMut<bevy::prelude::Assets<bevy::prelude::StandardMaterial>>,
    there: bevy::prelude::Query<bevy::prelude::Entity, bevy::prelude::With<Fixtures>>,
    mut was: bevy::prelude::Local<Vec<(Solid, [f32; 3], Frame)>>,
) {
    use bevy::prelude::{Mesh3d, MeshMaterial3d, StandardMaterial};
    let mut now = vec![];
    if active(&cad) && let Some((c, i)) = shown(&cad) && !c.setups[i].round && (!c.setups[i].holds.is_empty() || i > 0) {
        let at = frame_of(&cad, c, i);
        let edited = cad.cam.edit.as_ref().and_then(|e| if let What::Hold(_, k) = e.what { Some(k) } else { None });
        for s in super::standing(c, i, &at, || frame_of(&cad, c, 0)) {
            let kind = c.setups[if s.of >= 1000 { 0 } else { i }].holds.get(s.of % 1000).map(|h| h.kind).unwrap_or_default();
            let c = if edited == Some(s.of) { [0.45, 0.62, 0.88] } else { match kind {
                HoldKind::Vise | HoldKind::Chuck => [0.50, 0.54, 0.60],
                HoldKind::Clamp => [0.86, 0.55, 0.20],
                HoldKind::Screw => [0.30, 0.32, 0.36],
                HoldKind::Block => [0.72, 0.62, 0.45],
                HoldKind::Tailstock => [0.62, 0.64, 0.68],
            } };
            now.push((s, c, at.0));
        }
    }
    if *was == now {
        return;
    }
    for e in &there {
        commands.entity(e).despawn();
    }
    if !now.is_empty() {
        let (mut pos, mut nor, mut col) = (vec![], vec![], vec![]);
        for (s, c, f) in &now {
            let c = Color::srgb(c[0], c[1], c[2]).to_linear().to_f32_array();
            for t in s.skin() {
                let p = t.map(|p| f.back(p));
                let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero().as_vec3().to_array();
                for q in p {
                    pos.push(q.as_vec3().to_array());
                    nor.push(n);
                    col.push(c);
                }
            }
        }
        let k = pos.len() as u32;
        let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        m.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, nor);
        m.insert_attribute(Mesh::ATTRIBUTE_COLOR, col);
        m.insert_indices(Indices::U32((0..k).collect()));
        let look = StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.45, metallic: 0.2, double_sided: true, cull_mode: None, ..Default::default() };
        commands.spawn((Mesh3d(meshes.add(m)), MeshMaterial3d(mats.add(look)), Fixtures));
    }
    *was = now;
}
