//! The keyboard on the screen in tablet mode: a number pad for the number
//! fields and letters for the others, drawn here instead of asking the
//! browser for one, which it may refuse. Its taps are taken out of egui's
//! input before anything else sees them, so that the field keeps the focus,
//! nothing under a key is pressed and no list closes; what they type goes in
//! as if from a keyboard.

use std::collections::HashMap;
use std::sync::Mutex;

use bevy_egui::egui::{self, Align2, Color32, Event, FontId, Key, Modifiers, Pos2, Rect, Shape, Stroke, TouchId, TouchPhase, pos2, vec2};

/// What a key does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cap {
    Char(char),
    Key(Key, &'static str),
    /// Everything in the field goes.
    Clear,
    Shift,
    Letters,
    Numbers,
    Symbols,
    /// Away until another field is typed in.
    Hide,
    /// Drags the keyboard elsewhere.
    Grip,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Page {
    #[default]
    Numbers,
    Letters,
    Symbols,
}

/// A key held down: by which finger (None: the mouse), and when it repeats.
struct Held {
    finger: Option<TouchId>,
    cap: Cap,
    again: f64,
    at: Pos2,
}

#[derive(Default)]
pub struct Keys {
    /// The keys where they were drawn last, and the whole of it.
    caps: Vec<(Rect, Cap)>,
    area: Option<Rect>,
    held: Vec<Held>,
    field: Option<egui::Id>,
    page: Page,
    /// What was chosen for a field before.
    pages: HashMap<egui::Id, Page>,
    /// The page was set for this field, by its text or by the user.
    settled: bool,
    /// Frames since this field has the cursor.
    frames: u32,
    /// 0 off, 1 for one letter, 2 locked.
    shift: u8,
    shift_at: f64,
    hidden: bool,
    /// Moved by the user this far; for this field, it stays there even over it.
    offset: egui::Vec2,
    moved: bool,
    hooked: bool,
}

static KEYS: Mutex<Option<Keys>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Keys) -> T) -> T {
    f(KEYS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Keys::default))
}

/// Takes the taps on the keyboard out of the input, before egui begins.
pub fn catch(mut q: bevy::prelude::Query<&mut bevy_egui::EguiInput, bevy::prelude::With<bevy_egui::PrimaryEguiContext>>, time: bevy::prelude::Res<bevy::prelude::Time>) {
    for mut input in &mut q {
        let events = std::mem::take(&mut input.events);
        input.events = with(|k| k.take(events, time.elapsed_secs_f64()));
    }
}

/// Draws it, if a field is being typed in.
pub fn show(ctx: &egui::Context) {
    with(|k| {
        if !std::mem::replace(&mut k.hooked, true) {
            ctx.on_end_pass("screen_keys", std::sync::Arc::new(|ui: &mut egui::Ui| look_at(ui.ctx())));
        }
        k.draw(ctx);
    });
}

/// What the field that was just put the cursor in holds tells what is typed
/// in it.
fn look_at(ctx: &egui::Context) {
    if let Some((id, t)) = said(ctx) {
        with(|k| k.told(id, &t));
    }
}

fn said(ctx: &egui::Context) -> Option<(egui::Id, String)> {
    let text = ctx.output(|o| {
        let info = || o.events.iter().rev().map(|e| e.widget_info());
        let number = info().any(|w| w.typ == egui::WidgetType::DragValue).then(|| "0".to_string());
        number.or_else(|| info().filter(|w| w.typ == egui::WidgetType::TextEdit).find_map(|w| w.current_text_value.clone()))
    });
    ctx.memory(|m| m.focused()).zip(text)
}

/// A text field that may get the cursor without a tap: what is in it, or a
/// number if it only takes those.
pub fn hint(r: &egui::Response, text: &str) {
    if crate::tablet::on() && r.has_focus() {
        with(|k| k.told(r.id, text));
    }
}

/// A number, one with a unit, or an equation.
fn numeric(t: &str) -> bool {
    let t = t.trim();
    t.starts_with(|c: char| c.is_ascii_digit() || "-+.=(".contains(c)) && (t.starts_with('=') || t.chars().filter(|c| c.is_alphabetic()).count() <= 3)
}

