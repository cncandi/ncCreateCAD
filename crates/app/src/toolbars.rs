//! Toolbars: how large their icons are, and whether the CommandManager says
//! what they are below them. Set by a right-click on the CommandManager, or
//! in Tools > Options > Toolbars.

use bevy_egui::egui::{self, Color32, FontId, Rect, Stroke, Vec2, pos2, vec2};

use crate::icons::{Icon, menu_check, menu_toggle, paint};
use crate::prefs::{self, Prefs};

/// The icon of a button in the CommandManager, in points.
pub const SIZES: [(u8, &str); 5] = [(24, "Small"), (MEDIUM, "Medium"), (40, "Large"), (52, "Extra Large"), (64, "Largest")];
/// The size that the bars were drawn for.
pub const MEDIUM: u8 = 30;
/// Room for two lines of text below an icon.
const TEXT: f32 = 32.0;

/// The size nearest to this one.
pub fn nearest(size: u8) -> u8 {
    SIZES.iter().map(|s| s.0).min_by_key(|s| s.abs_diff(size)).unwrap_or(MEDIUM)
}

/// Of the icons in the CommandManager.
pub fn size() -> f32 {
    prefs::get().icon_size as f32
}

/// Is there text below them?
pub fn text() -> bool {
    prefs::get().icon_text
}

/// Another toolbar's icons, which are `medium` where these are Medium.
pub fn scaled(medium: f32) -> f32 {
    (medium * size() / MEDIUM as f32).round()
}

/// Those in the menu bar: it grows with them, but stays a menu bar.
pub fn menu_bar() -> f32 {
    scaled(18.0).clamp(16.0, 30.0)
}

/// How high a button with an icon of this size is.
pub fn button_height(size: f32, text: bool) -> f32 {
    size + 6.0 + if text { TEXT } else { 0.0 }
}

/// How high the row of buttons in the CommandManager is.
pub fn row_height() -> f32 {
    button_height(size(), text())
}

fn keep(p: Prefs) {
    let _ = prefs::set(p);
    crate::lang::keep();
}

/// The menu of a right-click anywhere on a CommandManager, also on its buttons.
pub fn context_menu(bar: &egui::Response) {
    let ctx = &bar.ctx;
    let here = ctx.input(|i| i.pointer.secondary_clicked().then(|| i.pointer.interact_pos()).flatten()).is_some_and(|p| bar.rect.contains(p) && ctx.layer_id_at(p).is_none_or(|l| l == bar.layer_id));
    egui::Popup::menu(bar).open_memory(here.then_some(egui::SetOpenCommand::Bool(true))).at_pointer_fixed().show(|ui| {
        let mut p = prefs::get();
        if menu_check(ui, &mut p.icon_text, Icon::Text, "Show Text Below Icons").changed() {
            keep(p);
            ui.close();
        }
        ui.separator();
        ui.label(egui::RichText::new("Icon size").weak());
        for (s, name) in SIZES {
            if menu_toggle(ui, p.icon_size == s, Icon::Extrude, &format!("{name} ({s})")).clicked() {
                p.icon_size = s;
                keep(p);
                ui.close();
            }
        }
    });
}

/// Its page in the options.
pub fn page(ui: &mut egui::Ui, p: &mut Prefs) {
    ui.horizontal(|ui| {
        ui.label("Icon size");
        let name = |s: u8| SIZES.iter().find(|x| x.0 == s).map_or(String::new(), |x| format!("{} ({})", x.1, x.0));
        egui::ComboBox::from_id_salt("icon_size").width(150.0).selected_text(name(p.icon_size)).show_ui(ui, |ui| {
            for (s, _) in SIZES {
                ui.selectable_value(&mut p.icon_size, s, name(s));
            }
        });
    });
    ui.checkbox(&mut p.icon_text, "Show text below icons").on_hover_text("Without it, the name of a command is seen when the pointer rests on its icon");
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Preview").strong());
    sample(ui, p.icon_size as f32, p.icon_text);
}

/// Some buttons as they will be.
fn sample(ui: &mut egui::Ui, size: f32, text: bool) {
    let all = [(Icon::Extrude, "Extruded\nBoss/Base"), (Icon::Revolve, "Revolved\nBoss/Base"), (Icon::Fillet, "Fillet"), (Icon::Shell, "Shell")];
    let ink = Color32::from_rgb(30, 30, 30);
    egui::Frame::new().fill(Color32::from_rgb(240, 241, 243)).stroke(Stroke::new(1.0, Color32::from_rgb(205, 208, 214))).inner_margin(6).show(ui, |ui| {
        ui.horizontal(|ui| {
            for (icon, label) in all {
                let g = text.then(|| label_galley(ui, label, ink));
                let (r, _) = ui.allocate_exact_size(vec2(button_width(size, g.as_ref().map(|g| g.size().x)), button_height(size, text)), egui::Sense::hover());
                paint(ui.painter(), icon_rect(r, size), icon, true);
                if let Some(g) = g {
                    ui.painter().galley(pos2(r.center().x, r.top() + size + 5.0), g, ink);
                }
            }
        });
    });
}

/// The text of a button, centered.
pub fn label_galley(ui: &egui::Ui, label: &str, color: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(label.to_string(), FontId::proportional(10.5), color, f32::INFINITY);
    job.halign = egui::Align::Center;
    ui.painter().layout_job(job)
}

/// As wide as its text, if there is one below it.
pub fn button_width(size: f32, text: Option<f32>) -> f32 {
    text.map_or(size + 10.0, |w| (w + 10.0).max(size + 16.0).max(60.0))
}

pub fn icon_rect(button: Rect, size: f32) -> Rect {
    Rect::from_center_size(pos2(button.center().x, button.top() + 3.0 + size / 2.0), Vec2::splat(size))
}

/// The tip of a button: its name first, where that is not on the button.
pub fn tip(r: egui::Response, label: Option<&str>, tip: &str) -> egui::Response {
    match label.filter(|_| !text()) {
        Some(l) => r.on_hover_ui(|ui| {
            ui.label(egui::RichText::new(l.replace("\n/", "/").replace("/\n", "/").replace('\n', " ")).strong());
            ui.label(tip);
        }),
        None => r.on_hover_text(tip),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medium_is_as_it_was() {
        assert_eq!((size(), text(), row_height(), scaled(20.0), menu_bar()), (30.0, true, 68.0, 20.0, 18.0));
        assert_eq!(button_height(24.0, false), 30.0);
        assert_eq!(button_width(64.0, None), 74.0);
        assert_eq!(button_width(30.0, Some(20.0)), 60.0);
    }

    #[test]
    fn only_sizes_there_are() {
        for (given, got) in [(0, 24), (30, 30), (33, 30), (45, 40), (255, 64)] {
            assert_eq!(prefs::read(&format!(r#"{{"icon_size": {given}, "icon_text": false}}"#)).icon_size, got);
        }
        assert!(!prefs::read(r#"{"icon_text": false}"#).icon_text);
        // A file from before there were sizes.
        assert_eq!(prefs::read(r#"{"theme": 1}"#).icon_size, MEDIUM);
    }

    /// Everything said here is there in German.
    #[test]
    fn in_german() {
        let mut all: Vec<String> = SIZES.iter().map(|s| format!("{} ({})", s.1, s.0)).collect();
        all.extend(["Toolbars", "Icon size", "Show text below icons", "Show Text Below Icons", "Preview", "Without it, the name of a command is seen when the pointer rests on its icon"].map(String::from));
        for t in all {
            assert!(crate::lang::translate(&t, crate::lang::DE).is_some(), "{t}");
        }
    }
}
