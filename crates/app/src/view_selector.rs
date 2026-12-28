//! The View Selector: a large glass cube around the model while the
//! Orientation window is open. Its faces, its cut edges and its cut corners
//! turn the view to them; the sides that cannot be seen stand beside it.

use bevy::prelude::{Quat, Vec3};
use bevy_egui::egui::{self, Align2, Color32, FontId, Pos2, Stroke, pos2, vec2};

use crate::camera::{StdView, usable_box};
use crate::commands::ViewRequest;
use crate::state::Cad;
use crate::view::ViewInfo;
use crate::view_aids::{FACES, inside};

/// How much of a face the edges and corners leave it, from its middle.
const FLAT: f32 = 0.74;
/// How far the eye is from the middle of the cube, in halves of it.
const EYE: f32 = 6.0;
/// What the cube and the sides beside it take at most, in halves of it.
const REACH: f32 = 1.95;

/// A part of the cube: the way it looks (one, two or three of the axes) and
/// its outline.
fn parts() -> Vec<(Vec3, Vec<Vec3>)> {
    let mut out = vec![];
    for i in 0..27 {
        let d = Vec3::new((i % 3) as f32 - 1.0, (i / 3 % 3) as f32 - 1.0, (i / 9) as f32 - 1.0);
        let (on, free): (Vec<Vec3>, Vec<Vec3>) = Vec3::AXES.into_iter().partition(|a| d.dot(*a) != 0.0);
        let on: Vec<Vec3> = on.into_iter().map(|a| a * d.dot(a)).collect();
        // On the face of `a`, beside the others.
        let at = |a: Vec3| a + (d - a) * FLAT;
        out.push((d, match (&on[..], &free[..]) {
            ([a], [u, v]) => [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(i, j)| *a + (*u * i + *v * j) * FLAT).to_vec(),
            ([a, b], [u]) => vec![at(*a) - *u * FLAT, at(*a) + *u * FLAT, at(*b) + *u * FLAT, at(*b) - *u * FLAT],
            ([a, b, c], []) => vec![at(*a), at(*b), at(*c)],
            _ => continue,
        }));
    }
    out
}

/// What is seen from there: "Front", "Front Top", "Front Top Left".
fn name(d: Vec3) -> String {
    if d == Vec3::ONE {
        return StdView::Isometric.label().to_string();
    }
    // Front or back first, then top or bottom, then the side.
    let mut names: Vec<(i32, &str)> = FACES.iter().filter(|f| f.0.dot(d) > 0.5).map(|f| (if f.0.z != 0.0 { 0 } else if f.0.y != 0.0 { 1 } else { 2 }, f.3.label())).collect();
    names.sort();
    names.into_iter().map(|n| n.1).collect::<Vec<_>>().join(" ")
}

fn request(d: Vec3) -> ViewRequest {
    match FACES.iter().find(|f| f.0 == d) {
        Some(f) => ViewRequest::Std(f.3),
        None => ViewRequest::From(d),
    }
}

#[derive(PartialEq)]
enum Kind {
    /// On the far side, seen through the glass.
    Far,
    Near,
    /// A side that cannot be seen, beside the cube.
    Beside,
}

struct Piece {
    dir: Vec3,
    outline: Vec<Pos2>,
    kind: Kind,
}

/// The cube on the screen, seen as the model is, `h` from its middle to a face.
fn pieces(rot: Quat, c: Pos2, h: f32) -> Vec<Piece> {
    let inv = rot.inverse();
    let screen = |v: Vec3| {
        let q = inv * v;
        let k = h * EYE / (EYE - q.z);
        c + vec2(q.x, -q.y) * k
    };
    let (mut far, mut near) = (vec![], vec![]);
    for (dir, outline) in parts() {
        let seen = (Vec3::Z * EYE - inv * outline[0]).dot(inv * dir.normalize()) > 0.02;
        let p = Piece { dir, outline: outline.into_iter().map(screen).collect(), kind: if seen { Kind::Near } else { Kind::Far } };
        if seen { near.push(p) } else { far.push(p) }
    }
    let mut beside = vec![];
    for f in FACES {
        let n = inv * f.0;
        // Seen well enough on the cube, or right behind it.
        if n.z > 0.2 || n.truncate().length() < 0.25 {
            continue;
        }
        let s = vec2(n.x, -n.y).normalized();
        let t = vec2(-s.y, s.x);
        let edge = near.iter().flat_map(|p| &p.outline).map(|p| (*p - c).dot(s)).fold(0.0, f32::max);
        let at = |out: f32, side: f32| c + s * (edge + out * h) + t * (side * h);
        beside.push(Piece { dir: f.0, outline: vec![at(0.06, -0.6), at(0.06, 0.6), at(0.3, 0.38), at(0.3, -0.38)], kind: Kind::Beside });
    }
    far.append(&mut near);
    far.append(&mut beside);
    far
}