fn key(k: Key, modifiers: Modifiers) -> [Event; 2] {
    [true, false].map(|pressed| Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers })
}

impl Keys {
    fn told(&mut self, id: egui::Id, text: &str) {
        if self.field != Some(id) {
            self.turn_to(Some(id));
        }
        if !self.settled {
            self.settled = true;
            self.page = if numeric(text) { Page::Numbers } else { Page::Letters };
        }
    }

    fn turn_to(&mut self, field: Option<egui::Id>) {
        self.field = field;
        self.hidden = false;
        self.moved = false;
        self.shift = 0;
        self.frames = 0;
        let kept = field.and_then(|f| self.pages.get(&f)).copied();
        self.settled = kept.is_some();
        self.page = kept.unwrap_or(Page::Letters);
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.settled = true;
        if let Some(f) = self.field {
            self.pages.insert(f, page);
        }
    }

    /// The input without what fell on the keyboard, with what that typed.
    fn take(&mut self, events: Vec<Event>, now: f64) -> Vec<Event> {
        let area = self.area.take();
        let on = |p: Pos2| area.is_some_and(|r| r.contains(p));
        let mut out = Vec::with_capacity(events.len());
        // A finger comes as a touch and as a mouse: counted once.
        let mut touched = false;
        for e in events {
            match e {
                Event::Touch { id, phase: TouchPhase::Start, pos, .. } if on(pos) => {
                    touched = true;
                    self.down(Some(id), pos, now, &mut out);
                }
                Event::Touch { id, phase, pos, .. } if self.held.iter().any(|h| h.finger == Some(id)) => match phase {
                    TouchPhase::Start | TouchPhase::Move => self.drag(Some(id), pos),
                    TouchPhase::End | TouchPhase::Cancel => {
                        touched = true;
                        self.held.retain(|h| h.finger != Some(id));
                    }
                },
                Event::PointerMoved(pos) if self.held.iter().any(|h| h.finger.is_none()) => self.drag(None, pos),
                Event::PointerMoved(pos) if on(pos) && (touched || !self.held.is_empty()) => {}
                Event::PointerButton { pos, pressed: true, button, .. } if on(pos) => {
                    if !touched && button == egui::PointerButton::Primary {
                        self.down(None, pos, now, &mut out);
                    }
                }
                Event::PointerButton { pos, pressed: false, .. } if on(pos) || self.held.iter().any(|h| h.finger.is_none()) || touched => {
                    self.held.retain(|h| h.finger.is_some());
                }
                e => out.push(e),
            }
        }
        // No keyboard any more: nothing is held on it.
        if area.is_none() {
            self.held.clear();
        }
        for i in 0..self.held.len() {
            let h = &mut self.held[i];
            let repeats = matches!(h.cap, Cap::Char(_) | Cap::Key(Key::Backspace | Key::Delete | Key::ArrowLeft | Key::ArrowRight, _));
            if repeats && now >= h.again {
                h.again = now + 0.06;
                let cap = h.cap;
                self.press(cap, now, &mut out);
            }
        }
        out
    }

