//! The CAM tab's buttons, the operation tree, and the panels.

use super::report;
use super::show::sign;
use super::{Edit, NOTE, What, accept, ask, cam, cam_or_new, change, clock, edit, fresh, new_op, new_setup, new_tool, plan_usual, save};
use crate::icons::{Badge, Icon, icon_button};
use crate::state::Cad;
use crate::ui::{combo, group_opt, num_field, pm_header, sel_box, tree_row};
use bevy_egui::egui::{self, Color32, Rect, Stroke, pos2, vec2};
use mendy_document::cam::{Coolant, Copies, Entry, HoldKind, Op, OpKind, Pattern, Post, Rotary, SetupKind, Side, Stock, Stuff, ToolKind};
use mendy_document::simulation::Toward;

const RED: Color32 = Color32::from_rgb(170, 20, 20);
const PALE_RED: Color32 = Color32::from_rgb(253, 236, 234);

/// The picture of an operation, by the ways it goes. 20 by 20.
fn picture(p: &egui::Painter, r: Rect, k: OpKind) {
    let at = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let blue = Stroke::new((r.width() / 13.0).max(1.2), Color32::from_rgb(20, 90, 215));
    let edge = Stroke::new(1.0, Color32::from_rgb(95, 104, 118));
    let grey = Color32::from_rgb(196, 203, 213);
    let box_ = |a: (f32, f32), b: (f32, f32)| { p.rect(Rect::from_min_max(at(a.0, a.1), at(b.0, b.1)), 1.0, grey, edge, egui::StrokeKind::Inside); };
    let line = |l: &[(f32, f32)]| { p.add(egui::Shape::line(l.iter().map(|q| at(q.0, q.1)).collect(), blue)); };
    let curve = |f: &dyn Fn(f32) -> (f32, f32)| { p.add(egui::Shape::line((0..=28).map(|i| { let q = f(i as f32 / 28.0); at(q.0, q.1) }).collect(), blue)); };
    let dome = || { p.add(egui::Shape::convex_polygon((0..=14).map(|i| { let a = i as f32 / 14.0 * std::f32::consts::PI; at(0.5 + 0.42 * a.cos(), 0.9 - 0.6 * a.sin()) }).collect(), grey, edge)); };
    match k {
        OpKind::Face => { box_((0.08, 0.3), (0.92, 0.9)); line(&[(0.02, 0.2), (0.98, 0.2), (0.98, 0.45), (0.02, 0.45), (0.02, 0.7), (0.98, 0.7)]); }
        OpKind::Pocket => { box_((0.05, 0.05), (0.95, 0.95)); line(&[(0.2, 0.2), (0.8, 0.2), (0.8, 0.8), (0.2, 0.8), (0.2, 0.2)]); line(&[(0.38, 0.38), (0.62, 0.38), (0.62, 0.62), (0.38, 0.62), (0.38, 0.38)]); }
        OpKind::Contour => { box_((0.25, 0.25), (0.75, 0.75)); line(&[(0.12, 0.12), (0.88, 0.12), (0.88, 0.88), (0.12, 0.88), (0.12, 0.12)]); }
        OpKind::Drill => { box_((0.05, 0.45), (0.95, 0.95)); line(&[(0.5, 0.05), (0.5, 0.8)]); line(&[(0.36, 0.64), (0.5, 0.82), (0.64, 0.64)]); }
        OpKind::Chamfer => { p.add(egui::Shape::convex_polygon(vec![at(0.05, 0.95), at(0.05, 0.4), at(0.55, 0.4), at(0.8, 0.65), at(0.8, 0.95)], grey, edge)); line(&[(0.5, 0.25), (0.95, 0.7)]); }
        OpKind::ThreadMill | OpKind::TurnThread => { box_((0.3, 0.05), (0.7, 0.95)); for i in 0..4 { let y = 0.2 + i as f32 * 0.2; line(&[(0.2, y + 0.06), (0.8, y - 0.06)]); } }
        OpKind::Engrave => { box_((0.05, 0.05), (0.95, 0.95)); curve(&|t| (0.18 + 0.64 * t, 0.5 + 0.2 * (t * 9.0).sin())); }
        OpKind::VCarve => { box_((0.05, 0.05), (0.95, 0.95)); line(&[(0.22, 0.25), (0.5, 0.8), (0.78, 0.25)]); }
        OpKind::Rough => { dome(); line(&[(0.02, 0.3), (0.98, 0.3)]); line(&[(0.02, 0.5), (0.18, 0.5)]); line(&[(0.82, 0.5), (0.98, 0.5)]); line(&[(0.0, 0.7), (0.08, 0.7)]); line(&[(0.92, 0.7), (1.0, 0.7)]); }
        OpKind::Parallel => { dome(); for i in 0..4 { let d = i as f32 * 0.12; curve(&move |t| { let a = t * std::f32::consts::PI; (0.5 - 0.42 * a.cos(), 0.98 - d - (0.6 - d) * a.sin()) }); } }
        OpKind::Waterline => { dome(); for y in [0.45f32, 0.6, 0.75] { let w = 0.42 * (1.0 - ((0.9 - y) / 0.6).powi(2)).max(0.0).sqrt(); line(&[(0.5 - w, y), (0.5 + w, y)]); } }
        OpKind::Scallop => { dome(); for k in [0.4f32, 0.7, 1.0] { curve(&move |t| { let a = t * std::f32::consts::PI; (0.5 - 0.42 * k * a.cos(), 0.9 - 0.6 * k * a.sin()) }); } }
        OpKind::Radial => for i in 0..8 { let a = i as f32 / 8.0 * std::f32::consts::TAU; line(&[(0.5 + 0.12 * a.cos(), 0.5 + 0.12 * a.sin()), (0.5 + 0.45 * a.cos(), 0.5 + 0.45 * a.sin())]); },
        OpKind::Spiral => curve(&|t| { let a = t * 15.0; (0.5 + 0.45 * t * a.cos(), 0.5 + 0.45 * t * a.sin()) }),
        OpKind::HelixBore => { box_((0.05, 0.05), (0.95, 0.95)); p.circle(at(0.5, 0.5), r.width() * 0.36, Color32::WHITE, edge); curve(&|t| { let a = t * 13.5; let k = 0.12 + 0.16 * t; (0.5 + k * a.cos(), 0.5 + k * a.sin()) }); }
        OpKind::FlatArea => { p.add(egui::Shape::convex_polygon(vec![at(0.02, 0.95), at(0.02, 0.7), at(0.98, 0.7), at(0.98, 0.95)], grey, edge)); box_((0.32, 0.4), (0.68, 0.7)); line(&[(0.02, 0.62), (0.26, 0.62)]); line(&[(0.74, 0.62), (0.98, 0.62)]); line(&[(0.32, 0.32), (0.68, 0.32)]); }
        OpKind::Pencil => { p.add(egui::Shape::line(vec![at(0.05, 0.1), at(0.05, 0.95), at(0.95, 0.95)], edge)); p.circle(at(0.29, 0.71), r.width() * 0.24, grey, edge); line(&[(0.12, 0.88), (0.6, 0.4)]); }
        OpKind::Project => { dome(); curve(&|t| (0.22 + 0.56 * t, 0.62 - 0.22 * (t * std::f32::consts::PI).sin() + 0.06 * (t * 18.0).sin())); }
        OpKind::SlotMill => { box_((0.02, 0.05), (0.98, 0.95)); p.add(egui::Shape::convex_polygon((0..=20).map(|i| { let a = (i % 11) as f32 / 10.0 * std::f32::consts::PI + if i > 10 { std::f32::consts::PI * 1.5 } else { std::f32::consts::FRAC_PI_2 }; at(if i > 10 { 0.72 } else { 0.28 } + 0.2 * a.cos(), 0.5 + 0.2 * a.sin()) }).collect(), Color32::WHITE, edge)); for i in 0..4 { let x = 0.3 + i as f32 * 0.13; curve(&move |t| { let a = (t - 0.5) * std::f32::consts::PI; (x + 0.13 * a.cos(), 0.5 + 0.13 * a.sin()) }); } }
        OpKind::PeelMill => { box_((0.02, 0.05), (0.98, 0.25)); box_((0.02, 0.75), (0.98, 0.95)); for i in 0..4 { let x = 0.1 + i as f32 * 0.2; curve(&move |t| { let a = (t - 0.5) * std::f32::consts::PI; (x + 0.18 * a.cos(), 0.5 + 0.18 * a.sin()) }); } }
        OpKind::Swarf => { p.add(egui::Shape::convex_polygon(vec![at(0.02, 0.95), at(0.02, 0.3), at(0.42, 0.3), at(0.62, 0.95)], grey, edge)); p.add(egui::Shape::convex_polygon(vec![at(0.65, 0.95), at(0.4, 0.13), at(0.62, 0.06), at(0.87, 0.88)], Color32::from_rgb(235, 195, 80), edge)); line(&[(0.51, 0.09), (0.44, -0.02)]); }
        k => {
            // A turned shape above its axis.
            let l = |y: f32| p.add(egui::Shape::dashed_line(&[at(0.0, y), at(1.0, y)], edge, 3.0, 2.0));
            box_((0.05, 0.35), (0.75, 0.95));
            l(0.95);
            match k {
                OpKind::TurnFace => line(&[(0.85, 0.2), (0.85, 0.92)]),
                OpKind::TurnRough => { line(&[(0.98, 0.1), (0.2, 0.1)]); line(&[(0.98, 0.25), (0.2, 0.25)]); }
                OpKind::TurnFinish => line(&[(0.98, 0.3), (0.05, 0.3)]),
                OpKind::Groove => line(&[(0.4, 0.05), (0.4, 0.6)]),
                OpKind::CutOff => line(&[(0.15, 0.05), (0.15, 0.92)]),
                OpKind::BoreRough => { line(&[(0.98, 0.7), (0.3, 0.7)]); line(&[(0.98, 0.82), (0.3, 0.82)]); }
                _ => line(&[(0.98, 0.72), (0.3, 0.72)]),
            }
        }
    }
}

fn button(ui: &mut egui::Ui, label: &str, enabled: bool, tip: &str, big: f32, draw: impl FnOnce(&egui::Painter, Rect)) -> egui::Response {
    let r = icon_button(ui, Icon::Blank, big, Some(label), false, enabled, tip);
    let c = pos2(r.rect.center().x, r.rect.top() + 3.0 + big / 2.0);
    let mut p = ui.painter().clone();
    if !enabled {
        p.set_opacity(0.35);
    }
    draw(&p, Rect::from_center_size(c, egui::Vec2::splat(big * 0.86)));
    r
}

fn row(ui: &mut egui::Ui, name: &str, draw: impl FnOnce(&egui::Painter, Rect)) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(200.0, 24.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 2.0, Color32::from_rgb(229, 241, 251));
    }
    draw(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(17.0, 17.0)));
    ui.painter().text(pos2(r.left() + 30.0, r.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), Color32::from_rgb(20, 20, 20));
    resp
}

const FLAT: [OpKind; 11] = [OpKind::Face, OpKind::Pocket, OpKind::SlotMill, OpKind::PeelMill, OpKind::Contour, OpKind::Drill, OpKind::HelixBore, OpKind::Chamfer, OpKind::ThreadMill, OpKind::Engrave, OpKind::VCarve];
const FORM: [OpKind; 9] = [OpKind::Rough, OpKind::FlatArea, OpKind::Waterline, OpKind::Parallel, OpKind::Scallop, OpKind::Radial, OpKind::Spiral, OpKind::Pencil, OpKind::Project];

/// Those whose tool can lean along the shape.
const LEAN: [OpKind; 4] = [OpKind::Parallel, OpKind::Scallop, OpKind::Waterline, OpKind::Pencil];

