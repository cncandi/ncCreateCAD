//! The language of the interface: German or English.
//!
//! The code says everything in English. Where text is laid out (`REWRITE` in
//! `vendor/epaint`), a text that is in `assets/lang/de.txt` is shown in German;
//! one that is not stays English. What one types is never touched. What a
//! document keeps (names of features, the title block) is said in the language
//! of the interface when it is made (`mendy_document::say`), and then stays.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

use bevy_egui::egui::{self, FontFamily, text::LayoutJob};

/// Their own name, and the code.
pub const ALL: [(&str, &str); 2] = [("English", "en-US"), ("Deutsch", "de-DE")];
pub const DE: u8 = 1;

const WORDS: &str = include_str!("../assets/lang/de.txt");
/// Longer texts are what one wrote, or read from a file.
const LONGEST: usize = 3000;

static NOW: AtomicU8 = AtomicU8::new(0);
/// What was looked up lately, in the language in use.
static SEEN: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

/// A text with values in it: what stands around them.
struct Pattern {
    fixed: Vec<String>,
    /// The German, and which value follows each piece but the last.
    german: Vec<String>,
    order: Vec<usize>,
    letters: usize,
}

struct Table {
    words: HashMap<String, String>,
    /// Those that say the most first.
    patterns: Vec<Pattern>,
}

fn rows() -> impl Iterator<Item = (String, String)> {
    let plain = |t: &str| t.replace("\\\\", "\u{1}").replace("\\n", "\n").replace('\u{1}', "\\");
    WORDS.lines().filter(|l| !l.starts_with('#')).filter_map(move |l| l.split_once('\t').map(|(a, b)| (plain(a), plain(b))))
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Table { words: HashMap::new(), patterns: vec![] };
        for (en, de) in rows() {
            if !en.contains("{}") {
                t.words.insert(ends(&en).0.to_lowercase(), ends(&de).0.to_string());
                continue;
            }
            let fixed: Vec<String> = en.split("{}").map(String::from).collect();
            let (mut german, mut order, mut rest) = (vec![], vec![], de.as_str());
            // "{}" in the same order, or "{1} ... {0}".
            while let Some((i, n, long)) = rest.char_indices().find_map(|(i, _)| {
                let r = &rest.as_bytes()[i..];
                match r {
                    [b'{', b'}', ..] => Some((i, order.len(), 2)),
                    [b'{', d, b'}', ..] if d.is_ascii_digit() => Some((i, (d - b'0') as usize, 3)),
                    _ => None,
                }
            }) {
                german.push(rest[..i].to_string());
                order.push(n);
                rest = &rest[i + long..];
            }
            german.push(rest.to_string());
            let letters = fixed.iter().flat_map(|f| f.chars()).filter(|c| c.is_alphabetic()).count();
            t.patterns.push(Pattern { fixed, german, order, letters });
        }
        t.patterns.sort_by_key(|p| std::cmp::Reverse(p.letters));
        t
    })
}

/// A text without the colon or dots at its end, and those.
fn ends(t: &str) -> (&str, &str) {
    let cut = t.trim_end_matches(['.', '…', ':', ' ']);
    // A sentence keeps its full stop.
    if t[cut.len()..].trim() == "." { (t, "") } else { t.split_at(cut.len()) }
}

/// A word or a name, as it is in the table.
fn word(t: &str) -> Option<&'static str> {
    table().words.get(&t.to_lowercase()).map(String::as_str)
}