    fn down(&mut self, finger: Option<TouchId>, pos: Pos2, now: f64, out: &mut Vec<Event>) {
        // The gaps between the keys belong to the nearest.
        let near = self.caps.iter().map(|(r, c)| (r.distance_to_pos(pos), *c)).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|n| n.0 < 6.0);
        let cap = near.map_or(Cap::Grip, |n| n.1);
        self.held.push(Held { finger, cap, again: now + 0.45, at: pos });
        self.press(cap, now, out);
    }

    fn drag(&mut self, finger: Option<TouchId>, pos: Pos2) {
        if let Some(h) = self.held.iter_mut().find(|h| h.finger == finger) {
            if h.cap == Cap::Grip {
                self.offset += pos - h.at;
                self.moved = true;
            }
            h.at = pos;
        }
    }

    fn press(&mut self, cap: Cap, now: f64, out: &mut Vec<Event>) {
        match cap {
            Cap::Char(c) => {
                if self.page == Page::Letters && self.shift > 0 {
                    out.push(Event::Text(c.to_uppercase().to_string()));
                } else {
                    out.push(Event::Text(c.to_string()));
                }
                if self.shift == 1 && self.page == Page::Letters && c.is_alphabetic() {
                    self.shift = 0;
                }
            }
            Cap::Key(k, _) => out.extend(key(k, Modifiers::NONE)),
            Cap::Clear => {
                out.extend(key(Key::A, Modifiers { ctrl: true, command: true, ..Default::default() }));
                out.extend(key(Key::Backspace, Modifiers::NONE));
            }
            Cap::Shift => {
                // Twice quickly: locked.
                self.shift = match self.shift {
                    0 => 1,
                    1 if now - self.shift_at < 0.4 => 2,
                    _ => 0,
                };
                self.shift_at = now;
            }
            Cap::Letters => self.go(Page::Letters),
            Cap::Numbers => self.go(Page::Numbers),
            Cap::Symbols => {
                self.shift = 0;
                self.go(Page::Symbols);
            }
            Cap::Hide => self.hidden = true,
            Cap::Grip => {}
        }
    }

    fn draw(&mut self, ctx: &egui::Context) {
        let field = ctx.memory(|m| m.focused()).filter(|_| ctx.egui_wants_keyboard_input());
        if field != self.field {
            self.turn_to(field);
        }
        self.area = None;
        self.frames += 1;
        // What is in the field is told in its first frame or two.
        self.settled |= self.frames > 2;
        let Some(field) = field.filter(|_| !self.hidden && self.settled) else { return };
        let screen = ctx.content_rect().shrink(8.0);
        let rows = rows(self.page, self.shift > 0);
        let units = rows.iter().map(|r| r.iter().map(|k| k.0).sum::<f32>()).fold(0.0, f32::max);
        const EDGE: f32 = 8.0;
        const GRIP: f32 = 16.0;
        let unit = ((screen.width() - 2.0 * EDGE) / units).min(if self.page == Page::Numbers { 56.0 } else { 62.0 });
        let mut high = ((screen.height() * 0.6 - GRIP - EDGE) / rows.len() as f32).clamp(28.0, 47.0);
        let over = ctx.read_response(field).map(|f| f.rect.expand(8.0));
        // A low and narrow screen: as high as fits above or below the field.
        if let Some(f) = over.filter(|_| units * unit > 0.6 * screen.width()) {
            let room = (f.min.y - screen.min.y).max(screen.max.y - f.max.y);
            high = high.min(((room - GRIP - EDGE) / rows.len() as f32).max(22.0));
        }
        let size = vec2(units * unit + 2.0 * EDGE, rows.len() as f32 * high + GRIP + EDGE);
        // Numbers at the right, letters in the middle; not over the field.
        let x = if self.page == Page::Numbers { screen.max.x - size.x } else { screen.center().x - size.x * 0.5 };
        let home = pos2(x, screen.max.y - 32.0 - size.y);
        let put = |p: Pos2| pos2(p.x.min(screen.max.x - size.x).max(screen.min.x), p.y.min(screen.max.y - size.y).max(screen.min.y));
        let mut r = Rect::from_min_size(put(home + self.offset), size);
        self.offset = r.min - home;
        if let Some(f) = over.filter(|f| !self.moved && f.intersects(r)) {
            let y = if f.min.y - size.y >= screen.min.y { f.min.y - size.y } else { f.max.y };
            let up = Rect::from_min_size(put(pos2(r.min.x, y)), size);
            // No room above or below: beside it.
            let left = Rect::from_min_size(put(pos2(f.min.x - size.x, r.min.y)), size);
            let right = Rect::from_min_size(put(pos2(f.max.x, r.min.y)), size);
            r = [up, left, right].into_iter().find(|q| !f.shrink(4.0).intersects(*q)).unwrap_or(r);
        }

        self.caps.clear();
        let grip = Rect::from_min_size(r.min, vec2(size.x, GRIP));
        self.caps.push((grip, Cap::Grip));
        for (j, row) in rows.iter().enumerate() {
            let wide: f32 = row.iter().map(|k| k.0).sum();
            let mut x = r.min.x + EDGE + (units - wide) * 0.5 * unit;
            for (w, cap) in row {
                let k = Rect::from_min_size(pos2(x, r.min.y + GRIP + j as f32 * high), vec2(w * unit, high));
                self.caps.push((k.shrink(2.5), *cap));
                x += w * unit;
            }
        }
        // Above dialogs, which are in front of all else. The area keeps the
        // view under it from taking the pointer.
        egui::Area::new(egui::Id::new("tablet_pad")).order(egui::Order::Tooltip).fixed_pos(r.min).constrain(false).show(ctx, |ui| {
            ui.allocate_exact_size(size, egui::Sense::hover());
            let p = ui.painter();
            p.rect(r, 6.0, Color32::from_rgb(222, 225, 230), Stroke::new(1.0, Color32::from_rgb(150, 155, 165)), egui::StrokeKind::Inside);
            let c = grip.center();
            p.rect_filled(Rect::from_center_size(c, vec2(44.0, 4.0)), 2.0, Color32::from_rgb(150, 155, 165));
            for (k, cap) in &self.caps[1..] {
                let down = self.held.iter().any(|h| h.cap == *cap);
                self.cap(p, *k, *cap, down);
            }
        });
        self.area = Some(r);
        if !self.held.is_empty() {
            ctx.request_repaint();
        }
    }

    fn cap(&self, p: &egui::Painter, r: Rect, cap: Cap, down: bool) {
        let lit = down || cap == Cap::Shift && self.shift > 0;
        let fill = match cap {
            _ if lit => Color32::from_rgb(150, 195, 240),
            Cap::Key(Key::Enter, _) => Color32::from_rgb(190, 215, 240),
            Cap::Char(_) => Color32::from_rgb(252, 252, 253),
            _ => Color32::from_rgb(236, 238, 241),
        };
        p.rect(r, 4.0, fill, Stroke::new(1.0, Color32::from_rgb(175, 180, 188)), egui::StrokeKind::Inside);
        let ink = Color32::from_rgb(25, 28, 34);
        let c = r.center();
        let line = Stroke::new(1.8, ink);
        let small = |t: &str| {
            let size = 14.0f32.min(r.width() * 1.7 / t.len().max(1) as f32);
            p.text(c, Align2::CENTER_CENTER, t, FontId::proportional(size), ink);
        };
        match cap {
            Cap::Char(' ') => {
                p.add(Shape::line([vec2(-22.0, -1.0), vec2(-22.0, 4.0), vec2(22.0, 4.0), vec2(22.0, -1.0)].map(|d| c + d).to_vec(), Stroke::new(1.5, ink)));
            }
            Cap::Char(x) => {
                let t = if self.page == Page::Letters && self.shift > 0 { x.to_uppercase().to_string() } else { x.to_string() };
                p.text(c, Align2::CENTER_CENTER, t, FontId::proportional(19.0), ink);
            }
            // Drawn: not every font has them.
            Cap::Key(Key::Backspace, _) => {
                p.add(Shape::closed_line([vec2(-12.0, 0.0), vec2(-5.0, -7.0), vec2(11.0, -7.0), vec2(11.0, 7.0), vec2(-5.0, 7.0)].map(|d| c + d).to_vec(), Stroke::new(1.5, ink)));
                p.line_segment([c + vec2(-1.0, -3.0), c + vec2(5.0, 3.0)], line);
                p.line_segment([c + vec2(-1.0, 3.0), c + vec2(5.0, -3.0)], line);
            }
            Cap::Key(k @ (Key::ArrowLeft | Key::ArrowRight), _) => {
                let s = if k == Key::ArrowLeft { -1.0 } else { 1.0 };
                p.line_segment([c - vec2(8.0 * s, 0.0), c + vec2(8.0 * s, 0.0)], line);
                p.add(Shape::line([vec2(3.0 * s, -5.0), vec2(8.0 * s, 0.0), vec2(3.0 * s, 5.0)].map(|d| c + d).to_vec(), line));
            }
            Cap::Shift => {
                let up = [vec2(0.0, -8.0), vec2(8.0, 0.0), vec2(4.0, 0.0), vec2(4.0, 6.0), vec2(-4.0, 6.0), vec2(-4.0, 0.0), vec2(-8.0, 0.0)].map(|d| c + d).to_vec();
                p.add(Shape::closed_line(up, Stroke::new(1.5, ink)));
                if self.shift == 2 {
                    p.line_segment([c + vec2(-5.0, 10.0), c + vec2(5.0, 10.0)], line);
                }
            }
            Cap::Hide => {
                p.rect_stroke(Rect::from_center_size(c - vec2(0.0, 3.0), vec2(22.0, 11.0)), 2.0, Stroke::new(1.5, ink), egui::StrokeKind::Middle);
                p.line_segment([c + vec2(-5.0, -1.0), c + vec2(5.0, -1.0)], Stroke::new(1.5, ink));
                p.add(Shape::line([vec2(-4.0, 6.0), vec2(0.0, 10.0), vec2(4.0, 6.0)].map(|d| c + d).to_vec(), Stroke::new(1.5, ink)));
            }
            Cap::Key(_, t) => small(t),
            Cap::Clear => small("Clear"),
            Cap::Letters => small("ABC"),
            Cap::Numbers => small("123"),
            Cap::Symbols => small("#+="),
            Cap::Grip => {}
        }
    }
}