fn op_menu(ui: &mut egui::Ui, cad: &mut Cad, list: &[OpKind]) {
    let round = open_round(cad);
    for k in list.iter().filter(|k| !round || k.round()) {
        if row(ui, k.name(), |p, r| picture(p, r, *k)).on_hover_text(k.about()).clicked() {
            new_op(cad, *k);
            ui.close();
        }
    }
}

fn lean_menu(ui: &mut egui::Ui, cad: &mut Cad) {
    if row(ui, OpKind::Swarf.name(), |p, r| picture(p, r, OpKind::Swarf)).on_hover_text(OpKind::Swarf.about()).clicked() {
        new_op(cad, OpKind::Swarf);
        ui.close();
    }
    for k in LEAN {
        if row(ui, &format!("{}, Leaning", k.name()), |p, r| picture(p, r, k)).on_hover_text(format!("{} The ball stays where it is, and the tool leans with the shape: it can be shorter, and does not rub with its tip.", k.about())).clicked() {
            super::new_leaning(cad, k);
            ui.close();
        }
    }
}

fn open_round(cad: &Cad) -> bool {
    cam(cad).and_then(|c| c.setups.get(cad.cam.open)).is_some_and(|s| s.round)
}

fn tool_menu(ui: &mut egui::Ui, cad: &mut Cad) {
    if ui.button("From the Tool Library...").on_hover_text("Tools that are at hand for every part").clicked() {
        cad.cam.shelf.open = true;
        ui.close();
    }
    ui.separator();
    let lathe = open_kind(cad) == Some(SetupKind::Lathe);
    for k in ToolKind::ALL.into_iter().filter(|k| k.lathe() == lathe || lathe && *k == ToolKind::Drill) {
        if row(ui, k.name(), |p, r| sign(p, r, k)).clicked() {
            new_tool(cad, k);
            ui.close();
        }
    }
}

fn open_kind(cad: &Cad) -> Option<SetupKind> {
    cam(cad)?.setups.get(cad.cam.open).map(|s| s.kind)
}

pub fn ribbon(ui: &mut egui::Ui, cad: &mut Cad, big: f32) {
    let free = cad.pm.is_none() && cad.sketch.is_none() && cad.cam.edit.is_none() && !cad.cam.busy() && !cad.in_assembly();
    if icon_button(ui, Icon::Perf, big, Some("Define\nMachine"), false, free, "The machine's control (post), its speeds, and what is cut.").clicked() {
        edit(cad, What::Machine);
    }
    let r = button(ui, "New\nTool", free, "A cutter for the tool library of this part.", big, |p, r| sign(p, r, ToolKind::EndMill));
    if free {
        egui::Popup::menu(&r).show(|ui| tool_menu(ui, cad));
    }
    ui.separator();
    let r = icon_button(ui, Icon::Badged(&Icon::Origin, Badge::Plus), big, Some("Setup"), false, free, "How the part lies in the machine: which side is up, its zero, and the stock.");
    if free {
        egui::Popup::menu(&r).show(|ui| {
            if ui.button("Mill Setup").on_hover_text("The part stands still, the tool turns.").clicked() {
                new_setup(cad, SetupKind::Mill);
                ui.close();
            }
            for (i, n) in cam(cad).map(|c| c.setups.iter().enumerate().filter(|s| s.1.kind == SetupKind::Mill).map(|(i, s)| (i, s.name.clone())).collect::<Vec<_>>()).unwrap_or_default() {
                if ui.button(format!("Opposite Side of {n}")).on_hover_text("The part turned over. It goes on with what the setup before leaves.").clicked() {
                    super::new_opposite(cad, i);
                    ui.close();
                }
            }
            if ui.button("Mill Setup in a Rotary Axis").on_hover_text("4 axis: the part turns about an axis that lies, and is cut all round, turning while it is cut.").clicked() {
                super::new_round(cad);
                ui.close();
            }
            if ui.button("Turn Setup").on_hover_text("A lathe: the part turns about the axis of a round face.").clicked() {
                new_setup(cad, SetupKind::Lathe);
                ui.close();
            }
        });
    }
    let kind = open_kind(cad);
    let round = open_round(cad);
    let can = free && kind.is_some() && !round;
    let r = button(ui, "Fixture", can, "What holds the stock: a vise, clamps, screws; on a lathe the chuck. The toolpaths go around them, and the check tells if a tool touches one.", big, |p, r| hold_sign(p, r, HoldKind::Vise));
    if can {
        egui::Popup::menu(&r).show(|ui| for k in if kind == Some(SetupKind::Lathe) { &HoldKind::LATHE[..] } else { &HoldKind::MILL[..] } {
            if ui.button(k.name()).on_hover_text(k.about()).clicked() {
                super::new_hold(cad, *k);
                ui.close();
            }
        });
    }
    let mill = free && kind == Some(SetupKind::Mill);
    let any = kind.is_some_and(|_| cam(cad).is_some_and(|c| c.setups[cad.cam.open].ops.iter().any(|o| !o.suppressed)));
    let plan = free && !cam(cad).and_then(|c| c.setups.get(cad.cam.open)).is_some_and(|s| !s.ops.is_empty());
    if icon_button(ui, Icon::Badged(&Icon::Folder, Badge::Plus), big, Some("Generate\nOperation Plan"), false, plan, "The usual operations for this part, to begin with: what is cleared, finished and drilled. Look at each of them.").clicked() {
        plan_usual(cad);
    }
    ui.separator();
    if kind == Some(SetupKind::Lathe) {
        let r = button(ui, "Turn\nOperations", free, "What is cut on the lathe.", big, |p, r| picture(p, r, OpKind::TurnRough));
        if free {
            egui::Popup::menu(&r).show(|ui| op_menu(ui, cad, &OpKind::LATHE));
        }
    } else {
        let r = button(ui, "2.5 Axis Mill\nOperations", mill, "Flat floors, straight walls, holes and letters.", big, |p, r| picture(p, r, OpKind::Pocket));
        if mill {
            egui::Popup::menu(&r).show(|ui| op_menu(ui, cad, &FLAT));
        }
        let r = button(ui, "3 Axis Mill\nOperations", mill, "Shapes that are not flat.", big, |p, r| picture(p, r, OpKind::Scallop));
        if mill {
            egui::Popup::menu(&r).show(|ui| op_menu(ui, cad, &FORM));
        }
        let r = button(ui, "5 Axis Mill\nOperations", mill && !round, "The tool leans while it cuts: for a machine with a table that tilts and turns.", big, |p, r| picture(p, r, OpKind::Swarf));
        if mill && !round {
            egui::Popup::menu(&r).show(|ui| lean_menu(ui, cad));
        }
    }
    ui.separator();
    if button(ui, "Generate\nToolpath", free && any, "Plans the ways of the tools for this setup, and tries them out against the part.", big, |p, r| {
        picture(p, Rect::from_min_size(r.min, r.size() * 0.8), OpKind::Contour);
        let c = r.right_bottom() - vec2(7.0, 7.0);
        p.add(egui::Shape::convex_polygon(vec![c + vec2(-6.0, -7.0), c + vec2(7.0, 0.0), c + vec2(-6.0, 7.0)], Color32::from_rgb(30, 150, 60), Stroke::NONE));
    }).clicked() {
        let i = cad.cam.open;
        ask(cad, i);
    }
    let there = cad.cam.result().is_some() && !cad.cam.busy() && cad.cam.edit.is_none();
    if icon_button(ui, Icon::Badged(&Icon::Part, Badge::Eye), big, Some("Simulate\nToolpath"), cad.cam.stock, there, "Shows the stock as it is cut, step by step.").clicked() {
        simulate(cad, !cad.cam.stock);
    }
    let good = there && cad.cam.result().is_some_and(|d| !d.bad());
    if icon_button(ui, Icon::Save, big, Some("Post\nProcess"), false, good, "Writes the G-code for the machine that is set. Not while something is wrong with the toolpaths.").clicked() {
        save(cad);
    }
    let some = free && kind.is_some();
    let r = icon_button(ui, Icon::Table, big, Some("Job\nReport"), false, some, "A sheet for each setup, to print: how the part stands, its zero, what holds it, and the tools of each program.");
    if some {
        egui::Popup::menu(&r).show(|ui| {
            let (i, all) = (cad.cam.open, cam(cad).map_or(0, |c| c.setups.len()));
            let name = cam(cad).map_or(String::new(), |c| c.setups[i].name.clone());
            if ui.button(format!("Print {name}...")).clicked() {
                report::print(cad, Some(i));
                ui.close();
            }
            if all > 1 && ui.button(format!("Print All {all} Setups...")).clicked() {
                report::print(cad, None);
                ui.close();
            }
            if ui.button("Save as PDF...").on_hover_text("All setups in one file").clicked() {
                report::save(cad, None);
                ui.close();
            }
        });
    }
    ui.separator();
    if icon_button(ui, Icon::Part, big, Some("Show\nModel"), false, there && (cad.cam.lines || cad.cam.stock), "Puts the toolpaths away and shows the model alone.").clicked() {
        cad.cam.hide();
    }
}

fn simulate(cad: &mut Cad, on: bool) {
    let all = cad.cam.result().map_or(0, |d| d.trial.bits.len());
    let c = &mut cad.cam;
    c.stock = on;
    c.play = false;
    (c.at, c.part, c.rest) = (all, 0.0, 0.0);
    c.lines = !on;
    if c.speed == 0.0 {
        c.speed = 20.0;
    }
    c.version += 1;
}

fn bad_box(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new().fill(PALE_RED).inner_margin(6.0).outer_margin(6.0).show(ui, |ui| ui.colored_label(RED, text));
}