/// The text in the language, or None: it stays as it is.
pub fn translate(text: &str, l: u8) -> Option<String> {
    if l != DE || text.len() > LONGEST || !text.contains(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let body = text.trim();
    let (before, after) = text.split_once(body).unwrap_or(("", ""));
    let done = said(body, 0);
    // The key as it is written on a German keyboard.
    let keys = |t: &str| t.replace("Ctrl+", "Strg+");
    if done.is_none() && !body.contains("Ctrl+") {
        return None;
    }
    Some(format!("{before}{}{after}", keys(done.as_deref().unwrap_or(body))))
}

fn said(t: &str, deep: u8) -> Option<String> {
    // "Part · 5 minutes ago"
    if t.contains(" · ") {
        let mut any = false;
        let all: Vec<String> = t.split(" · ").map(|p| said(p, deep).inspect(|_| any = true).unwrap_or_else(|| p.into())).collect();
        return any.then(|| all.join(" · "));
    }
    whole(t).or_else(|| filled(t, deep)).or_else(|| parts(t)).or_else(|| several(t, deep))
}

fn whole(t: &str) -> Option<String> {
    let (body, end) = ends(t);
    if let Some(w) = word(body) {
        return Some(format!("{w}{end}"));
    }
    // "Extruded\nBoss/Base" on the ribbon.
    if !body.contains('\n') || body.len() > 60 {
        return None;
    }
    let w = word(&body.replace("\n/", "/").replace("/\n", "/").replace('\n', " "))?;
    Some(format!("{}{end}", two_rows(w)))
}

/// Broken near the middle, for a button.
fn two_rows(w: &str) -> String {
    let width = |s: &str| s.chars().count();
    if width(w) < 11 || w.contains('\n') {
        return w.to_string();
    }
    let at = w.char_indices().filter(|&(i, c)| i > 0 && (c == ' ' || w[..i].ends_with('/')));
    let best = at.min_by_key(|&(i, _)| width(&w[..i]).abs_diff(width(&w[i..])));
    best.map_or_else(|| w.to_string(), |(i, _)| format!("{}\n{}", w[..i].trim_end(), w[i..].trim_start()))
}

/// Texts with values in them: "Body 2 of 5".
fn filled(t: &str, deep: u8) -> Option<String> {
    table().patterns.iter().find_map(|p| {
        let values = p.values(t)?;
        // A few letters may stand in any name: only between numbers.
        if p.letters < 6 && !values.iter().all(|v| v.is_empty() || v.starts_with(|c: char| c.is_ascii_digit() || c == '-') || word(ends(v).0).is_some()) {
            return None;
        }
        let mut out = p.german[0].clone();
        for (n, after) in p.order.iter().zip(&p.german[1..]) {
            let v = values[*n];
            let known = if deep < 3 && v.contains(|c: char| c.is_ascii_alphabetic()) { said(v.trim(), deep + 1) } else { None };
            match known {
                Some(w) => out += &v.replacen(v.trim(), &w, 1),
                None => out += v,
            }
            out += after;
        }
        Some(out)
    })
}

impl Pattern {
    fn values<'a>(&self, t: &'a str) -> Option<Vec<&'a str>> {
        let (first, last) = (self.fixed.first()?, self.fixed.last()?);
        if t.len() < first.len() + last.len() {
            return None;
        }
        let mut rest = t.strip_prefix(first.as_str())?.strip_suffix(last.as_str())?;
        let mut out = vec![];
        for f in &self.fixed[1..self.fixed.len() - 1] {
            // Two values side by side: all of it is the first.
            let i = if f.is_empty() { rest.len() } else { rest.find(f.as_str())? };
            out.push(&rest[..i]);
            rest = &rest[(i + f.len()).min(rest.len())..];
        }
        out.push(rest);
        Some(out)
    }
}

/// Texts of a known word and something more.
fn parts(t: &str) -> Option<String> {
    // "New (Ctrl+N)"
    if let Some(i) = t.rfind(" (") && t.ends_with(')') && let Some(w) = whole(&t[..i]) {
        return Some(format!("{w}{}", &t[i..]));
    }
    // "Solid Bodies(1)"
    if let Some(i) = t.rfind('(') && t.ends_with(')') && t[i + 1..t.len() - 1].bytes().all(|b| b.is_ascii_digit()) && let Some(w) = whole(&t[..i]) {
        return Some(format!("{w}{}", &t[i..]));
    }
    // "Editing Part1", in the status bar.
    if let Some(name) = t.strip_prefix("Editing ") {
        return word("Editing").map(|w| format!("{w}: {name}"));
    }
    // "System Options - General", "Mass: 12 g"
    for sep in [" - ", ": "] {
        if let Some((a, b)) = t.split_once(sep) {
            let (x, y) = (whole(a), whole(b));
            // Two words, or a label and a value; not a sentence of the program.
            if x.is_some() && (y.is_some() || sep == ": ") {
                return Some(format!("{}{sep}{}", x.as_deref().unwrap_or(a), y.as_deref().unwrap_or(b)));
            }
        }
    }
    // "*Front", a view of its own.
    if let Some(w) = t.strip_prefix('*').and_then(word) {
        return Some(format!("*{w}"));
    }
    // "Hide Origin", "Show Floor Grid"
    let (verb, rest) = t.split_once(' ')?;
    if matches!(verb, "Show" | "Hide") && let (Some(v), Some(w)) = (word(verb), word(ends(rest).0)) {
        return Some(format!("{w} {}", v.to_lowercase()));
    }
    None
}