const BACK: Cap = Cap::Key(Key::Backspace, "Back");
const DEL: Cap = Cap::Key(Key::Delete, "Del");
const LEFT: Cap = Cap::Key(Key::ArrowLeft, "Left");
const RIGHT: Cap = Cap::Key(Key::ArrowRight, "Right");
const TAB: Cap = Cap::Key(Key::Tab, "Tab");
const ESC: Cap = Cap::Key(Key::Escape, "Esc");
const ENTER: Cap = Cap::Key(Key::Enter, "Enter");

/// The rows of keys: how wide each is (in keys), and what it does.
fn rows(page: Page, shift: bool) -> Vec<Vec<(f32, Cap)>> {
    let of = |t: &str| t.chars().map(|c| (1.0, Cap::Char(c))).collect::<Vec<_>>();
    let and = |t: &str, more: &[(f32, Cap)]| [of(t), more.to_vec()].concat();
    match page {
        Page::Numbers => vec![
            and("789/", &[(1.2, BACK)]),
            and("456*", &[(1.2, DEL)]),
            and("123-", &[(1.2, Cap::Clear)]),
            and("0.=+", &[(1.2, TAB)]),
            and("()", &[(1.0, LEFT), (1.0, RIGHT), (1.2, ESC)]),
            vec![(1.0, Cap::Letters), (1.0, Cap::Hide), (1.0, Cap::Char(',')), (2.2, ENTER)],
        ],
        Page::Letters | Page::Symbols => {
            let [a, b, c] = match (page, shift) {
                (Page::Letters, _) => ["qwertyuiop", "asdfghjkl", "zxcvbnm,."],
                (_, false) => ["!@#$%^&*()", "-_=+/\\:;\"", "'?<>[],."],
                _ => ["{}|~`°±×÷Ø", "ñÑµ€£¥§©®", "²³½¼¿¡,."],
            };
            let turn = if page == Page::Letters { Cap::Symbols } else { Cap::Letters };
            vec![
                and("1234567890", &[(1.2, BACK)]),
                and(a, &[(1.2, DEL)]),
                and(b, &[(2.0, ENTER)]),
                [vec![(1.5, Cap::Shift)], of(c), vec![(0.7, Cap::Char(if page == Page::Letters { '-' } else { '\'' }))]].concat(),
                vec![(1.2, Cap::Numbers), (1.2, turn), (1.2, Cap::Clear), (3.4, Cap::Char(' ')), (1.0, LEFT), (1.0, RIGHT), (1.0, ESC), (1.2, Cap::Hide)],
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen with a field and a button that the keyboard covers.
    struct Screen {
        ctx: egui::Context,
        keys: Keys,
        text: String,
        t: f64,
        entered: u32,
        pressed: u32,
        /// Frames in which the field had not the focus.
        lost: u32,
        number: Option<f64>,
    }

    impl Screen {
        fn new(text: &str) -> Screen {
            let mut s = Screen { ctx: egui::Context::default(), keys: Keys::default(), text: text.into(), t: 0.0, entered: 0, pressed: 0, lost: 0, number: None };
            s.focus();
            s
        }

        fn focus(&mut self) {
            let s = self;
            s.frame(vec![]);
            let pos = pos2(100.0, 32.0);
            let button = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            s.frame(vec![Event::PointerMoved(pos), button(true)]);
            s.frame(vec![button(false)]);
            for _ in 0..4 {
                s.frame(vec![]);
            }
            s.lost = 0;
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.t += 0.016;
            let events = self.keys.take(events, self.t);
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180.0, 820.0))), time: Some(self.t), events, ..Default::default() };
            let ctx = self.ctx.clone();
            let mut out = ctx.run_ui(input, |ui| {
                self.keys.draw(ui.ctx());
                let back = ui.put(Rect::from_min_size(pos2(0.0, 300.0), vec2(1180.0, 520.0)), egui::Button::new("under"));
                self.pressed += back.clicked() as u32;
                let at = Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, 24.0));
                if let Some(n) = &mut self.number {
                    self.lost += !ui.put(at, egui::DragValue::new(n).update_while_editing(false)).has_focus() as u32;
                } else {
                    let r = ui.put(at, egui::TextEdit::singleline(&mut self.text).id("field".into()));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.entered += 1;
                    }
                    self.lost += !r.has_focus() as u32;
                }
                if let Some((id, t)) = said(ui.ctx()) {
                    self.keys.told(id, &t);
                }
            });
            out.textures_delta.clear();
        }

        fn at(&self, cap: Cap) -> Pos2 {
            self.keys.caps.iter().find(|c| c.1 == cap).unwrap_or_else(|| panic!("no key {cap:?}")).0.center()
        }

        /// As bevy_egui tells of a finger.
        fn tap(&mut self, cap: Cap) {
            let pos = self.at(cap);
            let touch = |phase| Event::Touch { device_id: egui::TouchDeviceId(0), id: TouchId(7), phase, pos, force: None };
            let button = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![touch(TouchPhase::Start), Event::PointerMoved(pos), button(true)]);
            self.frame(vec![]);
            self.frame(vec![touch(TouchPhase::End), button(false), Event::PointerGone]);
            self.frame(vec![]);
        }

        fn click(&mut self, cap: Cap) {
            let pos = self.at(cap);
            let button = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }
    }

    #[test]
    fn numbers_are_typed_and_the_pad_stays() {
        let mut s = Screen::new("25");
        assert_eq!(s.keys.page, Page::Numbers);
        s.tap(Cap::Clear);
        assert_eq!(s.text, "");
        for c in "=12.5+(3)".chars() {
            s.tap(Cap::Char(c));
            assert!(s.keys.area.is_some(), "still there after {c}");
        }
        assert_eq!(s.text, "=12.5+(3)");
        s.tap(BACK);
        s.tap(LEFT);
        s.tap(DEL);
        assert_eq!(s.text, "=12.5+(");
        s.click(Cap::Char('7'));
        assert_eq!(s.text, "=12.5+(7");
        assert_eq!((s.lost, s.pressed, s.entered), (0, 0, 0), "the field kept the focus, and nothing under the pad was pressed");
        s.tap(ENTER);
        assert_eq!((s.entered, s.pressed), (1, 0));
        assert!(s.keys.area.is_none(), "it goes with the focus");
    }

    /// The usual number field: digits though it is emptied first.
    #[test]
    fn a_number_field_gets_the_pad() {
        let mut s = Screen::new("");
        s.number = Some(25.0);
        s.ctx.memory_mut(|m| m.stop_text_input());
        s.focus();
        assert_eq!(s.keys.page, Page::Numbers);
        s.tap(Cap::Clear);
        s.tap(Cap::Char('4'));
        s.tap(Cap::Char('2'));
        assert_eq!((s.keys.page, s.lost, s.pressed), (Page::Numbers, 0, 0));
        s.tap(ENTER);
        assert_eq!(s.number, Some(42.0));
    }

    #[test]
    fn letters_for_text() {
        let mut s = Screen::new("Bracket");
        assert_eq!(s.keys.page, Page::Letters);
        s.tap(Cap::Clear);
        s.tap(Cap::Shift);
        s.tap(Cap::Char('a'));
        s.tap(Cap::Char('b'));
        s.tap(Cap::Char(' '));
        s.tap(Cap::Symbols);
        s.tap(Cap::Char('#'));
        s.tap(Cap::Numbers);
        s.tap(Cap::Char('4'));
        s.tap(Cap::Letters);
        s.tap(Cap::Char('q'));
        assert_eq!(s.text, "Ab #4q");
        // Twice: locked.
        let p = s.at(Cap::Shift);
        for _ in 0..2 {
            let mut out = vec![];
            s.keys.down(None, p, s.t, &mut out);
            s.keys.held.clear();
        }
        s.tap(Cap::Char('x'));
        s.tap(Cap::Char('y'));
        assert_eq!(s.text, "Ab #4qXY");
        assert_eq!((s.lost, s.pressed), (0, 0));
        s.tap(Cap::Hide);
        assert!(s.keys.area.is_none() && s.lost == 0);
    }

    /// Two fingers at a time, and one that holds Back down.
    #[test]
    fn fingers_overlap_and_a_held_key_repeats() {
        let mut s = Screen::new("Name");
        let (a, b) = (s.at(Cap::Char('a')), s.at(Cap::Char('l')));
        let touch = |id, phase, pos| Event::Touch { device_id: egui::TouchDeviceId(0), id: TouchId(id), phase, pos, force: None };
        s.frame(vec![touch(1, TouchPhase::Start, a)]);
        s.frame(vec![touch(2, TouchPhase::Start, b)]);
        s.frame(vec![touch(1, TouchPhase::End, a)]);
        s.frame(vec![touch(2, TouchPhase::End, b)]);
        assert_eq!(s.text, "Nameal");
        let back = s.at(BACK);
        s.frame(vec![touch(3, TouchPhase::Start, back)]);
        for _ in 0..80 {
            s.frame(vec![]);
        }
        s.frame(vec![touch(3, TouchPhase::End, back)]);
        assert_eq!(s.text, "");
    }

    #[test]
    fn it_keeps_off_the_field_and_on_the_screen() {
        for (w, h) in [(1180.0, 820.0), (820.0, 1180.0), (390.0, 760.0), (760.0, 390.0)] {
            for y in [30.0, 0.5 * h, h - 40.0] {
                for page in [Page::Numbers, Page::Letters, Page::Symbols] {
                    let ctx = egui::Context::default();
                    let mut keys = Keys::default();
                    let mut text = String::new();
                    let field = Rect::from_min_size(pos2(w - 150.0, y), vec2(130.0, 24.0));
                    for i in 0..5 {
                        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))), ..Default::default() };
                        let mut out = ctx.run_ui(input, |ui| {
                            keys.draw(ui.ctx());
                            if keys.field.is_some() {
                                keys.go(page);
                            }
                            let r = ui.put(field, egui::TextEdit::singleline(&mut text).id("field".into()));
                            if i == 0 {
                                r.request_focus();
                            }
                        });
                        out.textures_delta.clear();
                    }
                    let r = keys.area.expect("shown");
                    assert!(r.min.x >= 0.0 && r.min.y >= 0.0 && r.max.x <= w && r.max.y <= h, "{w}x{h} {page:?}: {r:?}");
                    assert!(!r.intersects(field), "{w}x{h} {page:?} at {y}: {r:?} over {field:?}");
                }
            }
        }
    }

    #[test]
    fn what_is_a_number() {
        for t in ["25", "-3.5", "10.00 mm", "45°", "=\"Width\" * 2", "1/2", "(3+4)"] {
            assert!(numeric(t), "{t}");
        }
        for t in ["", "Bracket", "4BC2 engine", "Ask anything"] {
            assert!(!numeric(t), "{t}");
        }
    }
}