/// The operation tree, below the features.
pub fn tree(ui: &mut egui::Ui, cad: &mut Cad) {
    ui.spacing_mut().item_spacing.y = 1.0;
    if cad.in_assembly() {
        ui.label(egui::RichText::new("CAM is for parts: open the part itself.").weak());
        return;
    }
    egui::Frame::new().fill(Color32::from_rgb(255, 240, 205)).inner_margin(6.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new("EXPERIMENTAL").strong().size(11.5).color(Color32::from_rgb(150, 85, 0))).on_hover_text(NOTE);
        ui.label(egui::RichText::new(NOTE).size(11.0).color(Color32::from_rgb(90, 55, 0)));
    });
    let c = cam_or_new(cad);
    let busy = cad.cam.busy() || cad.cam.edit.is_some();
    let r = tree_row(ui, Icon::Perf, &format!("Machine [{}, {}]", c.machine.post.name(), c.stuff.name()), 0.0, false, false, false, false);
    if r.on_hover_text("Double-click to change it.").double_clicked() && !busy {
        edit(cad, What::Machine);
    }
    tools(ui, cad, &c, busy);
    if c.setups.is_empty() {
        ui.add_space(6.0);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| {
            ui.label(egui::RichText::new("No setup yet. Choose Setup, or Generate Operation Plan for a beginning.").weak());
        });
    }
    let mut act: Option<(What, u8)> = None;
    // Where an operation can be let go: so high, before which one.
    let mut places: Vec<(f32, (usize, usize))> = vec![];
    for (i, s) in c.setups.iter().enumerate() {
        let open = i == cad.cam.open;
        if rename(ui, cad, What::Setup(i)) {
            continue;
        }
        let done = cad.cam.done.iter().find(|d| d.setup == i).cloned();
        let old = done.as_ref().is_some_and(|d| !fresh(cad, d));
        let fold = egui::Id::new(("cam_fold", &s.name));
        let mut folded = ui.ctx().data(|d| d.get_temp::<bool>(fold)).unwrap_or(false);
        let time = done.as_ref().filter(|d| !old && !d.bad()).map(|d| clock(d.minutes()));
        let r = group_row(ui, report::side(cad, s), &format!("{} [G{}]", s.name, 53 + s.offset.clamp(1, 6)), time.as_deref(), open, folded);
        if r.clicked() && r.interact_pointer_pos().is_some_and(|q| q.x < r.rect.left() + 20.0) {
            folded = !folded;
            ui.ctx().data_mut(|d| d.insert_temp(fold, folded));
        } else if r.double_clicked() && !busy {
            act = Some((What::Setup(i), 0));
        } else if r.clicked() && !open {
            cad.cam.hide();
            cad.cam.open = i;
            cad.cam.lines = cad.cam.result().is_some();
        }
        r.context_menu(|ui| menu(ui, busy, &["Edit Definition...", "Rename", "Copy", "Delete", "Print Job Report...", "Sort Operations"], |n| act = Some((What::Setup(i), n))));
        if folded || s.ops.is_empty() {
            places.push((r.rect.bottom(), (i, s.ops.len())));
        }
        if folded {
            continue;
        }
        for (k, h) in s.holds.iter().enumerate() {
            let me = What::Hold(i, k);
            if rename(ui, cad, me) {
                continue;
            }
            let r = tree_row(ui, Icon::Blank, &h.name, 16.0, false, false, h.suppressed, false);
            hold_sign(ui.painter(), Rect::from_min_size(r.rect.min + vec2(22.0, 2.0), vec2(16.0, 16.0)), h.kind);
            if r.double_clicked() && !busy {
                act = Some((me, 0));
            }
            r.context_menu(|ui| menu(ui, busy, &["Edit Definition...", "Rename", "Copy", "Delete", if h.suppressed { "Unsuppress" } else { "Suppress" }], |n| act = Some((me, n))));
        }
        for (k, o) in s.ops.iter().enumerate() {
            let me = What::Op(i, k);
            if rename(ui, cad, me) {
                continue;
            }
            let fault = done.as_ref().filter(|_| !old).and_then(|d| d.failed.iter().find(|f| f.0 == k).map(|f| f.1.clone()).or_else(|| d.trial.problems.iter().find(|p| p.bad && d.paths[p.path].op == k).map(|p| p.text.clone())));
            let time = done.as_ref().filter(|_| !old && fault.is_none()).and_then(|d| d.paths.iter().position(|p| p.op == k).map(|p| d.trial.minutes[p]));
            let text = format!("{} [T{}{}]", o.name, o.tool, time.map_or(String::new(), |t| format!(", {}", clock(t))));
            let r = tree_row(ui, Icon::Blank, &text, 16.0, open && cad.cam.only == Some(k), false, o.suppressed || old, fault.is_some());
            picture(ui.painter(), Rect::from_min_size(r.rect.min + vec2(22.0, 2.0), vec2(16.0, 16.0)), o.kind);
            let r = match &fault { Some(f) => r.on_hover_text(f), None => r };
            places.push((r.rect.top(), (i, k)));
            if k + 1 == s.ops.len() {
                places.push((r.rect.bottom(), (i, k + 1)));
            }
            if r.drag_started_by(egui::PointerButton::Primary) && !busy {
                cad.cam.carry = Some((i, k));
            }
            if cad.cam.carry == Some((i, k)) {
                ui.painter().rect_filled(r.rect, 0.0, Color32::from_rgba_unmultiplied(30, 110, 220, 40));
            }
            if r.double_clicked() && !busy {
                act = Some((me, 0));
            } else if r.clicked() {
                cad.cam.open = i;
                cad.cam.only = if cad.cam.only == Some(k) { None } else { Some(k) };
                cad.cam.lines = cad.cam.result().is_some();
                cad.cam.version += 1;
            }
            r.context_menu(|ui| menu(ui, busy, &["Edit Definition...", "Rename", "Copy", "Delete", if o.suppressed { "Unsuppress" } else { "Suppress" }, "Move Up", "Move Down"], |n| act = Some((me, n))));
        }
    }
    if let Some(from) = cad.cam.carry {
        let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let to = at.and_then(|q| places.iter().filter(|p| (p.0 - q.y).abs() < 40.0).min_by(|a, b| (a.0 - q.y).abs().total_cmp(&(b.0 - q.y).abs())));
        if let Some((y, _)) = to {
            ui.painter().hline(ui.max_rect().x_range(), *y, Stroke::new(2.0, Color32::from_rgb(30, 110, 220)));
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if !down {
            cad.cam.carry = None;
            if let Some((_, to)) = to {
                super::move_op(cad, from, *to);
                return;
            }
        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            cad.cam.carry = None;
        }
    }
    if let Some((w, n)) = act {
        do_it(cad, w, n);
        return;
    }
    if let Some(e) = cad.cam.error.clone() {
        bad_box(ui, &e);
    }
    if let Some((what, part)) = cad.cam.progress() {
        ui.add_space(6.0);
        egui::Frame::new().inner_margin(8.0).show(ui, |ui| {
            ui.label(what);
            ui.add(egui::ProgressBar::new(part.clamp(0.0, 1.0)).desired_height(8.0));
            if ui.button("Cancel").clicked() {
                cad.cam.stop();
            }
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        return;
    }
    results(ui, cad);
}

/// The head of a setup's group: the side that is cut, then its name.
fn group_row(ui: &mut egui::Ui, side: &str, name: &str, time: Option<&str>, open: bool, folded: bool) -> egui::Response {
    ui.add_space(3.0);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, if open { Color32::from_rgb(204, 228, 247) } else if r.hovered() { Color32::from_rgb(232, 242, 252) } else { Color32::from_rgb(232, 235, 240) });
    if open {
        p.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, Color32::from_rgb(30, 110, 220));
    }
    crate::ui::triangle(&p, pos2(rect.left() + 12.0, rect.center().y), !folded);
    let (dark, gray) = (Color32::from_rgb(20, 20, 20), Color32::from_rgb(95, 100, 110));
    let y = rect.center().y;
    let a = p.text(pos2(rect.left() + 22.0, y), egui::Align2::LEFT_CENTER, side, egui::FontId::proportional(14.0), if open { Color32::from_rgb(20, 80, 165) } else { dark });
    let right = time.map_or(rect.right() - 6.0, |t| p.text(pos2(rect.right() - 6.0, y), egui::Align2::RIGHT_CENTER, t, egui::FontId::proportional(11.5), gray).left() - 6.0);
    let p = ui.painter_at(Rect::from_min_max(rect.min, pos2(right.max(a.right()), rect.bottom())));
    p.text(pos2(a.right() + 8.0, y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.0), gray);
    r.on_hover_text(format!("{side}: {name}. Double-click to change it; the triangle folds it."))
}

fn menu(ui: &mut egui::Ui, busy: bool, names: &[&str], mut hit: impl FnMut(u8)) {
    for (n, name) in names.iter().enumerate() {
        if ui.add_enabled(!busy, egui::Button::new(*name)).clicked() {
            hit(n as u8);
            ui.close();
        }
    }
}

/// The name of an entry as it is typed anew. True while it is.
fn rename(ui: &mut egui::Ui, cad: &mut Cad, w: What) -> bool {
    let Some((_, mut n)) = cad.cam.naming.take_if(|n| n.0 == w) else { return false };
    let r = ui.add(egui::TextEdit::singleline(&mut n).desired_width(f32::INFINITY));
    r.request_focus();
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if enter || r.clicked_elsewhere() {
        let n = n.trim().to_string();
        if !n.is_empty() {
            change(cad, |c| match w {
                What::Setup(i) => c.setups[i].name = n,
                What::Op(i, k) => c.setups[i].ops[k].name = n,
                What::Hold(i, k) => c.setups[i].holds[k].name = n,
                _ => {}
            });
        }
    } else if !esc {
        cad.cam.naming = Some((w, n));
    }
    true
}

fn do_it(cad: &mut Cad, w: What, n: u8) {
    // Toolpaths tell operations by their number.
    let moved = |cad: &mut Cad, setup: usize| { cad.cam.done.retain(|d| d.setup != setup); cad.cam.hide(); };
    match (w, n) {
        (w, 0) => edit(cad, w),
        (What::Setup(i), 1) => cad.cam.naming = Some((w, cam_or_new(cad).setups[i].name.clone())),
        (What::Op(i, k), 1) => cad.cam.naming = Some((w, cam_or_new(cad).setups[i].ops[k].name.clone())),
        (What::Hold(i, k), 1) => cad.cam.naming = Some((w, cam_or_new(cad).setups[i].holds[k].name.clone())),
        (What::Hold(i, k), 2) => {
            // The copy on the other side of the stock, to be moved from there.
            change(cad, |c| {
                let s = &mut c.setups[i];
                let mut h = s.holds[k].clone();
                h.name = s.fresh_hold(h.kind);
                if h.kind != HoldKind::Vise {
                    h.at = [-h.at[0], -h.at[1]];
                    h.turned = (h.turned + 180.0) % 360.0;
                }
                s.holds.insert(k + 1, h);
            });
        }
        (What::Hold(i, k), 3) => change(cad, |c| { c.setups[i].holds.remove(k); }),
        (What::Hold(i, k), _) => change(cad, |c| { let h = &mut c.setups[i].holds[k]; h.suppressed = !h.suppressed; }),
        (What::Setup(i), 2) => change(cad, |c| {
            let mut s = c.setups[i].clone();
            s.name = (1..).map(|n| format!("{} ({n})", c.setups[i].name)).find(|n| !c.setups.iter().any(|s| s.name == *n)).unwrap();
            c.setups.push(s);
        }),
        (What::Setup(i), 4) => report::print(cad, Some(i)),
        (What::Setup(i), 5) => {
            moved(cad, i);
            change(cad, |c| c.sort_ops(i));
        }
        (What::Setup(i), _) => {
            change(cad, |c| { c.setups.remove(i); });
            cad.cam.done.clear();
            cad.cam.hide();
            cad.cam.open = cad.cam.open.saturating_sub(usize::from(cad.cam.open >= i));
        }
        (What::Op(i, k), 2) => {
            moved(cad, i);
            change(cad, |c| {
                let mut o = c.setups[i].ops[k].clone();
                o.name = c.setups[i].fresh_name(o.kind);
                c.setups[i].ops.insert(k + 1, o);
            });
        }
        (What::Op(i, k), 3) => {
            moved(cad, i);
            change(cad, |c| { c.setups[i].ops.remove(k); });
        }
        (What::Op(i, k), 4) => change(cad, |c| { let o = &mut c.setups[i].ops[k]; o.suppressed = !o.suppressed; }),
        (What::Op(i, k), 5 | 6) => {
            moved(cad, i);
            change(cad, |c| {
                let l = &mut c.setups[i].ops;
                let to = if n == 5 { k.saturating_sub(1) } else { (k + 1).min(l.len() - 1) };
                l.swap(k, to);
            });
        }
        (What::Tool(i), _) => change(cad, |c| { c.tools.remove(i); }),
        _ => {}
    }
}

fn tools(ui: &mut egui::Ui, cad: &mut Cad, c: &mendy_document::cam::Cam, busy: bool) {
    let id = egui::Id::new("cam_tools");
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let r = tree_row(ui, Icon::Folder, &format!("Tools ({})", c.tools.len()), 0.0, false, false, false, false);
    crate::ui::triangle(ui.painter(), pos2(r.rect.right() - 12.0, r.rect.center().y), open);
    if r.clicked() {
        open = !open;
        ui.ctx().data_mut(|d| d.insert_temp(id, open));
    }
    if !open {
        return;
    }
    let r = tree_row(ui, Icon::Badged(&Icon::Folder, Badge::Plus), "Tool Library...", 16.0, false, false, false, false);
    if r.on_hover_text("Tools that are at hand for every part").clicked() {
        cad.cam.shelf.open = true;
    }
    let mut act = None;
    for (i, t) in c.tools.iter().enumerate() {
        let used = c.setups.iter().flat_map(|s| &s.ops).any(|o| o.tool == t.number);
        let r = tree_row(ui, Icon::Blank, &format!("T{}  {}", t.number, t.name), 16.0, false, false, !used, false);
        sign(ui.painter(), Rect::from_min_size(r.rect.min + vec2(22.0, 2.0), vec2(16.0, 16.0)), t.kind);
        if r.double_clicked() && !busy {
            act = Some(0);
        }
        r.context_menu(|ui| {
            menu(ui, busy, &["Edit Definition...", "Save to Library"], |n| act = Some(n * 2));
            if ui.add_enabled(!busy && !used, egui::Button::new("Delete")).clicked() {
                act = Some(1);
                ui.close();
            }
        });
        if act == Some(2) {
            let new = cad.cam.shelf.put(t, c.stuff);
            cad.set_status(format!("{} {} the tool library, with its speeds for {}.", t.name, if new { "is in" } else { "is renewed in" }, c.stuff.name()));
            return;
        }
        if let Some(n) = act {
            return do_it(cad, What::Tool(i), n);
        }
    }
}

