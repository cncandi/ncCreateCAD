//! The tool library: cutters that are at hand for every part, kept beside the
//! preferences (in the browser among its files).

use super::show::sign;
use super::{cam_or_new, change};
use crate::platform;
use crate::state::Cad;
use crate::ui::combo;
use bevy_egui::egui::{self, Color32, Rect, pos2, vec2};
use mendy_document::cam::{Cam, Machine, Stuff, Tool, ToolKind};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// How it is named among the files the browser keeps.
pub const KEPT: &str = "camtools:";
static ARRIVED: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub tool: Tool,
    /// What its speeds and feeds are for.
    pub stuff: Stuff,
}

#[derive(Default)]
pub struct Shelf {
    pub open: bool,
    pub list: Vec<Entry>,
    read: bool,
    find: String,
    kind: Option<ToolKind>,
    error: Option<String>,
}

fn path() -> Option<std::path::PathBuf> {
    Some(crate::recent::dir()?.join("cam-tools.json"))
}

/// Sizes one usually has, until something of one's own is kept.
fn usual() -> Vec<Entry> {
    use ToolKind as K;
    let (stuff, m) = (Stuff::Aluminum, Machine::default());
    let sizes: [(ToolKind, &[f64]); 8] = [
        (K::EndMill, &[1.0, 2.0, 3.0, 3.175, 4.0, 5.0, 6.0, 6.35, 8.0, 10.0, 12.0, 16.0]),
        (K::BallEnd, &[2.0, 3.0, 4.0, 6.0, 8.0, 10.0]),
        (K::BullNose, &[6.0, 10.0, 12.0]),
        (K::FaceMill, &[25.0, 40.0, 50.0]),
        (K::SpotDrill, &[6.0, 10.0]),
        (K::Drill, &[2.0, 2.5, 3.0, 3.3, 4.0, 4.2, 5.0, 5.5, 6.0, 6.6, 6.8, 8.0, 8.5, 9.0, 10.0, 10.2, 12.0]),
        (K::Tap, &[3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0]),
        (K::VBit, &[3.175, 6.0]),
    ];
    sizes.into_iter().flat_map(|(k, l)| l.iter().map(move |d| (k, *d))).map(|(k, d)| {
        let mut t = Tool::new(0, k, d);
        t.suggest(stuff, &m);
        Entry { tool: t, stuff }
    }).collect()
}

fn read(text: &str) -> Result<Vec<Entry>, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    serde_json::from_value(v["tools"].clone()).map_err(|e| e.to_string())
}

fn text(l: &[Entry]) -> String {
    serde_json::to_string_pretty(&serde_json::json!({ "tools": l })).unwrap_or_default()
}

/// The same tool, whatever its number, name and speeds are.
fn same(a: &Tool, b: &Tool) -> bool {
    let bare = |t: &Tool| Tool { number: 0, name: String::new(), rpm: 0.0, feed: 0.0, plunge: 0.0, ..t.clone() };
    bare(a) == bare(b)
}

impl Shelf {
    /// Read once, when it is first asked for.
    pub fn ready(&mut self) {
        if let Some(t) = ARRIVED.lock().unwrap_or_else(|e| e.into_inner()).take() {
            match read(&t) {
                Ok(l) => (self.list, self.read) = (l, true),
                Err(e) => self.error = Some(format!("The kept tool library could not be read: {e}")),
            }
        }
        if self.read {
            return;
        }
        self.read = true;
        self.list = usual();
        // (Another file than one can read stays as it is until something is
        // kept, and is then put aside.)
        if let Some(t) = path().and_then(|p| std::fs::read_to_string(p).ok()) {
            match read(&t) {
                Ok(l) => self.list = l,
                Err(e) => self.error = Some(format!("The tool library could not be read, the usual sizes are shown: {e}")),
            }
        }
    }

    fn keep(&mut self) {
        if platform::WEB {
            platform::with_host(|h| (h.files_put)(KEPT, &text(&self.list), Box::new(|r| {
                if let Err(e) = r {
                    bevy::log::warn!("the tool library is not kept in the browser: {e}");
                }
            })));
            return;
        }
        let Some(f) = path() else { return };
        if self.error.take().is_some() {
            let _ = std::fs::rename(&f, f.with_extension("old.json"));
        }
        let done = f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| platform::write_atomic(&f, text(&self.list)));
        if let Err(e) = done {
            self.error = Some(format!("The tool library could not be saved: {e}"));
        }
    }

    /// Put a tool in it, or its speeds anew if it is there. True if it is new.
    pub fn put(&mut self, t: &Tool, stuff: Stuff) -> bool {
        self.ready();
        let e = Entry { tool: Tool { number: 0, ..t.clone() }, stuff };
        let new = match self.list.iter_mut().find(|x| same(&x.tool, t)) {
            Some(x) => { *x = e; false }
            None => { self.list.push(e); true }
        };
        self.list.sort_by(|a, b| { let k = |e: &Entry| ToolKind::ALL.iter().position(|k| *k == e.tool.kind); k(a).cmp(&k(b)).then(a.tool.diameter.total_cmp(&b.tool.diameter)) });
        self.keep();
        new
    }
}

/// In the browser: it was kept, and is read back.
pub fn load_from_browser() {
    platform::with_host(|h| (h.files_get)(KEPT, Box::new(|r| {
        if let Ok(t) = r {
            *ARRIVED.lock().unwrap_or_else(|e| e.into_inner()) = Some(t);
            platform::wake();
        }
    })));
}

