//! Programs in the words of the machines' controls.

use crate::path::{For, Hole, How, Move, Path, Step, drilled};
use crate::{Job, n};
use glam::{DMat3, DVec3};
use mendy_document::cam::{Coolant, Post, Rotary, SetupKind, Tool};
use std::fmt::Write;

/// One program: what to add to its name, and its text.
#[derive(Clone, Debug)]
pub struct Program {
    pub tail: String,
    pub text: String,
    /// Which of the paths are in it.
    pub paths: std::ops::Range<usize>,
}

struct Out<'a> {
    job: &'a Job,
    post: Post,
    s: String,
    line: u32,
    /// Where the control thinks it is, as written.
    at: [Option<String>; 3],
    feed: Option<String>,
    cycle: bool,
    lathe: bool,
    /// Feeds are minutes for each move now (G93).
    timed: bool,
    /// The table's two angles as last given, degrees; and in words.
    table: [f64; 2],
    turned: [Option<String>; 2],
    /// The control follows the table by itself just now.
    follows: bool,
}

/// Only what every control reads.
fn plain(t: &str) -> String {
    t.chars().map(|c| match c { '(' | '[' => ' ', ')' | ']' => ' ', '°' => ' ', c if c.is_ascii() && !c.is_control() => c.to_ascii_uppercase(), _ => '-' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Out<'_> {
    fn unit(&self) -> f64 {
        if self.job.cam.machine.inch { 1.0 / 25.4 } else { 1.0 }
    }

    /// A length, always with a point.
    fn num(&self, mm: f64) -> String {
        let (x, d) = (mm * self.unit(), if self.job.cam.machine.inch { 4 } else { 3 });
        let s = format!("{x:.d$}");
        let s = s.trim_end_matches('0');
        let s = if s.ends_with('.') { format!("{s}0") } else { s.to_string() };
        if s == "-0.0" { "0.0".into() } else { s }
    }

    fn put(&mut self, t: &str) {
        if self.post == Post::Sinumerik {
            self.line += 10;
            let _ = write!(self.s, "N{} ", self.line);
        }
        self.s.push_str(t);
        self.s.push('\n');
    }

    fn say(&mut self, t: &str) {
        let t = plain(t);
        if self.post == Post::Sinumerik { let _ = writeln!(self.s, "; {t}"); } else { let _ = writeln!(self.s, "({t})"); }
    }

    /// Its words for a place, those that change.
    fn place(&mut self, p: DVec3, all: bool) -> String {
        let x = if self.lathe && self.post != Post::Grbl { p.x * 2.0 } else { p.x };
        let m = &self.job.cam.machine;
        // Round the axis: Y is an angle, and X goes along the axis.
        let round = self.job.roll.map(|r| self.deg((p.y / r.r).to_degrees()));
        let names = match (round.is_some(), m.rotary) { (false, _) => ["X", "Y", "Z"], (true, Rotary::B) => ["Y", "B", "Z"], _ => ["X", "A", "Z"] };
        let v = [(names[0], x), (names[1], p.y), (names[2], p.z)];
        let mut t = String::new();
        for (i, (k, x)) in v.into_iter().enumerate() {
            if self.lathe && i == 1 {
                continue;
            }
            let x = match &round { Some(a) if i == 1 => a.clone(), _ => self.num(x) };
            if all || self.at[i].as_ref() != Some(&x) {
                let _ = write!(t, " {k}{x}");
                self.at[i] = Some(x);
            }
        }
        t
    }

    /// An angle as the machine counts it.
    fn deg(&self, a: f64) -> String {
        let a = if self.job.cam.machine.reversed { -a } else { a };
        let s = format!("{a:.4}");
        let s = s.trim_end_matches('0');
        let s = if s.ends_with('.') { format!("{s}0") } else { s.to_string() };
        if s == "-0.0" { "0.0".into() } else { s }
    }

    /// Feeds as minutes for the move (true), or as a speed.
    fn time(&mut self, on: bool) -> &'static str {
        if self.timed == on {
            return "";
        }
        self.timed = on;
        self.feed = None;
        if on { "G93 " } else { "G94 " }
    }

    /// One straight piece while an axis turns: it takes as long as it is by the
    /// feed at the end of the tool.
    fn swing(&mut self, words: &str, long: f64, m: &Move) {
        if words.is_empty() {
            return;
        }
        if m.why == For::Rapid {
            let g = self.time(false);
            self.put(&format!("{g}G0{words}"));
            return;
        }
        let g = self.time(true);
        let f = (m.feed / long.max(1e-3)).clamp(0.001, 99999.0);
        self.put(&format!("{g}G1{words} F{f:.3}"));
    }

    /// The table's angles for a tool that goes up along `a` in the part, the
    /// nearest to those it has.
    fn angles(&self, a: DVec3) -> [f64; 2] {
        let tilt = a.z.clamp(-1.0, 1.0).acos().to_degrees();
        if tilt < 1e-3 {
            return [0.0, self.table[1]];
        }
        let at = a.y.atan2(a.x).to_degrees();
        let c = if self.job.cam.machine.rotary == Rotary::Bc { 180.0 } else { 90.0 } - at;
        [tilt, c - ((c - self.table[1]) / 360.0).round() * 360.0]
    }

    /// A place of the part once the table has turned.
    fn carried(&self, p: DVec3, [t, c]: [f64; 2]) -> DVec3 {
        let q = DVec3::from(self.job.cam.machine.pivot);
        let lean = if self.job.cam.machine.rotary == Rotary::Bc { DMat3::from_rotation_y(t.to_radians()) } else { DMat3::from_rotation_x(t.to_radians()) };
        q + lean * (DMat3::from_rotation_z(c.to_radians()) * (p - q))
    }

    /// The words for the two angles, those that change.
    fn turn_words(&mut self, [t, c]: [f64; 2]) -> String {
        let w = self.job.cam.machine.rotary.letter();
        let mut s = String::new();
        for (i, (k, x)) in [(w, t), ("C", c)].into_iter().enumerate() {
            let x = self.deg(x);
            if self.turned[i].as_ref() != Some(&x) {
                let _ = write!(s, " {k}{x}");
                self.turned[i] = Some(x);
            }
        }
        self.table = [t, c];
        s
    }

    /// To a place while the tool comes to lean that way.
    fn lean(&mut self, from: DVec3, m: &Move, up: DVec3) {
        let (was, to) = (self.table, self.angles(up));
        if self.follows {
            let t = self.place(m.to, false) + &self.turn_words(to);
            if t.is_empty() {
                return;
            }
            if m.why == For::Rapid { self.put(&format!("G0{t}")) } else { let f = self.feed(m.feed, 1.0); self.put(&format!("G1{t}{f}")) }
            return;
        }
        // Each axis goes evenly: in pieces so short that the end of the tool
        // keeps to its way.
        let k = ((to[0] - was[0]).abs().max((to[1] - was[1]).abs()) / 1.0).ceil().max(1.0) as usize;
        let long = from.distance(m.to) / k as f64;
        for i in 1..=k {
            let s = i as f64 / k as f64;
            let a = [was[0] + (to[0] - was[0]) * s, was[1] + (to[1] - was[1]) * s];
            let p = self.carried(from.lerp(m.to, s), a);
            let t = self.place(p, false) + &self.turn_words(a);
            // (Where only the table turns: so fast that the skin of the block
            // goes at the feed.)
            let size = (self.job.block.hi - self.job.block.lo).length() / 2.0;
            let arc = ((to[0] - was[0]).abs().max((to[1] - was[1]).abs())).to_radians() / k as f64 * size * 0.2;
            self.swing(&t, long.max(arc), m);
        }
    }

    fn feed(&mut self, f: f64, rpm: f64) -> String {
        // Per turn on a lathe.
        let t = if self.lathe && self.post != Post::Grbl { format!("{:.4}", f / rpm.max(1.0) * self.unit()) } else if self.job.cam.machine.inch { format!("{:.2}", f * self.unit()) } else { format!("{:.1}", f) };
        if self.feed.as_ref() == Some(&t) {
            return String::new();
        }
        self.feed = Some(t.clone());
        format!(" F{t}")
    }

    fn end_cycle(&mut self) {
        if self.cycle {
            self.put("G80");
            self.cycle = false;
        }
    }

    fn go(&mut self, from: DVec3, m: &Move, rpm: f64) {
        self.end_cycle();
        if let Some(r) = self.job.roll && (from.y - m.to.y).abs() > 1e-7 {
            let t = self.place(m.to, false);
            self.swing(&t, r.long(from, m.to), m);
            return;
        }
        match m.how {
            How::Lean(a) => self.lean(from, m, a),
            How::Thread(pitch) => {
                let t = self.place(m.to, false);
                let k = self.num(pitch);
                self.put(&match self.post { Post::Fanuc | Post::Haas => format!("G32{t} F{k}"), _ => format!("G33{t} K{k}") });
                self.feed = None;
            }
            How::Arc { center, cw } => {
                let was = self.at.clone();
                let whole = from.truncate().distance(m.to.truncate()) < 1e-6;
                let t = self.place(m.to, false);
                let moved = was[0] != self.at[0] || was[1] != self.at[1];
                if !moved && !whole {
                    // So short that it would be read as a whole turn.
                    if !t.is_empty() {
                        let f = self.feed(m.feed, rpm);
                        self.put(&format!("G1{t}{f}"));
                    }
                    return;
                }
                let f = self.feed(m.feed, rpm);
                let (i, j) = (self.num(center.x - from.x), self.num(center.y - from.y));
                self.put(&format!("{}{t} I{i} J{j}{f}", if cw { "G2" } else { "G3" }));
            }
            How::Line => {
                let t = self.place(m.to, false);
                if t.is_empty() {
                    return;
                }
                if m.why == For::Rapid {
                    self.put(&format!("G0{t}"));
                } else {
                    let g = self.time(false);
                    let f = self.feed(m.feed, rpm);
                    self.put(&format!("{g}G1{t}{f}"));
                }
            }
        }
    }

    fn hole(&mut self, h: &Hole, over: f64, rpm: f64) -> Result<(), String> {
        let g = self.time(false).trim();
        if !g.is_empty() {
            self.put(g);
        }
        let full = !self.lathe && matches!(self.post, Post::LinuxCnc | Post::Mach3 | Post::Fanuc | Post::Haas);
        if let Some((pitch, left)) = h.tap {
            match self.post {
                Post::Grbl => return Err("This control cannot tap. Use a thread mill.".into()),
                Post::LinuxCnc => {
                    let up = h.at.extend(over);
                    self.go(up, &Move { to: up, how: How::Line, why: For::Rapid, feed: 0.0 }, rpm);
                    let t = self.place(h.at.extend(h.from), false);
                    self.put(&format!("G0{t}"));
                    self.put(&format!("G33.1 Z{} K{}", self.num(h.to), self.num(pitch)));
                    let t = self.place(up, false);
                    self.put(&format!("G0{t}"));
                    return Ok(());
                }
                Post::Sinumerik => {
                    let up = h.at.extend(over);
                    let t = self.place(up, false);
                    self.put(&format!("G0{t}"));
                    let t = self.place(h.at.extend(h.from), false);
                    self.put(&format!("G0{t}"));
                    let k = if left { format!("-{}", self.num(pitch)) } else { self.num(pitch) };
                    self.put("SPOS=0");
                    self.put(&format!("G331 Z{} K{k} S{}", self.num(h.to), n(rpm)));
                    self.put(&format!("G332 Z{} K{k}", self.num(h.from)));
                    let t = self.place(up, false);
                    self.put(&format!("G0{t}"));
                    self.put(&format!("S{} M3", n(rpm)));
                    return Ok(());
                }
                _ if self.lathe => return Err("Tapping on the lathe is only written for LinuxCNC and Sinumerik.".into()),
                _ => {}
            }
        }
        if !full {
            let mut at = h.at.extend(over);
            for m in drilled(h, over) {
                self.go(at, &m, rpm);
                at = m.to;
                if h.dwell > 0.0 && m.why == For::Plunge && (m.to.z - h.to).abs() < 1e-9 {
                    self.dwell(h.dwell);
                }
            }
            return Ok(());
        }
        if !self.cycle {
            // Over the first, at the height it comes back to.
            let t = self.place(h.at.extend(over), false);
            if !t.is_empty() {
                self.put(&format!("G0{t}"));
            }
        }
        let peck = h.peck > 0.0 && h.peck < h.from - h.to;
        let code = match h.tap { Some((_, true)) => "G74", Some(_) => "G84", None if h.ream => "G85", None if peck => "G83", None if h.dwell > 0.0 => "G82", None => "G81" };
        self.feed = None;
        let f = self.feed(h.feed, rpm);
        self.at = [const { None }; 3];
        let t = self.place(h.at.extend(h.to), true);
        let mut t = format!("G98 {code}{t} R{}", self.num(h.from));
        if peck {
            let _ = write!(t, " Q{}", self.num(h.peck));
        } else if h.dwell > 0.0 && code == "G82" {
            t += &match self.post { Post::Fanuc | Post::Haas => format!(" P{}", (h.dwell * 1000.0).round()), _ => format!(" P{}", n(h.dwell)) };
        }
        self.put(&(t + &f));
        self.at[2] = Some(self.num(over));
        self.cycle = true;
        Ok(())
    }

    fn dwell(&mut self, s: f64) {
        self.put(&match self.post { Post::Sinumerik => format!("G4 F{}", n(s)), Post::Fanuc | Post::Haas => format!("G4 P{}", (s * 1000.0).round()), _ => format!("G4 P{}", n(s)) });
    }
}

/// How a table with A or B on a C turns the first setup into this one,
/// degrees; an error tells how the setup would have to be turned for it.
pub fn turned(base: DMat3, now: DMat3, r: Rotary) -> Result<Option<[f64; 2]>, String> {
    if r == Rotary::None {
        return Ok(None);
    }
    if r.round() {
        // One axis alone: X stays.
        if base.x_axis.dot(now.x_axis) < 0.999999 {
            return Err(format!("The {} axis turns the part about X only: X of this setup has to go the same way as in the first.", r.letter()));
        }
        let z = base.transpose() * now.z_axis;
        let a = z.y.atan2(z.z).to_degrees();
        return Ok(Some([if a <= -179.9999 { 180.0 } else { a }, 0.0]));
    }
    let up = base.transpose() * now.z_axis;
    let x = base.transpose() * now.x_axis;
    let tilt = up.z.clamp(-1.0, 1.0).acos();
    // First about Z until it leans over the other axis' plane, then tilted.
    let c = if tilt < 1e-9 { -(x.y.atan2(x.x)) } else if r == Rotary::Ac { std::f64::consts::FRAC_PI_2 - up.y.atan2(up.x) } else { std::f64::consts::PI - up.y.atan2(up.x) };
    let spin = DMat3::from_rotation_z(c);
    let lean = if r == Rotary::Ac { DMat3::from_rotation_x(tilt) } else { DMat3::from_rotation_y(tilt) };
    let whole = lean * spin;
    let (z, x) = (whole * up, whole * x);
    debug_assert!(z.distance(DVec3::Z) < 1e-6, "{z}");
    let off = x.y.atan2(x.x).to_degrees();
    if off.abs() > 0.01 {
        return Err(format!("Turned by the machine, X would point another way than in this setup. Set its Rotation {} degrees less.", n((off * 1000.0).round() / 1000.0)));
    }
    let deg = |a: f64| { let d = a.to_degrees() % 360.0; if d > 180.0 { d - 360.0 } else if d <= -180.0 { d + 360.0 } else { d } };
    Ok(Some([deg(tilt), deg(c)]))
}

/// The programs of a setup: one, or one for each tool where the control
/// knows no tool changes.
pub fn write(job: &Job, paths: &[Path], name: &str, tilt: Option<[f64; 2]>) -> Result<Vec<Program>, String> {
    if paths.is_empty() {
        return Err("There is nothing to write.".into());
    }
    let m = &job.cam.machine;
    let s = &job.cam.setups[job.setup];
    let lathe = s.kind == SetupKind::Lathe;
    if job.roll.is_some() && !m.rotary.round() {
        return Err("This setup turns the part in a rotary axis. Give the machine one: Define Machine, Rotary axis A or B.".into());
    }
    if paths.iter().any(Path::leans) {
        if !m.rotary.table() {
            return Err("A tool that leans needs a machine with a table that tilts and turns. Give it one: Define Machine, A and C or B and C.".into());
        }
        if tilt.is_some_and(|t| t.iter().any(|a| a.abs() > 1e-6)) {
            return Err("A tool can only lean in a setup that looks the same way up as the first one: there the table stands level.".into());
        }
    }
    if lathe && matches!(m.post, Post::Grbl | Post::Mach3) && paths.iter().any(|p| p.steps.iter().any(|s| matches!(s, Step::Go(Move { how: How::Thread(_), .. })))) {
        return Err(format!("{} does not turn threads.", m.post.name()));
    }
    // Pieces that keep one tool, for a control without tool changes.
    let mut parts: Vec<&[Path]> = vec![];
    if m.post == Post::Grbl && !m.changer {
        let mut from = 0;
        for i in 1..=paths.len() {
            if i == paths.len() || paths[i].tool != paths[from].tool {
                parts.push(&paths[from..i]);
                from = i;
            }
        }
    } else {
        parts.push(paths);
    }
    let many = parts.len() > 1;
    let mut from = 0;
    parts.iter().enumerate().map(|(i, p)| {
        let own = from..from + p.len();
        from = own.end;
        let tail = if many { format!("-{}-T{}", i + 1, p[0].tool) } else { String::new() };
        Ok(Program { text: one(job, p, &format!("{name}{tail}"), tilt, lathe)?, tail, paths: own })
    }).collect()
}

fn one(job: &Job, paths: &[Path], name: &str, tilt: Option<[f64; 2]>, lathe: bool) -> Result<String, String> {
    let m = &job.cam.machine;
    let s = &job.cam.setups[job.setup];
    let post = m.post;
    let fanuc = matches!(post, Post::Fanuc | Post::Haas);
    let mut o = Out { job, post, s: String::new(), line: 0, at: [const { None }; 3], feed: None, cycle: false, lathe, timed: false, table: [0.0; 2], turned: [const { None }; 2], follows: false };
    if fanuc {
        o.s.push_str("%\nO0001\n");
    }
    o.say(&format!("{name} - {}", s.name));
    o.say("EXPERIMENTAL: MADE BY NCCREATECAD. CHECK IT AND RUN IT IN THE AIR FIRST");
    let b = &job.block;
    let u = if m.inch { "IN" } else { "MM" };
    let size = b.hi - b.lo;
    let (sx, sy, sz) = (o.num(size.x), o.num(size.y), o.num(size.z));
    o.say(&if let Some(r) = job.roll { format!("BAR {} X {sx} {u}, IN THE {} AXIS", o.num(r.r * 2.0), m.rotary.letter()) } else if lathe { format!("BAR {} X {sz} {u}", o.num(b.bar.map_or(size.x, |b| b.1 * 2.0))) } else { format!("STOCK {sx} X {sy} X {sz} {u}") });
    let (zx, zy, zz) = (o.num(-b.lo.x), o.num(-b.lo.y), o.num(b.hi.z));
    if let Some(r) = job.roll {
        let z = o.num(r.zero);
        o.say(&format!("ZERO IS {zx} FROM THE END OF THE BAR, {z} OVER ITS AXIS"));
        o.say(&format!("{} TURNS THE PART ABOUT {}. CHECK FIRST THAT IT TURNS THE RIGHT WAY", m.rotary.letter(), if m.rotary == Rotary::B { "Y" } else { "X" }));
    } else if lathe {
        o.say(&format!("ZERO IS {zz} BELOW THE FRONT OF THE BAR, ON ITS AXIS. {}", if post == Post::Grbl { "X IS A RADIUS" } else { "X IS A DIAMETER" }));
    } else {
        o.say(&format!("ZERO IS {zx} FROM THE LEFT, {zy} FROM THE FRONT, {zz} BELOW THE TOP OF THE STOCK"));
    }
    let mut seen: Vec<usize> = vec![];
    for h in &job.holds {
        if !seen.contains(&h.of) {
            seen.push(h.of);
            let top = job.holds.iter().filter(|x| x.of == h.of).map(|x| x.hi).fold(f64::MIN, f64::max);
            let z = o.num(top);
            o.say(&if lathe { h.name.clone() } else { format!("{} UP TO Z{z}", h.name) });
        }
    }
    let mut told: Vec<u32> = vec![];
    for p in paths {
        if !told.contains(&p.tool) {
            told.push(p.tool);
            let t = job.cam.tool(p.tool).ok_or("A tool is gone.")?;
            o.say(&format!("T{} {}", t.number, t.name));
        }
    }
    // How it is to read all that follows.
    let g = if m.inch { "G20" } else { "G21" };
    let sin = if m.inch { "G700" } else { "G710" };
    match (post, lathe) {
        (Post::Sinumerik, false) => o.put(&format!("{sin} G90 G17 G94 G40 G64")),
        (Post::Sinumerik, true) => o.put(&format!("{sin} G90 G18 G95 G40 DIAMON")),
        (Post::Fanuc | Post::Haas, true) => o.put(&format!("{g} G18 G40 G80 G99")),
        (Post::Fanuc | Post::Haas, false) => o.put(&format!("{g} G90 G17 G94 G40 G49 G80")),
        (Post::Grbl, l) => o.put(&format!("{g} G90 {} G94", if l { "G18" } else { "G17" })),
        (Post::LinuxCnc, true) => o.put(&format!("{g} G90 G18 G95 G40 G80 G7")),
        (_, l) => o.put(&format!("{g} G90 {} {} G40 G49 G80", if l { "G18" } else { "G17" }, if l { "G95" } else { "G94" })),
    }
    if post == Post::LinuxCnc {
        o.put(&format!("G64 P{}", o.num(0.01)));
    }
    let place = format!("G{}", 53 + s.offset.clamp(1, 6));
    let mut tool: Option<&Tool> = None;
    let mut coolant = Coolant::Off;
    let home = |o: &mut Out| match (o.post, o.lathe) {
        (Post::Fanuc | Post::Haas, false) => { o.put("G91 G28 Z0."); o.put("G90"); }
        (Post::Fanuc | Post::Haas, true) => { o.put("G28 U0. W0."); }
        _ => {}
    };
    if tilt.is_some() || (m.changer || post != Post::Grbl) && fanuc {
        home(&mut o);
    }
    if let Some([a, c]) = tilt.filter(|_| !paths.iter().any(Path::leans)) {
        if !fanuc {
            o.say("RAISE THE TOOL OUT OF THE WAY BEFORE THE TABLE TURNS");
            o.put("M0");
        }
        let w = m.rotary.letter();
        if m.rotary.round() {
            o.say(&format!("{w} TURNS THE PART. ZERO OF {place} IS SET WITH IT TURNED"));
            let a = o.deg(a);
            o.put(&format!("G0 {w}{a}"));
        } else {
            o.say(&format!("TABLE: {w} TILTS AND C TURNS THE PART. ZERO OF {place} IS SET WITH IT TURNED"));
            let (a, c) = (o.deg(a), o.deg(c));
            o.put(&format!("G0 {w}{a} C{c}"));
        }
    }
    for (i, p) in paths.iter().enumerate() {
        let t = job.cam.tool(p.tool).ok_or("A tool is gone.")?;
        let turn = if p.ccw { "M4" } else { "M3" };
        o.end_cycle();
        o.say(&p.name);
        if p.steps.iter().any(|s| matches!(s, Step::Wear(_))) {
            o.say(if post == Post::Grbl { "THIS CONTROL KNOWS NO WEAR COMPENSATION: LEFT OUT" } else { "WEAR COMPENSATION: THE OFFSET HOLDS ONLY THE WEAR, 0 FOR A NEW TOOL" });
        }
        let new = tool.is_none_or(|x| x.number != t.number);
        let leans = p.leans();
        // Before the table turns: over whatever the block may come to.
        let safe = {
            let q = DVec3::from(m.pivot);
            let far = (0..8).map(|i| DVec3::new(if i & 1 == 0 { b.lo.x } else { b.hi.x }, if i & 2 == 0 { b.lo.y } else { b.hi.y }, if i & 4 == 0 { b.lo.z } else { b.hi.z }).distance(q)).fold(0.0, f64::max);
            (q.z + far + s.clearance).max(over(p, job))
        };
        if new {
            if tool.is_some() {
                if coolant != Coolant::Off {
                    o.put("M9");
                    coolant = Coolant::Off;
                }
                o.put("M5");
                home(&mut o);
            }
            match (post, lathe) {
                (Post::Grbl, _) if !m.changer => {}
                (Post::Fanuc | Post::Haas, true) => o.put(&format!("T{0:02}{0:02}", t.number)),
                (Post::Sinumerik, _) => { o.put(&format!("T{} D1", t.number)); o.put("M6"); }
                _ => {
                    if !m.changer && tool.is_some() {
                        o.put("M0");
                    }
                    o.put(&format!("T{} M6", t.number));
                }
            }
            o.put(&place);
            o.at = [const { None }; 3];
        }
        let was = i.checked_sub(1).map(|i| (paths[i].rpm, paths[i].ccw));
        if new || was != Some((p.rpm, p.ccw)) {
            if !new && was.is_some_and(|w| w.1 != p.ccw) {
                o.put("M5");
            }
            o.put(&if lathe && matches!(post, Post::Fanuc | Post::Haas | Post::LinuxCnc | Post::Sinumerik) { format!("G97 S{} {turn}", n(p.rpm)) } else { format!("S{} {turn}", n(p.rpm)) });
            if post == Post::Grbl && new {
                o.dwell(3.0);
            }
        }
        o.feed = None;
        // The first place: first over it, then down, with the length of the tool.
        let first = p.steps.first().map(|s| match s { Step::Go(m) => m.to, Step::Hole(h) => h.at.extend(over(p, job)), Step::Wear(_) => DVec3::ZERO }).unwrap_or_default();
        let mut high = if lathe { first } else { first.truncate().extend(first.z.max(over(p, job))) };
        if leans {
            let Some(Step::Go(Move { how: How::Lean(a), .. })) = p.steps.first() else { return Err("A leaning path without a beginning.".into()) };
            let to = o.angles(*a);
            o.say(&format!("5 AXES AT ONCE. {}", if m.tcp { "THE CONTROL KEEPS THE END OF THE TOOL IN PLACE" } else { "THE ZERO MUST LIE AS TOLD FROM WHERE THE AXES OF THE TABLE MEET" }));
            if !m.tcp {
                let v = m.pivot.map(|x| o.num(x));
                o.say(&format!("THEY MEET AT X{} Y{} Z{} FROM THE ZERO", v[0], v[1], v[2]));
            }
            let z = o.num(safe);
            if new && post != Post::Grbl && post != Post::Sinumerik { o.put(&format!("G43 H{} G0 Z{z}", t.number)) } else { o.put(&format!("G0 Z{z}")) }
            o.at = [None, None, Some(z)];
            let words = o.turn_words(to);
            if !words.is_empty() {
                o.put(&format!("G0{words}"));
            }
            if m.tcp {
                match post {
                    Post::Fanuc => o.put(&format!("G43.4 H{}", t.number)),
                    Post::Haas => o.put(&format!("G234 H{}", t.number)),
                    Post::Sinumerik => o.put("TRAORI"),
                    _ => return Err(format!("{} does not follow a table by itself: switch that off in Define Machine, and give the place where its axes meet.", post.name())),
                }
                o.follows = true;
                o.at = [const { None }; 3];
            } else {
                high = o.carried(first, to);
                let t2 = o.place(high.truncate().extend(safe), false);
                o.put(&format!("G0{t2}"));
            }
            let t2 = o.place(high, false);
            if !t2.is_empty() {
                o.put(&format!("G0{t2}"));
            }
            high = first;
        }
        if new && !leans {
            if lathe {
                let t2 = o.place(high, true);
                o.put(&format!("G0{t2}"));
            } else if post == Post::Grbl || post == Post::Sinumerik {
                let z = o.num(high.z);
                o.put(&format!("G0 Z{z}"));
                o.at[2] = Some(z);
                let t2 = o.place(high, false);
                o.put(&format!("G0{t2}"));
            } else {
                let z = o.num(high.z);
                o.put(&format!("G43 H{} G0 Z{z}", t.number));
                o.at = [None, None, Some(z)];
                let t2 = o.place(high, false);
                o.put(&format!("G0{t2}"));
            }
        }
        if p.coolant != coolant {
            if coolant != Coolant::Off {
                o.put("M9");
            }
            match p.coolant { Coolant::Flood => o.put("M8"), Coolant::Mist => o.put("M7"), Coolant::Off => {} }
            coolant = p.coolant;
        }
        let mut at = high;
        for s in &p.steps {
            match s {
                Step::Go(m) => {
                    o.go(at, m, p.rpm);
                    at = m.to;
                }
                Step::Hole(h) => {
                    let up = over(p, job);
                    o.hole(h, up, p.rpm).map_err(|e| format!("{}: {e}", p.name))?;
                    at = h.at.extend(up);
                }
                Step::Wear(side) => if post != Post::Grbl {
                    // (On the line of the next move, which is a straight one.)
                    o.end_cycle();
                    o.put(&match side {
                        Some(left) => { let g = if *left { "G41" } else { "G42" }; if post == Post::Sinumerik { g.into() } else { format!("{g} D{}", t.number) } }
                        None => "G40".into(),
                    });
                }
            }
        }
        let g = o.time(false).trim();
        if !g.is_empty() {
            o.put(g);
        }
        if leans {
            // Up, and the table level again.
            if o.follows {
                o.put(match post { Post::Sinumerik => "TRAFOOF", _ => "G49" });
                o.follows = false;
                home(&mut o);
                if !fanuc {
                    let z = o.num(safe);
                    o.put(&format!("G0 Z{z}"));
                }
            } else {
                let z = o.num(safe);
                o.put(&format!("G0 Z{z}"));
            }
            // (Whole turns stay as they are.)
            let c = (o.table[1] / 360.0).round() * 360.0;
            let words = o.turn_words([0.0, c]);
            if !words.is_empty() {
                o.put(&format!("G0{words}"));
            }
            o.at = [const { None }; 3];
            if m.tcp && post != Post::Sinumerik {
                let z = o.num(safe);
                o.put(&format!("G43 H{} G0 Z{z}", t.number));
            }
        }
        tool = Some(t);
    }
    o.end_cycle();
    if coolant != Coolant::Off {
        o.put("M9");
    }
    o.put("M5");
    home(&mut o);
    if m.changer && matches!(post, Post::LinuxCnc | Post::Mach3) {
        o.put("G49");
    }
    o.put(if post == Post::LinuxCnc { "M2" } else { "M30" });
    if fanuc {
        o.s.push_str("%\n");
    }
    Ok(o.s)
}

/// The height a path goes about at.
fn over(p: &Path, job: &Job) -> f64 {
    let s = &job.cam.setups[job.setup];
    if s.kind == SetupKind::Lathe {
        return job.block.hi.z + s.retract.max(0.5);
    }
    let z = p.steps.iter().filter_map(|s| if let Step::Go(m) = s { Some(m.to.z) } else { None }).fold(f64::MIN, f64::max);
    z.max(job.over())
}