fn results(ui: &mut egui::Ui, cad: &mut Cad) {
    let Some(d) = cad.cam.result().cloned() else { return };
    let old = !fresh(cad, &d);
    ui.add_space(4.0);
    tree_row(ui, Icon::Badged(&Icon::Plot, Badge::Eye), if old { "Toolpaths (out of date)" } else { "Toolpaths" }, 0.0, false, false, old, false);
    egui::Frame::new().inner_margin(8.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let name = |k: usize| d.cam.setups[d.setup].ops.get(k).map_or("", |o| &o.name).to_string();
        for (k, e) in &d.failed {
            bad_box(ui, &format!("{}: {e}", name(*k)));
        }
        for p in d.trial.problems.iter().filter(|p| p.bad) {
            bad_box(ui, &format!("{}: {}", d.paths[p.path].name, p.text));
        }
        if !d.bad() {
            egui::Frame::new().fill(Color32::from_rgb(232, 245, 233)).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(format!("Nothing was found that goes wrong. It takes about {}.", clock(d.minutes()))).strong());
            });
        }
        let (most, _) = d.off();
        if most > 0.1 {
            egui::Frame::new().fill(Color32::from_rgb(255, 243, 214)).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(format!("Up to {} is left on the part. Simulate Toolpath shows where.", crate::units::len(most))).size(12.0));
            });
        }
        ui.horizontal(|ui| {
            if ui.checkbox(&mut cad.cam.lines, "Toolpaths").changed() {
                cad.cam.version += 1;
            }
            let mut on = cad.cam.stock;
            if ui.checkbox(&mut on, "Stock").changed() {
                let lines = cad.cam.lines;
                simulate(cad, on);
                cad.cam.lines = lines || !on;
            }
        });
        if cad.cam.stock {
            player(ui, cad, &d);
        }
        for p in d.trial.problems.iter().filter(|p| !p.bad) {
            ui.label(egui::RichText::new(format!("{}: {}", d.paths[p.path].name, p.text)).size(11.5));
        }
        for (k, why) in &d.idle {
            ui.label(egui::RichText::new(format!("{}: {why}", name(*k))).weak().size(11.5));
        }
        if d.job.roll.is_some() {
            ui.label(egui::RichText::new("The tools are not checked against the chuck of the rotary axis: leave enough of the bar there.").weak().size(11.5));
        } else if d.job.holds.is_empty() {
            ui.label(egui::RichText::new("No fixture is given: nothing tells if the tool meets your vise or clamps. Add them with Fixture.").weak().size(11.5));
        }
        for p in &d.paths {
            for n in &p.notes {
                ui.label(egui::RichText::new(format!("{}: {n}", p.name)).weak().size(11.5));
            }
        }
        if ui.add_enabled(!old && !d.bad(), egui::Button::new("Show G-code...")).clicked() {
            match super::programs(cad) {
                Ok(p) => cad.cam.reading = p.into_iter().next().map(|x| (format!("G-code{}", x.tail), x.text)),
                Err(e) => cad.cam.error = Some(e),
            }
        }
    });
    if let Some((title, text)) = cad.cam.reading.clone() {
        let mut open = true;
        egui::Window::new(title).id(egui::Id::new("cam_code")).open(&mut open).default_pos(pos2(290.0, 190.0)).default_size(vec2(620.0, 480.0)).collapsible(false).show(ui.ctx(), |ui| {
            ui.label(egui::RichText::new(NOTE).size(11.5).color(Color32::from_rgb(150, 85, 0)));
            let lines: Vec<&str> = text.lines().collect();
            egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, 15.0, lines.len(), |ui, r| {
                for l in &lines[r] {
                    ui.add(egui::Label::new(egui::RichText::new(*l).monospace().size(12.0)).wrap_mode(egui::TextWrapMode::Extend));
                }
            });
        });
        if !open {
            cad.cam.reading = None;
        }
    }
}

/// Play, and where it is.
fn player(ui: &mut egui::Ui, cad: &mut Cad, d: &super::Done) {
    let all = d.trial.bits.len();
    ui.horizontal(|ui| {
        if ui.button(if cad.cam.play { "Pause" } else { "Play" }).clicked() {
            if !cad.cam.play && cad.cam.at >= all {
                (cad.cam.at, cad.cam.part, cad.cam.rest) = (0, 0.0, 0.0);
            }
            cad.cam.play = !cad.cam.play;
            cad.cam.version += 1;
        }
        for (n, s) in [("5×", 5.0), ("20×", 20.0), ("100×", 100.0), ("500×", 500.0)] {
            if ui.selectable_label(cad.cam.speed == s, n).clicked() {
                cad.cam.speed = s;
            }
        }
    });
    let mut at = cad.cam.at.min(all);
    ui.spacing_mut().slider_width = (ui.available_width() - 8.0).max(60.0);
    if ui.add(egui::Slider::new(&mut at, 0..=all).show_value(false)).changed() {
        (cad.cam.at, cad.cam.part, cad.cam.rest) = (at, 0.0, 0.0);
        cad.cam.play = false;
        cad.cam.version += 1;
    }
    if let Some(b) = d.trial.bits.get(at.min(all.saturating_sub(1))) {
        let p = &d.paths[b.path as usize];
        let to = b.from.lerp(b.to, if at >= all { 1.0 } else { cad.cam.part });
        let up = b.up[0].lerp(b.up[1], if at >= all { 1.0 } else { cad.cam.part });
        let place = match d.job.roll {
            Some(r) => format!("X{:.2} Z{:.2} {}{:.1}°", to.x, to.z, d.cam.machine.rotary.letter(), (to.y / r.r).to_degrees()),
            None => format!("X{:.2} Y{:.2} Z{:.2}{}", to.x, to.y, to.z, if up.z < 0.99999 { format!(", leans {:.0}°", up.normalize_or_zero().z.clamp(-1.0, 1.0).acos().to_degrees()) } else { String::new() }),
        };
        ui.label(egui::RichText::new(format!("{}, T{}: {place}", p.name, p.tool)).size(11.5));
    }
}

/// One of a few, by name.
fn one_of<T: Copy + PartialEq>(ui: &mut egui::Ui, id: &str, label: &str, v: &mut T, all: &[(T, &str)]) {
    ui.label(egui::RichText::new(label).size(12.5));
    combo(ui, id, all.iter().find(|a| a.0 == *v).map_or("", |a| a.1), |ui| {
        for (x, n) in all {
            ui.selectable_value(v, *x, *n);
        }
    });
}

/// A number that is not always given.
fn maybe(ui: &mut egui::Ui, label: &str, tip: &str, v: &mut Option<f64>, usual: f64, unit: &str) {
    let mut on = v.is_some();
    if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
        *v = on.then_some(usual);
    }
    if let Some(x) = v {
        num_field(ui, "Value", x, if usual > 100.0 { 10.0 } else { 0.1 }, 0.0..=1e6, unit);
    }
}

/// The PropertyManager of what is changed.
pub fn editor(ui: &mut egui::Ui, cad: &mut Cad) {
    let Some(mut e) = cad.cam.edit.take() else { return };
    let title = match e.what {
        What::Machine => "Define Machine".to_string(),
        What::Tool(i) => format!("T{} {}", e.cam.tools[i].number, e.cam.tools[i].kind.name()),
        What::Setup(i) => e.cam.setups[i].name.clone(),
        What::Op(i, k) => e.cam.setups[i].ops[k].name.clone(),
        What::Hold(i, k) => e.cam.setups[i].holds[k].name.clone(),
    };
    let at = ui.cursor().min;
    let (ok, cancel) = pm_header(ui, &title, match e.what { What::Machine => Icon::Perf, What::Setup(_) => Icon::Origin, _ => Icon::Blank });
    let sq = Rect::from_center_size(at + vec2(18.0, 15.0), vec2(20.0, 20.0));
    match e.what {
        What::Tool(i) => sign(ui.painter(), sq, e.cam.tools[i].kind),
        What::Hold(i, k) => hold_sign(ui.painter(), sq, e.cam.setups[i].holds[k].kind),
        What::Op(i, k) => picture(ui.painter(), sq, e.cam.setups[i].ops[k].kind),
        _ => {}
    }
    if let Some(w) = &e.error {
        bad_box(ui, w);
    }
    let mut look = None;
    cad.cam.shelf.ready();
    match e.what {
        What::Machine => machine(ui, &mut e),
        What::Tool(i) => tool(ui, &mut e, i),
        What::Setup(i) => setup(ui, cad, &mut e, i, &mut look),
        What::Op(i, k) => operation(ui, cad, &mut e, i, k),
        What::Hold(i, k) => fixture(ui, cad, &mut e, i, k),
    }
    if let Some(f) = look {
        cad.view_requests.push(crate::commands::ViewRequest::NormalTo(mendy_document::Frame { origin: f.at, x: f.axes.x_axis, y: f.axes.y_axis }));
    }
    cad.cam.edit = Some(e);
    if ok {
        accept(cad);
    } else if cancel {
        cad.cam.edit = None;
    }
}

fn machine(ui: &mut egui::Ui, e: &mut Edit) {
    let (was, stuff) = (e.cam.machine.clone(), e.cam.stuff);
    let m = &mut e.cam.machine;
    group_opt(ui, "Post Processor", |ui| {
        one_of(ui, "cam_post", "Control", &mut m.post, &Post::ALL.map(|p| (p, p.name())));
        one_of(ui, "cam_units", "Program units", &mut m.inch, &[(false, "Millimeters (G21)"), (true, "Inches (G20)")]);
        ui.checkbox(&mut m.changer, "Changes tools by itself").on_hover_text("Off: it stops for each tool, and GRBL gets a program for each.");
    });
    group_opt(ui, "Machine", |ui| {
        num_field(ui, "Spindle max", &mut m.max_rpm, 100.0, 1.0..=200_000.0, "rpm");
        num_field(ui, "Spindle min", &mut m.min_rpm, 100.0, 0.0..=200_000.0, "rpm");
        num_field(ui, "Feed max", &mut m.max_feed, 100.0, 1.0..=200_000.0, "mm/min");
        num_field(ui, "Rapid", &mut m.rapid, 100.0, 1.0..=200_000.0, "mm/min");
        one_of(ui, "cam_rotary", "Rotary axes", &mut m.rotary, &Rotary::ALL.map(|r| (r, r.name())));
        if m.rotary != Rotary::None {
            ui.checkbox(&mut m.reversed, "They count the other way").on_hover_text("As your machine does it: give A90 by hand and look which side comes up.");
        }
        if m.rotary.table() {
            ui.checkbox(&mut m.tcp, "The control follows the table (TCP)").on_hover_text("Fanuc G43.4, Haas G234, Sinumerik TRAORI: it keeps the end of the tool in place while the table turns. Without it the program is computed for this very table.");
            if !m.tcp {
                ui.label(egui::RichText::new("Where its two axes meet, from the zero of the setup").size(12.5));
                for (n, x) in ["X", "Y", "Z"].iter().zip(&mut m.pivot) {
                    num_field(ui, n, x, 1.0, -10_000.0..=10_000.0, "mm");
                }
                ui.label(egui::RichText::new("Only for tools that lean while they cut. Measure it with the part clamped: a wrong value cuts a wrong part.").weak().size(11.5));
            }
        }
    });
    group_opt(ui, "Stock Material", |ui| {
        one_of(ui, "cam_stuff", "It is cut from", &mut e.cam.stuff, &Stuff::ALL.map(|s| (s, s.name())));
        ui.label(egui::RichText::new("Speeds and feeds of all tools are set anew when this or the machine's limits change. They are a careful beginning, for carbide.").weak().size(11.5));
    });
    let m = e.cam.machine.clone();
    if stuff != e.cam.stuff || (was.max_rpm, was.min_rpm, was.max_feed) != (m.max_rpm, m.min_rpm, m.max_feed) {
        let s = e.cam.stuff;
        e.cam.tools.iter_mut().for_each(|t| t.suggest(s, &m));
    }
}