/// From the middle of the cube to a face, to have a model this large inside:
/// its corners come to the cut corners of the cube.
const ROOM: f32 = 1.25;

/// The largest the cube may be in this view.
fn most(vp: egui::Rect) -> f32 {
    vp.width().min(vp.height()) / 2.0 / REACH
}

/// What the view was before it went back to make room for the cube, and the
/// scale it was given.
#[derive(Clone, Copy)]
struct Before {
    target: Vec3,
    rot: Quat,
    scale: f32,
    given: f32,
}

/// When it opens, the view goes back until the cube has room around the
/// model; closed with nothing chosen, the view is again what it was.
fn make_room(ctx: &egui::Context, vp: egui::Rect, vi: &ViewInfo, cad: &mut Cad, open: bool) {
    let id = egui::Id::new("view_selector_open");
    let was = ctx.data_mut(|d| d.get_temp::<bool>(id).unwrap_or(false));
    if was == open {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, open));
    let kept = egui::Id::new("view_selector_before");
    let before = ctx.data_mut(|d| {
        let b = d.get_temp::<Before>(kept);
        d.remove::<Before>(kept);
        b
    });
    if !open {
        if let Some(b) = before.filter(|b| cad.view_requests.is_empty() && b.rot.dot(vi.rot).abs() > 0.99999 && (vi.scale / b.given - 1.0).abs() < 0.01) {
            cad.view_requests.push(ViewRequest::Saved(b.target, b.rot, b.scale));
        }
        return;
    }
    let Some((lo, hi)) = usable_box(cad.out.bbox) else { return };
    let given = (hi - lo).max_element() / 2.0 * ROOM / most(vp).max(1.0);
    if given > vi.scale * 1.01 {
        ctx.data_mut(|d| d.insert_temp(kept, Before { target: vi.target, rot: vi.rot, scale: vi.scale, given }));
        cad.view_requests.push(ViewRequest::Saved((lo + hi) / 2.0, vi.rot, given));
    }
}

/// Where the cube is and how large: around the model, and all of it in the view.
fn place(cad: &Cad, vp: egui::Rect, vi: &ViewInfo) -> (Pos2, f32) {
    let most = most(vp);
    let (mut c, mut h) = (vp.center(), most);
    if let Some((lo, hi)) = usable_box(cad.out.bbox) {
        let p = vi.to_screen((lo + hi) / 2.0);
        c = pos2(p.x, p.y);
        h = ((hi - lo).max_element() / 2.0 / vi.scale.max(1e-9) * ROOM).clamp(most.min(110.0), most);
    }
    if !c.is_finite() {
        c = vp.center();
    }
    (c.clamp(vp.min + egui::Vec2::splat(h * REACH), vp.max - egui::Vec2::splat(h * REACH)), h)
}

/// Whether the View Selector is on the screen.
pub fn shown(cad: &Cad) -> bool {
    cad.view_selector || cad.orientation_popup && crate::prefs::get().view_selector
}

/// Closes the Orientation window and the View Selector.
pub fn close(cad: &mut Cad) {
    cad.orientation_popup = false;
    cad.view_selector = false;
}