/// The number of this tool in the part; it is put there if it is not yet.
/// Its speeds are kept if they are for the same material.
pub fn take(c: &mut Cam, e: &Entry) -> u32 {
    if let Some(t) = c.tools.iter().find(|t| same(t, &e.tool)) {
        return t.number;
    }
    let number = (1..).find(|n| c.tool(*n).is_none()).unwrap();
    let mut t = Tool { number, ..e.tool.clone() };
    if e.stuff != c.stuff || t.rpm > c.machine.max_rpm || t.rpm < c.machine.min_rpm || t.feed > c.machine.max_feed {
        t.suggest(c.stuff, &c.machine);
    }
    c.tools.push(t);
    number
}

/// The window with all of them.
pub fn window(ctx: &egui::Context, cad: &mut Cad) {
    if !cad.cam.shelf.open {
        return;
    }
    cad.cam.shelf.ready();
    let (mut open, mut add, mut out) = (true, None, None);
    let here = cam_or_new(cad);
    let busy = cad.cam.edit.is_some() || cad.cam.busy();
    egui::Window::new("Tool Library").default_pos(pos2(290.0, 190.0)).default_size(vec2(600.0, 420.0)).open(&mut open).collapsible(false).show(ctx, |ui| {
        let s = &mut cad.cam.shelf;
        ui.label(egui::RichText::new("Tools for every part. Right-click a tool of a part, then Save to Library, to add your own.").weak().size(12.0));
        if let Some(e) = &s.error {
            ui.colored_label(Color32::from_rgb(170, 20, 20), e);
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut s.find).hint_text("Search").desired_width(180.0));
            combo(ui, "cam_shelf_kind", s.kind.map_or("All kinds", |k| k.name()), |ui| {
                ui.selectable_value(&mut s.kind, None, "All kinds");
                for k in ToolKind::ALL {
                    ui.selectable_value(&mut s.kind, Some(k), k.name());
                }
            });
        });
        ui.separator();
        let words: Vec<String> = s.find.to_lowercase().split_whitespace().map(String::from).collect();
        let l: Vec<usize> = (0..s.list.len()).filter(|i| { let e = &s.list[*i]; let n = format!("{} {}", e.tool.name, e.stuff.name()).to_lowercase(); s.kind.is_none_or(|k| k == e.tool.kind) && words.iter().all(|w| n.contains(w)) }).collect();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 26.0, l.len(), |ui, r| {
            for i in &l[r] {
                let e = &s.list[*i];
                let there = here.tools.iter().find(|t| same(t, &e.tool)).map(|t| t.number);
                ui.horizontal(|ui| {
                    ui.set_height(24.0);
                    let (q, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
                    sign(ui.painter(), Rect::from_center_size(q.center(), vec2(17.0, 17.0)), e.tool.kind);
                    ui.label(&e.tool.name).on_hover_text(format!("{} flutes, cuts {} mm high, stands out {} mm", e.tool.flutes, e.tool.flute, e.tool.length));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Delete").on_hover_text("Out of the library; the parts keep theirs").clicked() {
                            out = Some(*i);
                        }
                        match there {
                            Some(n) => { ui.label(egui::RichText::new(format!("T{n} in this part")).weak().size(12.0)); }
                            None => if ui.add_enabled(!busy, egui::Button::new("Add to Part").small()).clicked() { add = Some(*i) },
                        }
                        ui.add(egui::Label::new(egui::RichText::new(format!("{:.0} rpm, {:.0} mm/min for {}", e.tool.rpm, e.tool.feed, e.stuff.name())).weak().size(11.5)).truncate());
                    });
                });
            }
        });
    });
    if let Some(i) = add {
        let e = cad.cam.shelf.list[i].clone();
        let mut n = 0;
        change(cad, |c| n = take(c, &e));
        cad.set_status(format!("{} is T{n} of this part.", e.tool.name));
    }
    if let Some(i) = out {
        cad.cam.shelf.list.remove(i);
        cad.cam.shelf.keep();
    }
    cad.cam.shelf.open = open;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_taken() {
        let l = usual();
        assert_eq!(read(&text(&l)).unwrap(), l);
        assert!(read("{}").is_err() && read("no").is_err());
        let mut s = Shelf::default();
        s.ready();
        let k = s.list.len();
        let mut t = Tool::new(7, ToolKind::EndMill, 6.0);
        (t.rpm, t.feed) = (9000.0, 700.0);
        // One that is there gets the speeds; another is new.
        assert!(!s.put(&t, Stuff::Brass) && s.list.len() == k);
        t.length += 10.0;
        assert!(s.put(&t, Stuff::Brass) && s.list.len() == k + 1);
        let e = s.list.iter().find(|e| same(&e.tool, &t)).unwrap().clone();
        assert_eq!((e.tool.number, e.tool.feed, e.stuff), (0, 700.0, Stuff::Brass));
        // Its speeds are for brass: kept there, others for steel.
        let mut c = Cam::new(None);
        c.stuff = Stuff::Brass;
        let n = take(&mut c, &e);
        assert_eq!(c.tool(n).unwrap().feed, 700.0);
        assert_eq!((take(&mut c, &e), c.tools.iter().filter(|x| x.number == n).count()), (n, 1));
        let mut c = Cam::new(None);
        c.stuff = Stuff::Titanium;
        let n = take(&mut c, &e);
        assert!(c.tool(n).unwrap().feed != 700.0);
    }
}