fn tool(ui: &mut egui::Ui, e: &mut Edit, i: usize) {
    let (stuff, m) = (e.cam.stuff, e.cam.machine.clone());
    let t = &mut e.cam.tools[i];
    let (was, named) = (t.clone(), t.name == t.title());
    let k = t.kind;
    group_opt(ui, "Tool", |ui| {
        let before = t.number;
        let mut n = t.number as f64;
        num_field(ui, "Number", &mut n, 1.0, 1.0..=999.0, "");
        t.number = n.round() as u32;
        if t.number != before {
            // (What uses it goes with it.)
            let to = t.number;
            e.cam.setups.iter_mut().flat_map(|s| &mut s.ops).filter(|o| o.tool == before).for_each(|o| o.tool = to);
        }
        ui.label(egui::RichText::new("Name").size(12.5));
        ui.add(egui::TextEdit::singleline(&mut t.name).desired_width(f32::INFINITY));
    });
    group_opt(ui, "Geometry", |ui| {
        if !matches!(k, ToolKind::Turning | ToolKind::Boring | ToolKind::Threading) {
            num_field(ui, if k == ToolKind::Grooving { "Width" } else { "Diameter" }, &mut t.diameter, 0.1, 0.05..=500.0, "mm");
        }
        if matches!(k, ToolKind::BullNose | ToolKind::Turning | ToolKind::Boring | ToolKind::FaceMill) {
            num_field(ui, if k.lathe() { "Nose radius" } else { "Corner radius" }, &mut t.corner, 0.1, 0.0..=100.0, "mm");
        }
        if matches!(k, ToolKind::Drill | ToolKind::SpotDrill | ToolKind::VBit) {
            num_field(ui, "Point angle", &mut t.angle, 1.0, 1.0..=180.0, "°");
        }
        if k == ToolKind::VBit {
            num_field(ui, "Tip diameter", &mut t.tip, 0.05, 0.0..=50.0, "mm");
        }
        if matches!(k, ToolKind::Tap | ToolKind::ThreadMill) {
            num_field(ui, "Pitch", &mut t.pitch, 0.05, 0.05..=20.0, "mm");
        }
        if !k.lathe() {
            let mut n = t.flutes as f64;
            num_field(ui, "Flutes", &mut n, 1.0, 1.0..=20.0, "");
            t.flutes = n.round() as u32;
            num_field(ui, "Flute length", &mut t.flute, 0.5, 0.1..=1000.0, "mm");
        }
        num_field(ui, "Stickout", &mut t.length, 0.5, 0.1..=1000.0, "mm");
        if !k.lathe() {
            num_field(ui, "Shank diameter", &mut t.shank, 0.5, 0.1..=500.0, "mm");
            num_field(ui, "Holder diameter", &mut t.holder, 0.5, 0.0..=1000.0, "mm");
            ui.label(egui::RichText::new("How far it stands out of its holder tells the check whether the holder meets the part.").weak().size(11.5));
        }
    });
    if (was.diameter, was.flutes, was.pitch) != (t.diameter, t.flutes, t.pitch) {
        t.suggest(stuff, &m);
        if t.length < t.flute {
            t.length = t.flute;
        }
        if was.diameter != t.diameter && (was.shank - was.diameter).abs() < 1e-9 {
            t.shank = t.diameter;
        }
    }
    group_opt(ui, "Feeds and Speeds", |ui| {
        num_field(ui, "Spindle", &mut t.rpm, 100.0, 1.0..=200_000.0, "rpm");
        num_field(ui, "Feed", &mut t.feed, 10.0, 0.1..=200_000.0, "mm/min");
        num_field(ui, "Plunge", &mut t.plunge, 10.0, 0.1..=200_000.0, "mm/min");
        if ui.button(format!("Suggest for {}", stuff.name())).clicked() {
            t.suggest(stuff, &m);
        }
    });
    if named {
        t.name = t.title();
    }
}

fn setup(ui: &mut egui::Ui, cad: &Cad, e: &mut Edit, i: usize, look: &mut Option<mendy_cam::Frame>) {
    let first = e.cam.setups[..i].iter().rev().find(|b| b.kind == SetupKind::Mill).map(|b| b.name.clone());
    let base = e.cam.setups[0].clone();
    let rotary = e.cam.machine.rotary;
    let (frame, _) = super::frame_of(cad, &e.cam, i);
    let s = &mut e.cam.setups[i];
    let lathe = s.kind == SetupKind::Lathe;
    if s.round {
        round_setup(ui, cad, e, i);
        return;
    }
    group_opt(ui, if lathe { "Axis" } else { "Orientation" }, |ui| {
        let names: Vec<String> = s.face.iter().map(|f| if crate::scene::find_face(cad, f).is_some() { "Face<1>".to_string() } else { "Face<1> (missing)".into() }).collect();
        sel_box(ui, &names, true, if lathe { "Select a round face to turn about" } else { "Select a face that looks up, or choose a side" });
        if s.face.is_some() && ui.small_button("Clear").clicked() {
            (s.face, s.flip) = (None, false);
        }
        if s.face.is_none() {
            ui.label(egui::RichText::new(if lathe { "Away from the chuck" } else { "Up, to the spindle" }).size(12.5));
            // The six sides, as the views are called.
            egui::Grid::new("cam_sides").num_columns(3).spacing(vec2(3.0, 3.0)).show(ui, |ui| {
                for (n, (name, t, r)) in [("Top", Toward::Y, false), ("Front", Toward::Z, false), ("Right", Toward::X, false), ("Bottom", Toward::Y, true), ("Back", Toward::Z, true), ("Left", Toward::X, true)].into_iter().enumerate() {
                    let axis = format!("{}{}", if r { "-" } else { "+" }, match t { Toward::X => "X", Toward::Z => "Z", _ => "Y" });
                    if ui.add_sized(vec2(62.0, 22.0), egui::Button::selectable(s.up.toward == t && s.up.reverse == r, egui::RichText::new(name).size(12.5))).on_hover_text(format!("The {} side of the part looks up ({axis})", name.to_lowercase())).clicked() {
                        (s.up.toward, s.up.reverse, s.tilt) = (t, r, [0.0; 2]);
                    }
                    if n == 2 {
                        ui.end_row();
                    }
                }
            });
        } else if lathe {
            ui.checkbox(&mut s.up.reverse, "Reverse: clamp it at the other end");
        } else {
            ui.checkbox(&mut s.flip, "The face lies on the table").on_hover_text("It looks down in place of up.");
        }
        if lathe {
            return;
        }
        ui.horizontal(|ui| {
            if ui.button("Turn over").on_hover_text("The opposite side up").clicked() {
                s.turn_over();
            }
            for (n, d) in [("-90°", -90.0), ("+90°", 90.0)] {
                if ui.button(n).on_hover_text("Turned about the spindle").clicked() {
                    s.turned = (s.turned + d).rem_euclid(360.0);
                }
            }
        });
        num_field(ui, "Rotation", &mut s.turned, 15.0, -360.0..=360.0, "°");
        ui.label(egui::RichText::new("X goes along").size(12.5));
        let edge: Vec<String> = s.along.iter().map(|_| "Edge<1>".to_string()).collect();
        sel_box(ui, &edge, true, "Select a straight edge, if X has to lie along one");
        if s.along.is_some() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.against, "Reverse X");
                if ui.small_button("Clear").clicked() {
                    (s.along, s.against) = (None, false);
                }
            });
        }
        ui.label(egui::RichText::new("Tilted, for slanted sides").size(12.5));
        num_field(ui, "About X", &mut s.tilt[0], 5.0, -180.0..=180.0, "°");
        num_field(ui, "About Y", &mut s.tilt[1], 5.0, -180.0..=180.0, "°");
        // What a table that turns has to do for it.
        if i > 0 && rotary != Rotary::None && base.kind == SetupKind::Mill {
            let first = super::axes_now(cad, &base);
            let t = match mendy_cam::post::turned(first, frame.axes, rotary) {
                _ if base.round => String::new(),
                Ok(Some([a, _])) if rotary.round() => format!("The part is turned to {}{a:.1}°.", rotary.letter()),
                Err(e) if rotary.round() => format!("{e} It is taken as clamped anew."),
                Ok(Some([a, c])) => format!("The table turns to {} {a:.1}°, C {c:.1}°.", if rotary == Rotary::Ac { "A" } else { "B" }),
                Ok(None) => String::new(),
                Err(e) => e,
            };
            ui.label(egui::RichText::new(t).weak().size(11.5));
        }
        if ui.button("Look from the spindle").clicked() {
            *look = Some(frame);
        }
    });
    group_opt(ui, "Coordinate System", |ui| {
        if !lathe {
            one_of(ui, "cam_on", "Zero is on the", &mut s.origin.stock, &[(true, "Stock"), (false, "Part")]);
            ui.label(egui::RichText::new("X and Y, seen from above").size(12.5));
            // Nine places on the top.
            let (r, resp) = ui.allocate_exact_size(vec2(84.0, 84.0), egui::Sense::click());
            let sq = r.shrink(12.0);
            ui.painter().rect(sq, 0.0, Color32::from_rgb(230, 234, 240), Stroke::new(1.0, Color32::from_rgb(120, 130, 145)), egui::StrokeKind::Middle);
            for x in -1..=1i8 {
                for y in -1..=1i8 {
                    let c = sq.center() + vec2(x as f32, -y as f32) * sq.width() / 2.0;
                    let on = (s.origin.x, s.origin.y) == (x, y);
                    ui.painter().circle(c, if on { 7.0 } else { 5.0 }, if on { Color32::from_rgb(30, 110, 220) } else { Color32::WHITE }, Stroke::new(1.0, Color32::from_rgb(90, 100, 115)));
                    if resp.clicked() && resp.interact_pointer_pos().is_some_and(|q| q.distance(c) < 14.0) {
                        (s.origin.x, s.origin.y) = (x, y);
                    }
                }
            }
        }
        one_of(ui, "cam_z", if lathe { "Zero along the axis" } else { "Z" }, &mut s.origin.z, if lathe { &[(1, "Front of the part"), (-1, "Back of the part")] } else { &[(1, "Top"), (0, "Middle"), (-1, "Bottom")] });
        let mut n = s.offset as f64;
        num_field(ui, "Work offset G54+", &mut n, 1.0, 1.0..=6.0, "");
        s.offset = n.round() as u8;
    });
    group_opt(ui, "Stock", |ui| {
        if !lathe {
            let mut is = match s.stock { Stock::Block(_) => 0, Stock::Bar(_) => 1, Stock::Before => 2 };
            let was = is;
            let rest = format!("What {} leaves", first.as_deref().unwrap_or("the setup before"));
            let ways = [(0, "A whole block"), (1, "A round bar, standing"), (2, rest.as_str())];
            one_of(ui, "cam_stock", "It begins with", &mut is, &ways[..if i > 0 { 3 } else { 2 }]);
            if was != is {
                s.stock = match is { 0 => Stock::default(), 1 => Stock::Bar([1.0, 0.0, 1.0]), _ => Stock::Before };
            }
        }
        if s.stock == Stock::Before {
            ui.label(egui::RichText::new("Its toolpaths are made first, and this setup goes on with what is left.").weak().size(11.5));
            return;
        }
        ui.label(egui::RichText::new("So much more than the part").size(12.5));
        match &mut s.stock {
            Stock::Block(m) => for (n, x) in ["X-", "X+", "Y-", "Y+", "Bottom", "Top"].iter().zip(m) {
                num_field(ui, n, x, 0.5, 0.0..=1000.0, "mm");
            },
            Stock::Bar(m) => for (n, x) in ["On the radius", if lathe { "At the chuck" } else { "Bottom" }, if lathe { "In front" } else { "Top" }].iter().zip(m) {
                num_field(ui, n, x, 0.5, 0.0..=1000.0, "mm");
            },
            Stock::Before => {}
        }
    });
    let (_, b) = super::frame_of(cad, &e.cam, i);
    let s = &mut e.cam.setups[i];
    let size = b.hi - b.lo;
    ui.horizontal_wrapped(|ui| {
        ui.add_space(12.0);
        let n = |x: f64| format!("{:.2}", x);
        ui.label(egui::RichText::new(match b.bar { Some((_, r)) => format!("Stock: Ø{} × {} mm", n(r * 2.0), n(size.z)), None => format!("Stock: {} × {} × {} mm", n(size.x), n(size.y), n(size.z)) }).strong().size(12.0));
    });
    if !lathe {
        group_opt(ui, "Heights", |ui| {
            num_field(ui, "Clearance", &mut s.clearance, 1.0, 1.0..=1000.0, "mm");
            num_field(ui, "Retract", &mut s.retract, 0.5, 0.5..=1000.0, "mm");
            ui.label(egui::RichText::new("Above the stock and all that holds it: where the tool goes about. Retract: from where it feeds.").weak().size(11.5));
        });
    }
    group_opt(ui, "Fixtures", |ui| {
        num_field(ui, "Keep away", &mut s.apart, 0.5, 0.2..=50.0, "mm");
        let l: Vec<&str> = s.holds.iter().filter(|h| !h.suppressed).map(|h| h.name.as_str()).collect();
        ui.label(egui::RichText::new(if l.is_empty() { "None yet: add a vise or clamps with Fixture on the CAM tab.".to_string() } else { l.join(", ") }).weak().size(11.5));
    });
}