/// The name of a new document: "Part1".
pub fn first(base: &str) -> String {
    let _ = mendy_document::SAY.set(say);
    mendy_document::numbered(base, 1)
}

/// Lines, or sentences, that are put together where they are shown.
fn several(t: &str, deep: u8) -> Option<String> {
    if deep > 3 {
        return None;
    }
    if t.contains('\n') {
        let mut any = false;
        let lines: Vec<String> = t.split('\n').map(|l| said(l.trim(), deep + 1).inspect(|_| any = true).map_or_else(|| l.to_string(), |w| l.replacen(l.trim(), &w, 1))).collect();
        return any.then(|| lines.join("\n"));
    }
    // From the longest beginning that is known.
    t.rmatch_indices(". ").find_map(|(i, _)| Some(format!("{} {}", whole(&t[..=i]).or_else(|| filled(&t[..=i], deep + 1))?, said(t[i + 2..].trim(), deep + 1)?)))
}

/// `mendy_document::say`: what a document keeps, in the language in use.
fn say(text: &str) -> Option<String> {
    translate(text, crate::prefs::get().language)
}

/// `REWRITE`: what is shown instead of this text.
fn rewrite(job: &LayoutJob) -> Option<String> {
    let l = NOW.load(Ordering::Relaxed);
    let changed = crate::shortcuts::changed();
    // Text boxes keep the spaces at the end of their lines; nothing else does.
    if (l == 0 && !changed) || job.keep_trailing_whitespace || job.sections.len() != 1 {
        return None;
    }
    if matches!(&job.sections[0].format.font_id.family, FontFamily::Name(n) if &**n == "sheet") {
        return None;
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_default();
    if let Some(t) = seen.get(&job.text) {
        return t.clone();
    }
    let keyed = changed.then(|| crate::shortcuts::in_tip(&job.text)).flatten();
    let done = translate(keyed.as_deref().unwrap_or(&job.text), l).or(keyed);
    if seen.len() > 4000 {
        seen.clear();
    }
    seen.insert(job.text.clone(), done.clone());
    done
}

/// Texts are looked up anew: a shortcut or the language changed.
pub fn forget() {
    *SEEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// At the start of a frame: the language of the options. True if it changed.
pub fn follow() -> bool {
    let _ = egui::epaint::text::REWRITE.set(rewrite);
    let l = crate::prefs::get().language;
    if NOW.swap(l, Ordering::Relaxed) == l {
        return false;
    }
    forget();
    true
}

/// Tools > Language: each by its own name, for who cannot read the one shown.
pub fn menu(ui: &mut egui::Ui) {
    crate::icons::submenu(ui, crate::icons::Icon::Globe, "Language", |ui| {
        let mut p = crate::prefs::get();
        for (i, (name, _)) in ALL.iter().enumerate() {
            if crate::icons::menu_toggle(ui, p.language as usize == i, crate::icons::Icon::Globe, name).clicked() {
                p.language = i as u8;
                let _ = crate::prefs::set(p);
                keep();
                ui.close();
            }
        }
    });
}

/// The browser keeps no options, but the language, the keys, the icons, the view cube and the mouse, among its files.
pub const KEPT: &str = "settings:";

pub fn keep() {
    if crate::platform::WEB {
        let p = crate::prefs::get();
        let text = serde_json::json!({ "language": ALL[p.language as usize].1, "keys": crate::shortcuts::text(), "icon_size": p.icon_size, "icon_text": p.icon_text, "view_cube": p.view_cube, "middle_turns": p.middle_turns }).to_string();
        crate::platform::with_host(|h| {
            (h.files_put)(KEPT, &text, Box::new(|r| {
                if let Err(e) = r {
                    bevy::log::warn!("the settings are not kept in the browser: {e}");
                }
            }))
        });
    }
}

pub fn load_from_browser() {
    crate::platform::with_host(|h| {
        (h.files_get)(KEPT, Box::new(|r| {
            let Some(v) = r.ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { return };
            let mut p = crate::prefs::get();
            if let Some(i) = ALL.iter().position(|a| Some(a.1) == v["language"].as_str()) {
                p.language = i as u8;
            }
            if let Some(s) = v["icon_size"].as_u64() {
                p.icon_size = s.min(255) as u8;
            }
            p.view_cube = v["view_cube"].as_bool().unwrap_or(p.view_cube);
            p.middle_turns = v["middle_turns"].as_bool().unwrap_or(p.middle_turns);
            p.icon_text = v["icon_text"].as_bool().unwrap_or(p.icon_text);
            let _ = crate::prefs::set(p);
            crate::shortcuts::take_text(v["keys"].as_str().unwrap_or_default());
            crate::platform::wake();
        }))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_whole() {
        let mut seen = std::collections::HashSet::new();
        for (en, de) in rows() {
            assert!(!en.trim().is_empty() && !de.trim().is_empty(), "{en}|{de}");
            assert!(seen.insert(ends(&en).0.to_lowercase()), "twice: {en}");
            // Each value is said once.
            let n = en.matches("{}").count();
            let numbered = (0..n).all(|i| de.matches(&format!("{{{i}}}")).count() == 1);
            assert!(de.matches("{}").count() == n || numbered, "{en}|{de}");
        }
        assert_eq!(seen.len(), WORDS.lines().filter(|l| !l.starts_with('#')).count());
        assert!(seen.len() > 4000);
        assert!(table().patterns.iter().all(|p| p.order.len() + 1 == p.fixed.len()));
    }

    #[test]
    fn texts_are_found() {
        let de = |t: &str| translate(t, DE);
        assert_eq!(de("Save").as_deref(), Some("Speichern"));
        assert_eq!(de("SAVE").as_deref(), Some("Speichern"));
        assert_eq!(de("Save As...").as_deref(), Some("Speichern unter..."));
        assert_eq!(de("  System Options  ").as_deref(), Some("  Systemoptionen  "));
        assert_eq!(de("Save (Ctrl+S)").as_deref(), Some("Speichern (Strg+S)"));
        assert_eq!(de("System Options - General").as_deref(), Some("Systemoptionen - Allgemein"));
        assert_eq!(de("Solid Bodies(12)").as_deref(), Some("Volumenkörper(12)"));
        assert_eq!(de("Mass: 12 g").as_deref(), Some("Masse: 12 g"));
        assert_eq!(de("Extruded\nCut").as_deref(), Some("Linear ausgetragener\nSchnitt"));
        // With values, one of them a text of its own.
        assert_eq!(de("Body 2 of 5").as_deref(), Some("Körper 2 von 5"));
        assert_eq!(de("The dome could not be made: The face has no size.").as_deref(), Some("Die Kuppel konnte nicht erzeugt werden: Die Fläche hat keine Größe."));
        assert_eq!(de("The sketch is empty. Select a sketch.").as_deref(), Some("Die Skizze ist leer. Skizze auswählen."));
        assert_eq!(de("Part · 5 minutes ago").as_deref(), Some("Teil · vor 5 Minuten"));
        assert_eq!(de("Drawing · 1 hour ago").as_deref(), Some("Zeichnung · vor 1 Stunde"));
        // Names stay, and so do numbers.
        for t in ["Sketch1", "Boss-Extrude2", "12.5 mm", "", "Something nobody translated", "Cover of the box", "D1@Sketch1"] {
            assert_eq!(de(t), None, "{t}");
        }
        assert_eq!(translate("Save", 0), None);
    }
}