/// Draws it and sees to a click on it. `free`: the pointer is in the view,
/// and nothing lies over it there. Whether the pointer is on the cube is
/// returned: the model behind is then not picked, though the view still turns.
pub fn show(ctx: &egui::Context, painter: &egui::Painter, vp: egui::Rect, vi: &ViewInfo, cad: &mut Cad, free: bool) -> bool {
    let open = shown(cad) && vp.width() >= 200.0 && vp.height() >= 200.0;
    make_room(ctx, vp, vi, cad, open);
    if !open {
        return false;
    }
    let (c, h) = place(cad, vp, vi);
    let all = pieces(vi.rot, c, h);
    let pos = ctx.pointer_latest_pos().filter(|_| free);
    let hot = pos.and_then(|q| all.iter().rposition(|p| p.kind != Kind::Far && inside(&p.outline, q)));
    let dark = crate::looks::dark_view(cad);
    let line = if dark { Color32::from_rgb(200, 206, 216) } else { Color32::from_rgb(70, 76, 88) };
    for (i, p) in all.iter().enumerate() {
        let (fill, stroke) = match p.kind {
            _ if hot == Some(i) => (Color32::from_rgba_unmultiplied(70, 150, 230, 120), Stroke::new(1.5, Color32::from_rgb(30, 110, 200))),
            Kind::Far => (Color32::TRANSPARENT, Stroke::new(0.7, line.gamma_multiply(0.45))),
            Kind::Near => (Color32::from_rgba_unmultiplied(255, 255, 255, if dark { 22 } else { 84 }), Stroke::new(1.3, line)),
            Kind::Beside => (Color32::from_rgba_unmultiplied(150, 156, 168, 170), Stroke::new(1.0, line)),
        };
        painter.add(egui::Shape::convex_polygon(p.outline.clone(), fill, stroke));
    }
    let Some(i) = hot else { return false };
    let dir = all[i].dir;
    if let Some(q) = pos {
        let text = painter.layout_no_wrap(name(dir), FontId::proportional(12.0), Color32::from_rgb(30, 34, 42));
        let r = Align2::LEFT_TOP.anchor_size(q + vec2(16.0, 18.0), text.size());
        painter.rect(r.expand2(vec2(6.0, 3.0)), 3.0, Color32::from_rgb(250, 250, 251), Stroke::new(1.0, Color32::from_rgb(150, 156, 168)), egui::StrokeKind::Outside);
        painter.galley(r.min, text, Color32::BLACK);
    }
    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    if ctx.input(|i| i.pointer.primary_clicked()) {
        cad.view_requests.push(request(dir));
        ctx.data_mut(|d| d.remove::<Before>(egui::Id::new("view_selector_before")));
        close(cad);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cube_and_its_views() {
        // Six faces, twelve edges and eight corners, each flat and looked at
        // from where it faces.
        let all = parts();
        let count = |n: f32| all.iter().filter(|p| p.0.length_squared() == n).count();
        assert_eq!((count(1.0), count(2.0), count(3.0)), (6, 12, 8));
        for (d, o) in &all {
            let n = (o[1] - o[0]).cross(o[2] - o[0]).normalize();
            assert!(n.dot(d.normalize()).abs() > 0.999, "{d}");
            assert!(o.iter().all(|p| (*p - o[0]).dot(n).abs() < 1e-5), "{d}");
            let rot = match request(*d) {
                ViewRequest::Std(v) => v.rotation(),
                ViewRequest::From(d) => crate::camera::from_side(d),
                _ => panic!(),
            };
            assert!((rot * Vec3::NEG_Z).dot(-d.normalize()) > 0.999, "{d}");
        }
        assert!(crate::camera::from_side(Vec3::ONE).dot(StdView::Isometric.rotation()).abs() > 0.99999);
        assert_eq!(name(Vec3::new(-1.0, 1.0, 1.0)), "Front Top Left");
        assert_eq!(name(Vec3::ONE), "Isometric");
    }

    #[test]
    fn hidden_sides_stand_beside_it() {
        let c = pos2(400.0, 300.0);
        for d in parts().into_iter().map(|p| p.0) {
            let all = pieces(crate::camera::from_side(if d.x == 0.0 && d.z == 0.0 { d + Vec3::Z * 1e-3 } else { d }), c, 100.0);
            let beside: Vec<&Piece> = all.iter().filter(|p| p.kind == Kind::Beside).collect();
            // From a face the four around it, from an edge the two at its
            // ends and the two behind, from a corner the three behind.
            assert_eq!(beside.len(), if d.length_squared() == 3.0 { 3 } else { 4 }, "{d}");
            // All in reach, and no two parts at the same place.
            assert!(all.iter().flat_map(|p| &p.outline).all(|p| (p.x - c.x).abs().max((p.y - c.y).abs()) <= 100.0 * REACH), "{d}");
            let near: Vec<&Piece> = all.iter().filter(|p| p.kind != Kind::Far).collect();
            for x in (0..80).map(|i| i as f32 * 5.0 + 201.3) {
                for y in (0..80).map(|i| i as f32 * 5.0 + 101.7) {
                    assert!(near.iter().filter(|p| inside(&p.outline, pos2(x, y))).count() <= 1, "{d} {x} {y}");
                }
            }
            // The middle is the part looked at.
            assert!(inside(&near.iter().find(|p| p.dir == d).unwrap().outline, c), "{d}");
        }
    }
}