/// The part in a rotary axis that lies along X.
fn round_setup(ui: &mut egui::Ui, cad: &Cad, e: &mut Edit, i: usize) {
    let letter = e.cam.machine.rotary.letter();
    let axis = e.cam.machine.rotary.round();
    let s = &mut e.cam.setups[i];
    group_opt(ui, "Axis", |ui| {
        let names: Vec<String> = s.face.iter().map(|f| if crate::scene::find_face(cad, f).is_some() { "Face<1>".to_string() } else { "Face<1> (missing)".into() }).collect();
        sel_box(ui, &names, true, "Select a round face to turn about");
        if s.face.is_some() && ui.small_button("Clear").clicked() {
            s.face = None;
        }
        if s.face.is_none() {
            ui.label(egui::RichText::new("Through the middle of the part, along").size(12.5));
            ui.horizontal(|ui| for (t, n) in [(Toward::X, "X"), (Toward::Y, "Y"), (Toward::Z, "Z")] {
                if ui.selectable_label(s.up.toward == t, n).clicked() {
                    s.up.toward = t;
                }
            });
        }
        ui.checkbox(&mut s.up.reverse, "Reverse: hold it at the other end");
        num_field(ui, &format!("{letter}0 is turned by"), &mut s.turned, 15.0, -360.0..=360.0, "°");
        if !axis {
            ui.label(egui::RichText::new("The machine has no rotary axis A or B: choose it in Define Machine.").color(RED).size(11.5));
        }
    });
    group_opt(ui, "Coordinate System", |ui| {
        one_of(ui, "cam_on", "Zero is on the", &mut s.origin.stock, &[(true, "Stock"), (false, "Part")]);
        one_of(ui, "cam_x", "X", &mut s.origin.x, &[(-1, "Held end"), (0, "Middle"), (1, "Free end")]);
        let mut top = s.origin.z > 0;
        one_of(ui, "cam_z", "Z", &mut top, &[(false, "On the axis"), (true, "Top")]);
        s.origin.z = i8::from(top);
        let mut n = s.offset as f64;
        num_field(ui, "Work offset G54+", &mut n, 1.0, 1.0..=6.0, "");
        s.offset = n.round() as u8;
    });
    group_opt(ui, "Stock", |ui| {
        ui.label(egui::RichText::new("A round bar, so much more than the part").size(12.5));
        if let Stock::Bar(m) = &mut s.stock {
            for (n, x) in ["On the radius", "At the held end", "At the free end"].iter().zip(m) {
                num_field(ui, n, x, 0.5, 0.0..=1000.0, "mm");
            }
        } else {
            s.stock = Stock::Bar([1.0, 10.0, 2.0]);
        }
    });
    group_opt(ui, "Heights", |ui| {
        num_field(ui, "Clearance", &mut s.clearance, 1.0, 1.0..=1000.0, "mm");
        num_field(ui, "Retract", &mut s.retract, 0.5, 0.5..=1000.0, "mm");
    });
    let (f, b) = super::frame_of(cad, &e.cam, i);
    if let Some(r) = f.roll {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(12.0);
            ui.label(egui::RichText::new(format!("Stock: Ø{:.2} × {:.2} mm", (b.hi.z + r.zero) * 2.0, b.hi.x - b.lo.x)).strong().size(12.0));
        });
    }
}

/// A vise, clamp, chuck...
fn fixture(ui: &mut egui::Ui, cad: &Cad, e: &mut Edit, i: usize, k: usize) {
    use HoldKind as K;
    let (_, b) = super::frame_of(cad, &e.cam, i);
    let h = &mut e.cam.setups[i].holds[k];
    ui.horizontal_wrapped(|ui| {
        ui.add_space(12.0);
        ui.label(egui::RichText::new(h.kind.about()).weak().size(11.5));
    });
    let any = -10_000.0..=10_000.0;
    let some = 0.1..=5000.0;
    group_opt(ui, "Position", |ui| match h.kind {
        K::Vise => {
            let mut across = (h.turned.rem_euclid(180.0) - 90.0).abs() < 1e-6;
            let was = across;
            one_of(ui, "cam_jaws", "The jaws press", &mut across, &[(false, "Front and back (along Y)"), (true, "Left and right (along X)")]);
            if was != across {
                h.turned = if across { 90.0 } else { 0.0 };
            }
            ui.label(egui::RichText::new("Or click an upright side of the part.").weak().size(11.5));
            num_field(ui, "Angle", &mut h.turned, 15.0, -360.0..=360.0, "°");
            num_field(ui, "Along the jaws", &mut h.at[0], 1.0, any, "mm");
            one_of(ui, "cam_grips", "They hold", &mut h.part, &[(false, "The sides of the stock"), (true, "The finished sides of the part")]);
        }
        K::Clamp | K::Screw | K::Block => {
            ui.label(egui::RichText::new("Click or drag on the stock, or give its place from the middle.").weak().size(11.5));
            num_field(ui, "X", &mut h.at[0], 1.0, any.clone(), "mm");
            num_field(ui, "Y", &mut h.at[1], 1.0, any.clone(), "mm");
            if h.kind == K::Clamp {
                one_of(ui, "cam_from", "It comes from the", &mut h.turned, &[(180.0, "Left"), (0.0, "Right"), (270.0, "Front"), (90.0, "Back")]);
            }
            if h.kind != K::Screw {
                num_field(ui, "Angle", &mut h.turned, 15.0, -360.0..=360.0, "°");
            }
            num_field(ui, "Below the top", &mut h.down, 0.5, any, "mm");
        }
        K::Chuck | K::Tailstock => { ui.label(egui::RichText::new("On the axis of the bar.").weak().size(11.5)); }
    });
    group_opt(ui, "Size", |ui| match h.kind {
        K::Vise => {
            num_field(ui, "Grip", &mut h.grip, 0.5, 0.1..=1000.0, "mm");
            ui.label(egui::RichText::new(format!("So much of the {:.1} mm is between the jaws.", b.hi.z - b.lo.z)).weak().size(11.5));
            num_field(ui, "Jaw width", &mut h.wide, 5.0, some.clone(), "mm");
            num_field(ui, "Jaw thickness", &mut h.thick, 1.0, some.clone(), "mm");
            num_field(ui, "Jaw height", &mut h.high, 1.0, some, "mm");
        }
        K::Clamp => {
            num_field(ui, "Length", &mut h.long, 5.0, some.clone(), "mm");
            num_field(ui, "Width", &mut h.wide, 1.0, some.clone(), "mm");
            num_field(ui, "Thickness", &mut h.thick, 1.0, some, "mm");
            num_field(ui, "Stud above it", &mut h.high, 1.0, 0.0..=1000.0, "mm");
        }
        K::Screw => {
            num_field(ui, "Head diameter", &mut h.wide, 0.5, some.clone(), "mm");
            num_field(ui, "Head height", &mut h.thick, 0.5, some, "mm");
        }
        K::Block => {
            num_field(ui, "Length", &mut h.long, 5.0, some.clone(), "mm");
            num_field(ui, "Width", &mut h.wide, 5.0, some.clone(), "mm");
            num_field(ui, "Height", &mut h.thick, 5.0, some, "mm");
        }
        K::Chuck => {
            num_field(ui, "Grip", &mut h.grip, 0.5, 0.1..=1000.0, "mm");
            ui.label(egui::RichText::new("From the back of the bar. What is in the jaws is not turned: give the stock more at the chuck, or turn the part around.").weak().size(11.5));
            num_field(ui, "Diameter", &mut h.wide, 5.0, some.clone(), "mm");
            num_field(ui, "Jaw height", &mut h.thick, 1.0, some, "mm");
        }
        K::Tailstock => { num_field(ui, "Diameter", &mut h.wide, 1.0, some, "mm"); }
    });
}

/// A small picture of what holds the stock.
fn hold_sign(p: &egui::Painter, r: Rect, k: HoldKind) {
    let at = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let line = Stroke::new((r.width() / 22.0).max(0.8), Color32::from_rgb(55, 65, 80));
    let bx = |x0: f32, y0: f32, x1: f32, y1: f32, c: Color32| { p.rect(Rect::from_min_max(at(x0, y0), at(x1, y1)), 0.0, c, line, egui::StrokeKind::Middle); };
    let (steel, stock, strap) = (Color32::from_rgb(140, 150, 165), Color32::from_rgb(205, 222, 240), Color32::from_rgb(235, 165, 80));
    match k {
        HoldKind::Vise => {
            bx(0.30, 0.20, 0.70, 0.62, stock);
            bx(0.08, 0.62, 0.92, 0.85, steel);
            bx(0.08, 0.36, 0.30, 0.62, steel);
            bx(0.70, 0.36, 0.92, 0.62, steel);
        }
        HoldKind::Clamp => {
            bx(0.45, 0.50, 0.95, 0.85, stock);
            bx(0.08, 0.50, 0.24, 0.85, steel);
            bx(0.05, 0.34, 0.66, 0.50, strap);
            bx(0.28, 0.12, 0.40, 0.34, steel);
        }
        HoldKind::Screw => {
            bx(0.10, 0.45, 0.90, 0.80, stock);
            bx(0.42, 0.45, 0.58, 0.92, steel);
            bx(0.30, 0.25, 0.70, 0.45, steel);
        }
        HoldKind::Block => bx(0.18, 0.22, 0.82, 0.82, strap),
        HoldKind::Chuck | HoldKind::Tailstock => {
            bx(0.45, 0.38, 0.95, 0.62, stock);
            bx(0.08, 0.15, 0.32, 0.85, steel);
            bx(0.32, 0.20, 0.55, 0.38, steel);
            bx(0.32, 0.62, 0.55, 0.80, steel);
        }
    }
}

fn operation(ui: &mut egui::Ui, cad: &Cad, e: &mut Edit, i: usize, at: usize) {
    use OpKind as K;
    let stuff = e.cam.stuff;
    let (round, table) = (e.cam.setups[i].round, e.cam.machine.rotary.table());
    let kind = e.cam.setups[i].ops[at].kind;
    ui.horizontal_wrapped(|ui| {
        ui.add_space(12.0);
        ui.label(egui::RichText::new(kind.about()).weak().size(11.5));
    });
    // Its tool.
    let mut to = None;
    let mut shelf = None;
    let now = e.cam.setups[i].ops[at].tool;
    group_opt(ui, "Tool", |ui| {
        combo(ui, "cam_tool", &e.cam.tool(now).map_or(format!("T{now} (gone)"), |t| format!("T{}  {}", t.number, t.name)), |ui| {
            for t in e.cam.tools.iter().filter(|t| kind.tools().contains(&t.kind)) {
                if ui.selectable_label(t.number == now, format!("T{}  {}", t.number, t.name)).clicked() {
                    to = Some((t.number, None));
                }
            }
            ui.separator();
            for k in kind.tools() {
                if ui.selectable_label(false, format!("New {}", k.name())).clicked() {
                    to = Some((0, Some(*k)));
                }
            }
            // Those at hand for every part.
            ui.menu_button("From the Library", |ui| {
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| for x in cad.cam.shelf.list.iter().filter(|x| kind.tools().contains(&x.tool.kind)) {
                    if ui.button(&x.tool.name).clicked() {
                        shelf = Some(x.clone());
                        ui.close();
                    }
                });
            });
        });
        // How thick it is can be set at once.
        if let Some(t) = e.cam.tools.iter_mut().find(|t| t.number == now && !matches!(t.kind, ToolKind::Turning | ToolKind::Boring | ToolKind::Threading)) {
            let (was, named) = (t.diameter, t.name == t.title());
            num_field(ui, if t.kind == ToolKind::Grooving { "Width" } else { "Diameter" }, &mut t.diameter, 0.1, 0.05..=500.0, "mm");
            if t.diameter != was {
                let m = e.cam.machine.clone();
                t.suggest(stuff, &m);
                if (t.shank - was).abs() < 1e-9 {
                    t.shank = t.diameter;
                }
                if named {
                    t.name = t.title();
                }
            }
        }
    });
    if let Some(x) = shelf {
        to = Some((super::shelf::take(&mut e.cam, &x), None));
    }
    if let Some((n, k)) = to {
        let n = k.map_or(n, |k| e.cam.add_tool(k, 6.0));
        let t = e.cam.tool(n).cloned();
        let round = e.cam.setups[i].round;
        let o = &mut e.cam.setups[i].ops[at];
        o.tool = n;
        if let Some(t) = t {
            o.suit_in(&t, stuff, round);
        }
    }
    let t = e.cam.tool(e.cam.setups[i].ops[at].tool).cloned().unwrap_or_default();
    let lathe = e.cam.setups[i].kind == SetupKind::Lathe;
    let about = if e.cam.setups[i].round { super::frame_of(cad, &e.cam, i).0.roll.map(|r| r.r) } else { None };
    let o = &mut e.cam.setups[i].ops[at];
    selection(ui, cad, o, lathe);
    let turns = matches!(kind, K::TurnRough | K::TurnFinish | K::BoreRough | K::BoreFinish | K::TurnFace);
    if !turns && !matches!(kind, K::Groove | K::CutOff | K::TurnThread | K::Chamfer | K::FlatArea | K::Swarf) {
        group_opt(ui, "Depth", |ui| {
            let (label, tip) = match kind {
                K::Pocket | K::Contour => ("Depth of its own", "For a sketch or edges, which have no depth. Without: as deep as the part is."),
                K::Engrave | K::Project => ("Depth of its own", "Without: 0.2 mm"),
                K::VCarve => ("No deeper than", "Without: as deep as the shapes are wide."),
                K::Drill | K::ThreadMill | K::HelixBore => ("Depth of its own", "Without: as deep as the hole is."),
                K::SlotMill | K::PeelMill => ("Depth of its own", "Without: as deep as the part is there."),
                _ => ("Only so deep", "From the top of the part. Without: all the way down."),
            };
            maybe(ui, label, tip, &mut o.depth, if matches!(kind, K::Engrave | K::VCarve | K::Project) { 0.5 } else { 5.0 }, "mm");
            if matches!(kind, K::Contour | K::Drill | K::HelixBore | K::SlotMill | K::PeelMill) && o.depth.is_none() {
                num_field(ui, "Past the bottom", &mut o.through, 0.1, 0.0..=50.0, "mm");
            }
        });
    }
    if matches!(kind, K::Face | K::Pocket | K::Contour | K::Rough | K::Engrave | K::Project | K::FlatArea | K::HelixBore) || kind.follows() || turns && kind != K::TurnFinish && kind != K::BoreFinish {
        group_opt(ui, "Passes", |ui| {
            if !kind.follows() || kind == K::Waterline {
                num_field(ui, "Step down", &mut o.step_down, 0.1, 0.01..=100.0, "mm");
            }
            if matches!(kind, K::Face | K::Pocket | K::Rough | K::FlatArea | K::HelixBore) {
                let mut p = o.step_over * 100.0;
                if num_field(ui, "Stepover", &mut p, 5.0, 1.0..=95.0, "%") {
                    o.step_over = p / 100.0;
                }
                if let (Some(r), K::Face) = (about, kind) {
                    let a = (o.step_over * t.diameter / r / 2.0).min(1.5);
                    ui.label(egui::RichText::new(format!("Leaves flats about the part, with edges up to {:.3} mm high.", r / a.cos() - r)).weak().size(11.5));
                }
                if kind != K::HelixBore {
                    one_of(ui, "cam_pattern", "Pattern", &mut o.pattern, &Pattern::ALL.map(|p| (p, p.name())));
                }
                if kind != K::HelixBore && o.pattern == Pattern::Adaptive {
                    ui.label(egui::RichText::new("The tool never bites much wider than the stepover: it can go deeper and faster.").weak().size(11.5));
                }
            }
            if kind.follows() && kind != K::Waterline {
                num_field(ui, "Stepover", &mut o.step_over, 0.05, 0.02..=100.0, "mm");
                if t.kind == ToolKind::BallEnd {
                    let (r, s) = (t.diameter / 2.0, o.step_over.min(t.diameter));
                    ui.label(egui::RichText::new(format!("Leaves ridges of {:.3} mm on flat places.", r - (r * r - s * s / 4.0).max(0.0).sqrt())).weak().size(11.5));
                }
            }
            if kind == K::Parallel || o.pattern == Pattern::Zigzag && matches!(kind, K::Face | K::Pocket | K::Rough | K::FlatArea) {
                num_field(ui, "Angle", &mut o.angle, 5.0, -360.0..=360.0, "°");
            }
        });
    }
    if matches!(kind, K::SlotMill | K::PeelMill | K::Swarf) {
        group_opt(ui, "Passes", |ui| {
            num_field(ui, "Step down", &mut o.step_down, 0.5, 0.01..=300.0, "mm");
            if kind == K::Swarf {
                num_field(ui, "Below the walls", &mut o.through, 0.1, 0.0..=50.0, "mm");
                num_field(ui, "Lead in and out", &mut o.lead, 0.5, 0.0..=100.0, "mm");
                return;
            }
            if kind == K::SlotMill {
                one_of(ui, "cam_loops", "Pattern", &mut o.pattern, &[(Pattern::Adaptive, "Loops (trochoidal)"), (Pattern::Offset, "Offset"), (Pattern::Zigzag, "Zigzag")]);
                num_field(ui, "Width, for lines", &mut o.width, 0.5, 0.0..=500.0, "mm");
                ui.label(egui::RichText::new("0: as wide as the tool. The floor of a slot has its own width.").weak().size(11.5));
            } else {
                num_field(ui, "Width, for one wall", &mut o.width, 0.5, 0.0..=500.0, "mm");
            }
            let mut p = o.step_over * 100.0;
            if num_field(ui, "Stepover", &mut p, 1.0, 1.0..=50.0, "%") {
                o.step_over = p / 100.0;
            }
            if kind == K::PeelMill || o.pattern == Pattern::Adaptive {
                num_field(ui, "Feed on the way back", &mut o.back_feed, 10.0, 20.0..=1000.0, "%");
                ui.label(egui::RichText::new("The tool bites only so much in each loop: it can go as deep as it cuts.").weak().size(11.5));
            }
        });
    }
    if kind == K::Contour {
        group_opt(ui, "Side", |ui| {
            one_of(ui, "cam_side", "Where it goes", &mut o.side, &[(Side::Outside, "Outside"), (Side::Inside, "Inside"), (Side::On, "On the line")]);
            num_field(ui, "Lead in and out", &mut o.lead, 0.5, 0.0..=100.0, "mm");
            if o.side != Side::On {
                let mut n = o.cuts.max(1) as f64;
                num_field(ui, "Side passes", &mut n, 1.0, 1.0..=200.0, "");
                o.cuts = n.round() as u32;
                if o.cuts > 1 {
                    num_field(ui, "Between them", &mut o.cut_step, 0.5, 0.01..=500.0, "mm");
                }
            }
            spring(ui, &mut o.spring);
            ui.checkbox(&mut o.wear, "Wear compensation (G41, G42)").on_hover_text("The control moves the tool by what is in its offset table: 0 for a new tool, a little less than 0 as it wears. It needs a lead in, and a control that knows it (not GRBL).");
            let mut n = o.tabs as f64;
            num_field(ui, "Tabs", &mut n, 1.0, 0.0..=100.0, "");
            o.tabs = n.round() as u32;
            if o.tabs > 0 {
                num_field(ui, "Tab width", &mut o.tab_width, 0.5, 0.1..=100.0, "mm");
                num_field(ui, "Tab height", &mut o.tab_height, 0.5, 0.1..=100.0, "mm");
            }
        });
    }
    if matches!(kind, K::Pocket | K::Contour | K::Rough | K::TurnRough | K::BoreRough | K::Groove | K::Face | K::FlatArea | K::HelixBore | K::Pencil | K::SlotMill | K::PeelMill | K::Swarf) || kind.follows() {
        group_opt(ui, "Allowance", |ui| {
            num_field(ui, if kind.follows() || kind == K::Pencil { "Left on it" } else { "Left on walls" }, &mut o.leave, 0.05, 0.0..=50.0, "mm");
            if matches!(kind, K::SlotMill | K::PeelMill) {
                ui.checkbox(&mut o.finish, "Once around the walls at the end");
            }
            if matches!(kind, K::Pocket | K::Contour | K::Rough | K::FlatArea | K::HelixBore | K::SlotMill | K::PeelMill | K::Swarf) {
                num_field(ui, "Left on floors", &mut o.leave_floor, 0.05, 0.0..=50.0, "mm");
            }
            if kind == K::Pocket && o.leave > 0.0 {
                ui.checkbox(&mut o.finish, "Finish the walls with a last pass");
            }
            if kind == K::HelixBore {
                spring(ui, &mut o.spring);
            }
        });
    }
    let stock = matches!(kind, K::Pocket | K::Contour | K::Rough | K::Face | K::FlatArea | K::HelixBore | K::SlotMill | K::PeelMill | K::TurnRough | K::BoreRough | K::TurnFace);
    if stock || kind.follows() {
        group_opt(ui, "Rest Machining", |ui| {
            // 0: what is left, 1: where a thicker tool did not get to, 2: all.
            let mut way = if o.rest > 0.0 { 1 } else if stock && o.again { 2 } else { 0 };
            let mut all = vec![(0, if stock { "From WIP" } else { "None" })];
            if matches!(kind, K::Pocket | K::Rough) || kind.follows() {
                all.push((1, "From a tool before"));
            }
            if stock {
                all.push((2, "None: all of it again"));
            }
            let was = way;
            one_of(ui, "cam_rest", "Method", &mut way, &all);
            if way != was {
                o.rest = if way == 1 { (t.diameter * 2.0).max(6.0) } else { 0.0 };
                o.again = way == 2;
            }
            if way == 1 {
                num_field(ui, "Tool before", &mut o.rest, 0.5, 0.1..=500.0, "mm");
            }
            ui.label(egui::RichText::new(match way {
                1 => "Only where a tool so thick did not get to.",
                2 => "Also what the operations before it have cut already.",
                _ if stock => "Only what the operations before it have left of the stock.",
                _ => "It goes over all of its faces.",
            }).weak().size(11.5));
        });
    }
    if !lathe && (matches!(kind, K::Pocket | K::Contour | K::Rough | K::Face | K::FlatArea | K::Pencil | K::Project) || kind.follows()) {
        group_opt(ui, "Areas", |ui| {
            let l: Vec<_> = cad.doc.features.iter().filter(|f| super::is_sketch(cad, f.id)).map(|f| (Some(f.id), f.name.clone())).collect();
            let l: Vec<(Option<mendy_document::FeatureId>, &str)> = std::iter::once((None, "None")).chain(l.iter().map(|x| (x.0, x.1.as_str()))).collect();
            one_of(ui, "cam_contain", "Contain Area", &mut o.contain, &l);
            one_of(ui, "cam_avoid", "Avoid Area", &mut o.avoid, &l);
            ui.label(egui::RichText::new("Closed sketches, seen from above. The middle of the tool stays in the one, all of the tool out of the other.").weak().size(11.5));
        });
    }
    if !lathe {
        group_opt(ui, "Pattern", |ui| pattern(ui, &mut o.copies));
    }
    match kind {
        K::Drill => group_opt(ui, "Cycle", |ui| {
            if t.kind == ToolKind::Tap {
                ui.checkbox(&mut o.left_hand, "Left-hand thread");
            } else {
                num_field(ui, "Peck", &mut o.peck, 0.5, 0.0..=1000.0, "mm");
                num_field(ui, "Dwell", &mut o.dwell, 0.1, 0.0..=60.0, "s");
            }
        }),
        K::Chamfer => group_opt(ui, "Chamfer", |ui| { num_field(ui, "Width", &mut o.width, 0.1, 0.01..=50.0, "mm"); }),
        K::ThreadMill | K::TurnThread => group_opt(ui, "Thread", |ui| {
            if kind == K::ThreadMill {
                num_field(ui, "Over its crests", &mut o.thread, 0.5, 0.0..=500.0, "mm");
            }
            num_field(ui, "Pitch", &mut o.pitch, 0.05, 0.0..=20.0, "mm");
            let mut n = o.passes as f64;
            num_field(ui, "Passes", &mut n, 1.0, 1.0..=60.0, "");
            o.passes = n.round() as u32;
            if kind == K::ThreadMill {
                ui.checkbox(&mut o.left_hand, "Left-hand thread");
            }
            ui.label(egui::RichText::new("0: from the hole or the shaft, and the usual coarse pitch.").weak().size(11.5));
        }),
        _ => {}
    }
    if !lathe && matches!(kind, K::Pocket | K::Contour | K::Rough | K::Face | K::Waterline | K::Spiral | K::Chamfer | K::VCarve | K::FlatArea | K::HelixBore | K::SlotMill | K::PeelMill | K::Swarf) {
        group_opt(ui, "Cutting", |ui| {
            one_of(ui, "cam_climb", "Direction", &mut o.climb, &[(true, "Climb"), (false, "Conventional")]);
            if matches!(kind, K::Pocket | K::Contour | K::Rough) {
                one_of(ui, "cam_entry", "Into the material", &mut o.entry, &[(Entry::Ramp, "Ramp"), (Entry::Helix, "Helix"), (Entry::Plunge, "Plunge")]);
                if o.entry != Entry::Plunge {
                    num_field(ui, "Ramp angle", &mut o.ramp, 0.5, 0.3..=60.0, "°");
                }
            }
            if kind == K::HelixBore {
                num_field(ui, "Helix angle", &mut o.ramp, 0.5, 0.3..=60.0, "°");
            }
        });
    }
    if kind.leans() && !round && (t.kind == ToolKind::BallEnd || o.lean > 0.0) {
        group_opt(ui, "Tool Axis", |ui| {
            let mut on = o.lean > 0.0;
            let was = on;
            one_of(ui, "cam_lean", "The tool", &mut on, &[(false, "Stands upright (3 axis)"), (true, "Leans along the shape (5 axis)")]);
            if on != was {
                o.lean = if on { 45.0 } else { 0.0 };
            }
            if on {
                num_field(ui, "At most", &mut o.lean, 5.0, 1.0..=89.0, "°");
                num_field(ui, "Off its tip", &mut o.lean_off, 5.0, 0.0..=60.0, "°");
                ui.label(egui::RichText::new("So far aside of straight off the shape: the very tip of a ball does not turn, and rubs. Where its shank or holder would meet the part it leans away.").weak().size(11.5));
            }
        });
    }
    if (o.lean > 0.0 || kind == K::Swarf) && !table {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(12.0);
            ui.label(egui::RichText::new("It can be planned and simulated, but not written: the machine has no A and C, or B and C table. Choose it in Define Machine.").color(Color32::from_rgb(150, 85, 0)).size(11.5));
        });
    }
    group_opt(ui, "Feeds and Speeds", |ui| {
        ui.label(egui::RichText::new(format!("Of the tool: {:.0} rpm, {:.0} mm/min, down {:.0} mm/min", t.rpm, t.feed, t.plunge)).weak().size(11.5));
        maybe(ui, "Spindle of its own", "In place of the tool's.", &mut o.rpm, t.rpm, "rpm");
        maybe(ui, "Feed of its own", "In place of the tool's.", &mut o.feed, t.feed, "mm/min");
        maybe(ui, "Plunge of its own", "In place of the tool's.", &mut o.plunge, t.plunge, "mm/min");
        if !lathe && !matches!(kind, K::Drill | K::ThreadMill) {
            num_field(ui, "In inside corners", &mut o.corner_feed, 5.0, 10.0..=100.0, "%");
            if o.corner_feed < 100.0 {
                ui.label(egui::RichText::new("Slower where the tool runs into a corner, for it bites wider there.").weak().size(11.5));
            }
        }
        one_of(ui, "cam_cool", "Coolant", &mut o.coolant, &[(Coolant::Off, "Off"), (Coolant::Flood, "Flood (M8)"), (Coolant::Mist, "Mist (M7)")]);
    });
    if !lathe && kind != K::Drill {
        group_opt(ui, "Tolerance", |ui| { num_field(ui, "Within", &mut o.tolerance, 0.005, 0.001..=0.2, "mm"); });
    }
}

fn spring(ui: &mut egui::Ui, v: &mut u32) {
    let mut n = *v as f64;
    num_field(ui, "Spring passes", &mut n, 1.0, 0.0..=20.0, "");
    *v = n.round() as u32;
}

/// An operation done at more places, in the setup's X and Y.
fn pattern(ui: &mut egui::Ui, v: &mut Option<Copies>) {
    let mut way = match v { None => 0, Some(Copies::Linear { .. }) => 1, Some(Copies::Circular { .. }) => 2, Some(Copies::Mirror { .. }) => 3 };
    let was = way;
    one_of(ui, "cam_copies", "Type", &mut way, &[(0, "None"), (1, "Linear Pattern"), (2, "Circular Pattern"), (3, "Mirror")]);
    if way != was {
        *v = match way {
            1 => Some(Copies::Linear { count: [2, 1], step: [20.0, 20.0] }),
            2 => Some(Copies::Circular { count: 4, center: [0.0; 2], angle: 360.0 }),
            3 => Some(Copies::Mirror { y: false, at: 0.0, alone: false }),
            _ => None,
        };
    }
    let many = |ui: &mut egui::Ui, label: &str, n: &mut u32| {
        let mut x = *n as f64;
        num_field(ui, label, &mut x, 1.0, 1.0..=1000.0, "");
        *n = x.round() as u32;
    };
    match v {
        Some(Copies::Linear { count, step }) => for (i, a) in ["X", "Y"].into_iter().enumerate() {
            many(ui, &format!("Number along {a}"), &mut count[i]);
            if count[i] > 1 {
                num_field(ui, &format!("Spacing along {a}"), &mut step[i], 1.0, -10_000.0..=10_000.0, "mm");
            }
        },
        Some(Copies::Circular { count, center, angle }) => {
            many(ui, "Number", count);
            num_field(ui, "Over", angle, 15.0, -360.0..=360.0, "°");
            num_field(ui, "Center X", &mut center[0], 1.0, -10_000.0..=10_000.0, "mm");
            num_field(ui, "Center Y", &mut center[1], 1.0, -10_000.0..=10_000.0, "mm");
        }
        Some(Copies::Mirror { y, at, alone }) => {
            one_of(ui, "cam_mirror", "Mirrored", y, &[(false, "Left and right (along X)"), (true, "Front and back (along Y)")]);
            num_field(ui, if *y { "About Y" } else { "About X" }, at, 1.0, -10_000.0..=10_000.0, "mm");
            ui.checkbox(alone, "Only the mirrored one");
            ui.label(egui::RichText::new("It is planned anew for the other side, so that the tool still climbs.").weak().size(11.5));
        }
        None => {}
    }
    if v.is_some() {
        ui.label(egui::RichText::new("The same toolpath at each place, from the zero of the setup. Where the part has no such place, the check tells.").weak().size(11.5));
    }
}

fn selection(ui: &mut egui::Ui, cad: &Cad, o: &mut Op, lathe: bool) {
    use OpKind as K;
    let hint = match o.kind {
        K::Face => "Nothing: the top of the part. Or a flat face",
        K::Pocket => "Flat floors, closed edges or a sketch. Nothing: all floors",
        K::SlotMill => "Floors of slots, or lines along their middle",
        K::PeelMill => "The edges of two walls; or one, and a width",
        K::Swarf => "The leaning walls",
        K::Contour => "Nothing: around the part. Or flat faces, edges, a sketch",
        K::Drill if lathe => "Nothing: the hole along the axis",
        K::Drill => "Round holes. Nothing: all that this tool fits",
        K::ThreadMill => "Round holes to thread",
        K::HelixBore => "Round holes. Nothing: all that are wider than the tool",
        K::FlatArea => "Flat faces. Nothing: all of them",
        K::Project => "A sketch or edges, to be laid on the shape from above",
        K::Chamfer => "Edges, or flat faces for all their edges",
        K::Engrave => "Edges or a sketch",
        K::VCarve => "A sketch with letters or closed shapes",
        K::Radial | K::Spiral => "Nothing: the whole part. Or faces; a round one gives the middle",
        K::TurnThread => "The round face to thread",
        K::Groove => "Nothing: all grooves. Or their round faces",
        _ if lathe => return,
        _ => "Nothing: the whole part. Or the faces to cut",
    };
    group_opt(ui, "Features", |ui| {
        let mut names = vec![];
        for (n, f) in o.faces.iter().enumerate() {
            names.push(format!("Face<{}>{}", n + 1, if crate::scene::find_face(cad, f).is_some() { "" } else { " (missing)" }));
        }
        names.extend((0..o.edges.len()).map(|n| format!("Edge<{}>", n + 1)));
        for s in &o.sketches {
            names.push(cad.doc.features.iter().find(|f| f.id == *s).map_or("Sketch (missing)".into(), |f| f.name.clone()));
        }
        sel_box(ui, &names, true, hint);
        if !names.is_empty() && ui.small_button("Clear").clicked() {
            o.faces.clear();
            o.edges.clear();
            o.sketches.clear();
        }
    });
}
