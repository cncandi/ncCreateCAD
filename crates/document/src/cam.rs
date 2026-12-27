//! CAM kept with a part: the machine, its tools, how the part is held
//! (setups) and what is cut (operations). Millimetres, mm/min and turns a
//! minute; what a machine is told in inches is the post's business.

use crate::document::{EdgeRef, FaceRef, FeatureId};
use crate::simulation::{Toward, Way};
use glam::{DMat3, DVec3};
use serde::{Deserialize, Serialize};

/// The language of a machine's control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Post {
    #[default]
    Grbl,
    LinuxCnc,
    Mach3,
    Fanuc,
    Haas,
    Sinumerik,
}

impl Post {
    pub const ALL: [Post; 6] = [Post::Grbl, Post::LinuxCnc, Post::Mach3, Post::Fanuc, Post::Haas, Post::Sinumerik];
    pub fn name(self) -> &'static str {
        match self {
            Post::Grbl => "GRBL / grblHAL / FluidNC",
            Post::LinuxCnc => "LinuxCNC",
            Post::Mach3 => "Mach3 / Mach4",
            Post::Fanuc => "Fanuc",
            Post::Haas => "Haas",
            Post::Sinumerik => "Sinumerik",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Post::Mach3 => "tap",
            Post::LinuxCnc => "ngc",
            Post::Sinumerik => "mpf",
            _ => "nc",
        }
    }
}

/// How a machine turns the part for a setup that is not from above.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rotary {
    /// It does not: the part is clamped anew.
    #[default]
    None,
    /// One axis that lies along X, or along Y (4 axis).
    A,
    B,
    /// A table that tilts about X or Y, on it one that turns (5 axis).
    Ac,
    Bc,
}

impl Rotary {
    pub const ALL: [Rotary; 5] = [Rotary::None, Rotary::A, Rotary::B, Rotary::Ac, Rotary::Bc];
    pub fn name(self) -> &'static str {
        match self {
            Rotary::None => "None: clamp the part anew",
            Rotary::A => "A, along X (4 axis)",
            Rotary::B => "B, along Y (4 axis)",
            Rotary::Ac => "A and C table (5 axis)",
            Rotary::Bc => "B and C table (5 axis)",
        }
    }
    /// One that a part can lie in and be turned about all round.
    pub fn round(self) -> bool {
        matches!(self, Rotary::A | Rotary::B)
    }
    pub fn table(self) -> bool {
        matches!(self, Rotary::Ac | Rotary::Bc)
    }
    /// The word for the axis that is not C.
    pub fn letter(self) -> &'static str {
        if matches!(self, Rotary::B | Rotary::Bc) { "B" } else { "A" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Machine {
    pub post: Post,
    pub inch: bool,
    /// The most its spindle turns, rpm.
    pub max_rpm: f64,
    pub min_rpm: f64,
    /// Its fastest feed and its rapids, mm/min.
    pub max_feed: f64,
    pub rapid: f64,
    /// It changes tools by itself; else it stops for each.
    pub changer: bool,
    pub rotary: Rotary,
    /// Its rotary axes count the other way round.
    pub reversed: bool,
    /// The control keeps the end of the tool in place while the table turns
    /// (G43.4, G234, TRAORI).
    pub tcp: bool,
    /// Without that: where the two axes of the table meet, from the zero of
    /// the setup.
    pub pivot: [f64; 3],
}

impl Default for Machine {
    fn default() -> Self {
        Machine { post: Post::Grbl, inch: false, max_rpm: 24000.0, min_rpm: 100.0, max_feed: 5000.0, rapid: 5000.0, changer: false, rotary: Rotary::None, reversed: false, tcp: false, pivot: [0.0; 3] }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolKind {
    #[default]
    EndMill,
    BallEnd,
    BullNose,
    FaceMill,
    Drill,
    SpotDrill,
    Reamer,
    Tap,
    VBit,
    ThreadMill,
    /// Of a lathe: outside, inside, grooves and parting, threads.
    Turning,
    Boring,
    Grooving,
    Threading,
}

impl ToolKind {
    pub const ALL: [ToolKind; 14] = [ToolKind::EndMill, ToolKind::BallEnd, ToolKind::BullNose, ToolKind::FaceMill, ToolKind::Drill, ToolKind::SpotDrill, ToolKind::Reamer, ToolKind::Tap, ToolKind::VBit, ToolKind::ThreadMill, ToolKind::Turning, ToolKind::Boring, ToolKind::Grooving, ToolKind::Threading];
    pub fn name(self) -> &'static str {
        match self {
            ToolKind::EndMill => "Flat End Mill",
            ToolKind::BallEnd => "Ball End Mill",
            ToolKind::BullNose => "Bull Nose End Mill",
            ToolKind::FaceMill => "Face Mill",
            ToolKind::Drill => "Drill",
            ToolKind::SpotDrill => "Center Drill",
            ToolKind::Reamer => "Reamer",
            ToolKind::Tap => "Tap",
            ToolKind::VBit => "Countersink / V-Bit",
            ToolKind::ThreadMill => "Thread Mill",
            ToolKind::Turning => "Turning Tool",
            ToolKind::Boring => "Boring Bar",
            ToolKind::Grooving => "Groove Tool",
            ToolKind::Threading => "Thread Tool",
        }
    }
    pub fn lathe(self) -> bool {
        matches!(self, ToolKind::Turning | ToolKind::Boring | ToolKind::Grooving | ToolKind::Threading)
    }
    /// It cuts with its side as well.
    pub fn mills(self) -> bool {
        matches!(self, ToolKind::EndMill | ToolKind::BallEnd | ToolKind::BullNose | ToolKind::FaceMill)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    pub number: u32,
    pub name: String,
    pub kind: ToolKind,
    /// Of what it cuts; the width of a groove tool.
    pub diameter: f64,
    /// Radius of its corners (bull nose), or of the nose of a lathe tool.
    pub corner: f64,
    /// The whole angle of its point: drills and V-bits.
    pub angle: f64,
    /// How wide a V-bit is at its very end.
    pub tip: f64,
    pub flutes: u32,
    /// How high it cuts, and how far it stands out of its holder.
    pub flute: f64,
    pub length: f64,
    pub shank: f64,
    pub holder: f64,
    pub rpm: f64,
    pub feed: f64,
    pub plunge: f64,
    /// Of taps and thread mills.
    pub pitch: f64,
}

impl Default for Tool {
    fn default() -> Self {
        Tool::new(1, ToolKind::EndMill, 6.0)
    }
}

impl Tool {
    pub fn new(number: u32, kind: ToolKind, d: f64) -> Tool {
        let angle = match kind {
            ToolKind::Drill => 118.0,
            ToolKind::SpotDrill | ToolKind::VBit => 90.0,
            _ => 180.0,
        };
        let flute = if kind == ToolKind::FaceMill { 10.0 } else if kind == ToolKind::VBit { d / 2.0 } else { (d * if kind.mills() { 3.0 } else { 6.0 }).max(6.0) };
        let mut t = Tool {
            number,
            name: String::new(),
            kind,
            diameter: d,
            corner: match kind { ToolKind::BullNose => (d * 0.1).max(0.2), ToolKind::Turning | ToolKind::Boring => 0.4, _ => 0.0 },
            angle,
            tip: 0.0,
            flutes: if kind == ToolKind::FaceMill || kind.mills() && d >= 10.0 { 4 } else { 2 },
            flute,
            length: flute + 15.0,
            shank: if kind.mills() && kind != ToolKind::FaceMill { d.max(3.0) } else if kind == ToolKind::FaceMill { 16.0 } else { d },
            holder: 40.0,
            rpm: 12000.0,
            feed: 800.0,
            plunge: 250.0,
            pitch: if matches!(kind, ToolKind::Tap | ToolKind::ThreadMill) { coarse(d) } else { 0.0 },
        };
        t.name = t.title();
        t
    }

    /// 6 mm Flat End Mill.
    pub fn title(&self) -> String {
        let n = |x: f64| { let s = format!("{x:.3}"); s.trim_end_matches('0').trim_end_matches('.').to_string() };
        match self.kind {
            ToolKind::Tap => format!("M{}x{} Tap", n(self.diameter), n(self.pitch)),
            ToolKind::VBit => format!("{} mm {}° V-Bit", n(self.diameter), n(self.angle)),
            ToolKind::BullNose => format!("{} mm R{} Bull Nose", n(self.diameter), n(self.corner)),
            ToolKind::Turning | ToolKind::Boring => format!("{} R{}", self.kind.name(), n(self.corner)),
            k => format!("{} mm {}", n(self.diameter), k.name()),
        }
    }

    /// Speeds and feeds to begin with, for a material and a machine.
    pub fn suggest(&mut self, stuff: Stuff, m: &Machine) {
        let (vc, chip) = stuff.cutting();
        let d = self.diameter.max(0.1);
        if self.kind.lathe() {
            self.rpm = 1000f64.clamp(m.min_rpm, m.max_rpm);
            self.feed = (self.rpm * 0.12).round();
            self.plunge = (self.rpm * 0.05).round();
            return;
        }
        let vc = vc * match self.kind {
            ToolKind::Drill | ToolKind::SpotDrill => 0.4,
            ToolKind::Reamer => 0.2,
            ToolKind::Tap => 0.08,
            ToolKind::VBit | ToolKind::ThreadMill => 0.7,
            _ => 1.0,
        };
        let round = |x: f64, by: f64| (x / by).round().max(1.0) * by;
        self.rpm = round((vc * 1000.0 / (std::f64::consts::PI * d)).clamp(m.min_rpm, m.max_rpm), 10.0);
        self.feed = match self.kind {
            ToolKind::Tap => self.rpm * self.pitch,
            // Per turn, for tools that go straight down.
            ToolKind::Drill | ToolKind::SpotDrill | ToolKind::Reamer => round(self.rpm * (d * chip * 2.0).clamp(0.01, 0.35), 5.0),
            _ => round(self.rpm * self.flutes.max(1) as f64 * (d * chip).clamp(0.004, 0.2), 5.0),
        }.min(m.max_feed);
        self.plunge = if self.kind.mills() { round(self.feed * 0.3, 5.0) } else { self.feed };
    }
}

/// The usual pitch of a metric thread.
pub fn coarse(d: f64) -> f64 {
    const P: [(f64, f64); 17] = [(1.6, 0.35), (2.0, 0.4), (2.5, 0.45), (3.0, 0.5), (4.0, 0.7), (5.0, 0.8), (6.0, 1.0), (8.0, 1.25), (10.0, 1.5), (12.0, 1.75), (16.0, 2.0), (20.0, 2.5), (24.0, 3.0), (30.0, 3.5), (36.0, 4.0), (42.0, 4.5), (48.0, 5.0)];
    P.iter().min_by(|a, b| (a.0 - d).abs().total_cmp(&(b.0 - d).abs())).map_or(1.0, |p| p.1)
}

/// What is cut, as far as speeds need it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stuff {
    Wood,
    Plastic,
    #[default]
    Aluminum,
    Brass,
    CastIron,
    Steel,
    Stainless,
    Titanium,
}

impl Stuff {
    pub const ALL: [Stuff; 8] = [Stuff::Wood, Stuff::Plastic, Stuff::Aluminum, Stuff::Brass, Stuff::CastIron, Stuff::Steel, Stuff::Stainless, Stuff::Titanium];
    pub fn name(self) -> &'static str {
        match self {
            Stuff::Wood => "Wood, MDF",
            Stuff::Plastic => "Plastic",
            Stuff::Aluminum => "Aluminum",
            Stuff::Brass => "Brass, Copper",
            Stuff::CastIron => "Cast Iron",
            Stuff::Steel => "Steel",
            Stuff::Stainless => "Stainless Steel",
            Stuff::Titanium => "Titanium",
        }
    }
    /// Speed of the edge (m/min, carbide, on the careful side) and chip by
    /// diameter.
    fn cutting(self) -> (f64, f64) {
        match self {
            Stuff::Wood => (400.0, 0.012),
            Stuff::Plastic => (250.0, 0.010),
            Stuff::Aluminum => (200.0, 0.007),
            Stuff::Brass => (150.0, 0.006),
            Stuff::CastIron => (90.0, 0.006),
            Stuff::Steel => (100.0, 0.005),
            Stuff::Stainless => (60.0, 0.004),
            Stuff::Titanium => (45.0, 0.004),
        }
    }
    /// How deep one pass goes, times the diameter.
    pub fn bite(self) -> f64 {
        match self {
            Stuff::Wood | Stuff::Plastic => 0.8,
            Stuff::Aluminum | Stuff::Brass => 0.4,
            Stuff::CastIron | Stuff::Steel => 0.25,
            _ => 0.15,
        }
    }
    /// From the name of the part's material.
    pub fn of(material: &str) -> Stuff {
        let m = material.to_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| m.contains(w));
        if has(&["oak", "wood", "pine", "mdf", "plywood", "balsa"]) { Stuff::Wood }
        else if has(&["stainless"]) { Stuff::Stainless }
        else if has(&["titanium"]) { Stuff::Titanium }
        else if has(&["cast iron", "ductile", "gray"]) { Stuff::CastIron }
        else if has(&["steel"]) { Stuff::Steel }
        else if has(&["brass", "copper", "bronze"]) { Stuff::Brass }
        else if has(&["abs", "pla", "petg", "nylon", "acrylic", "poly", "pom", "rubber", "plastic"]) { Stuff::Plastic }
        else { Stuff::Aluminum }
    }
}

/// Where a setup's zero is, on the stock or on the part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// -1, 0, 1: the low side, the middle, the high side.
    pub x: i8,
    pub y: i8,
    pub z: i8,
    /// On the block it is cut from; else on the part.
    pub stock: bool,
}

impl Default for Origin {
    fn default() -> Self {
        Origin { x: -1, y: -1, z: 1, stock: true }
    }
}

/// The block it is cut from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Stock {
    /// So much more than the part: X-, X+, Y-, Y+, below, above.
    Block([f64; 6]),
    /// A round bar along Z: on the radius, below, above.
    Bar([f64; 3]),
    /// What the setup before this one leaves.
    Before,
}

impl Default for Stock {
    fn default() -> Self {
        Stock::Block([2.0, 2.0, 2.0, 2.0, 0.0, 1.0])
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SetupKind {
    #[default]
    Mill,
    Lathe,
}

/// What holds the stock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HoldKind {
    /// Two jaws that press on opposite sides.
    #[default]
    Vise,
    /// A strap that presses on the top, with its stud and a riser.
    Clamp,
    /// The head of a screw that goes through the stock.
    Screw,
    /// Anything else that stands there, as a box.
    Block,
    /// Of a lathe, with three jaws.
    Chuck,
    /// The live center in the free end.
    Tailstock,
}

impl HoldKind {
    pub const MILL: [HoldKind; 4] = [HoldKind::Vise, HoldKind::Clamp, HoldKind::Screw, HoldKind::Block];
    pub const LATHE: [HoldKind; 2] = [HoldKind::Chuck, HoldKind::Tailstock];

    pub fn name(self) -> &'static str {
        match self {
            HoldKind::Vise => "Vise",
            HoldKind::Clamp => "Clamp",
            HoldKind::Screw => "Screw",
            HoldKind::Block => "Block",
            HoldKind::Chuck => "Chuck",
            HoldKind::Tailstock => "Tailstock",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            HoldKind::Vise => "Two jaws that press on opposite sides of the stock.",
            HoldKind::Clamp => "A strap that presses on the top of the stock, with its stud.",
            HoldKind::Screw => "A screw through the stock into the table: its head stands on top.",
            HoldKind::Block => "Anything else that stands in the way, as a box.",
            HoldKind::Chuck => "Three jaws around the bar. The tools stay in front of them.",
            HoldKind::Tailstock => "A center in the free end of the bar, for long parts.",
        }
    }
}

/// One thing that holds the stock, in the setup's space. What a number is
/// for depends on the kind; the others are left as they are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hold {
    pub name: String,
    pub kind: HoldKind,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub suppressed: bool,
    /// From the middle of the stock, along X and Y: the end of a strap, the
    /// middle of a screw or block; how far a vise is moved along its jaws.
    pub at: [f64; 2],
    /// Degrees. A vise presses along Y with 0; a strap comes from there.
    pub turned: f64,
    /// How much of the stock is between the jaws.
    pub grip: f64,
    /// Width of jaws and straps; diameter of heads, chucks and centers.
    pub wide: f64,
    /// Along a strap or a block; how far a chuck or center goes back.
    pub long: f64,
    /// Of a jaw, strap or head; how high a block is.
    pub thick: f64,
    /// Height of a vise's jaws; how high a stud stands over its strap.
    pub high: f64,
    /// So much below the top of the stock it presses, or a block ends.
    pub down: f64,
    /// It holds the finished sides of the part, not those of the stock.
    pub part: bool,
}

impl Default for Hold {
    fn default() -> Self {
        Hold::new(HoldKind::Vise)
    }
}

impl Hold {
    pub fn new(kind: HoldKind) -> Hold {
        // (grip, wide, long, thick, high)
        let [grip, wide, long, thick, high] = match kind {
            HoldKind::Vise => [5.0, 100.0, 0.0, 20.0, 40.0],
            HoldKind::Clamp => [0.0, 25.0, 70.0, 12.0, 14.0],
            HoldKind::Screw => [0.0, 10.0, 0.0, 4.0, 0.0],
            HoldKind::Block => [0.0, 30.0, 30.0, 30.0, 0.0],
            HoldKind::Chuck => [8.0, 100.0, 60.0, 25.0, 0.0],
            HoldKind::Tailstock => [0.0, 30.0, 60.0, 0.0, 0.0],
        };
        Hold { name: kind.name().into(), kind, suppressed: false, at: [0.0; 2], turned: 0.0, grip, wide, long, thick, high, down: 0.0, part: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub name: String,
    pub kind: SetupKind,
    /// Which way of the part is up, to the spindle. In a lathe: away from the
    /// chuck.
    pub up: Way,
    /// A face that is to look up instead, or be round about the lathe's axis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<FaceRef>,
    /// That face lies on the table: it looks down.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flip: bool,
    /// X goes along this edge, or against it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub along: Option<EdgeRef>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub against: bool,
    /// Turned about that, degrees.
    pub turned: f64,
    /// Then tilted about its X and Y, degrees.
    pub tilt: [f64; 2],
    pub origin: Origin,
    pub stock: Stock,
    /// Over the stock: where it goes about, and where it begins to feed.
    pub clearance: f64,
    pub retract: f64,
    /// G54 is 1.
    pub offset: u8,
    /// What holds the stock, and how far the tools stay away from it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<Hold>,
    pub apart: f64,
    /// The part lies in a rotary axis along X and is cut all round: the tool
    /// always points at the axis.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub round: bool,
    pub ops: Vec<Op>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { name: "Mill Setup 1".into(), kind: SetupKind::Mill, up: Way { toward: Toward::Y, reverse: false }, face: None, flip: false, along: None, against: false, turned: 0.0, tilt: [0.0; 2], origin: Origin::default(), stock: Stock::default(), clearance: 10.0, retract: 2.0, offset: 1, holds: vec![], apart: 1.0, round: false, ops: vec![] }
    }
}

impl Setup {
    /// The setup's X, Y and Z in the part's space; `axis` is that of its face.
    pub fn axes(&self, axis: Option<DVec3>) -> DMat3 {
        if self.round {
            // X along the axis it turns about.
            let x = axis.filter(|n| n.length_squared() > 0.5).unwrap_or_else(|| self.up.toward.vector().unwrap_or(DVec3::X)).normalize_or(DVec3::X) * if self.up.reverse { -1.0 } else { 1.0 };
            let up = if x.y.abs() > 0.9 { DVec3::Z } else { DVec3::Y };
            let z = glam::DQuat::from_axis_angle(x, self.turned.to_radians()) * (up - x * up.dot(x)).normalize();
            return DMat3::from_cols(x, z.cross(x), z);
        }
        let up = axis.or(self.face.map(|f| f.normal)).filter(|n| n.length_squared() > 0.5).unwrap_or_else(|| self.up.toward.vector().unwrap_or(DVec3::Y) * if self.up.reverse { -1.0 } else { 1.0 }).normalize_or(DVec3::Y);
        let up = if self.flip && self.kind == SetupKind::Mill && self.face.is_some() { -up } else { up };
        let side = if up.x.abs() > 0.9 { DVec3::Y } else { DVec3::X };
        // Along the edge, as far as that is not upright.
        let edge = self.along.map(|e| (e.b - e.a).normalize_or_zero() * if self.against { -1.0 } else { 1.0 }).filter(|d| (*d - up * d.dot(up)).length() > 0.05);
        let side = edge.unwrap_or(side);
        let x = (side - up * side.dot(up)).normalize();
        let x = glam::DQuat::from_axis_angle(up, self.turned.to_radians()) * x;
        let flat = DMat3::from_cols(x, up.cross(x), up);
        if self.kind == SetupKind::Lathe || self.tilt == [0.0; 2] {
            return flat;
        }
        flat * DMat3::from_rotation_x(self.tilt[0].to_radians()) * DMat3::from_rotation_y(self.tilt[1].to_radians())
    }

    /// The other side up.
    pub fn turn_over(&mut self) {
        if self.face.is_some() { self.flip = !self.flip } else { self.up.reverse = !self.up.reverse }
        self.tilt = [0.0; 2];
    }

    pub fn fresh_hold(&self, k: HoldKind) -> String {
        (1..).map(|n| format!("{}{n}", k.name())).find(|n| !self.holds.iter().any(|h| h.name == *n)).unwrap()
    }

    pub fn fresh_name(&self, k: OpKind) -> String {
        (1..).map(|n| format!("{}{n}", k.name())).find(|n| !self.ops.iter().any(|o| o.name == *n)).unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OpKind {
    Face,
    Pocket,
    Contour,
    Drill,
    Chamfer,
    ThreadMill,
    Engrave,
    VCarve,
    /// Wide round holes, in a helix.
    HelixBore,
    /// Along the middle of a slot.
    SlotMill,
    /// Between two walls, in loops that bite evenly.
    PeelMill,
    /// Of shapes that are not flat.
    Rough,
    Parallel,
    Waterline,
    Scallop,
    Radial,
    Spiral,
    /// The flat places of a shape, each at its height.
    FlatArea,
    /// Along inside corners.
    Pencil,
    /// Lines laid on the shape.
    Project,
    /// Leaning walls with the side of the tool, five axes at once.
    Swarf,
    TurnFace,
    TurnRough,
    TurnFinish,
    Groove,
    CutOff,
    TurnThread,
    BoreRough,
    BoreFinish,
}

impl OpKind {
    pub const MILL: [OpKind; 21] = [OpKind::Face, OpKind::Pocket, OpKind::Contour, OpKind::Drill, OpKind::Chamfer, OpKind::ThreadMill, OpKind::Engrave, OpKind::VCarve, OpKind::HelixBore, OpKind::SlotMill, OpKind::PeelMill, OpKind::Rough, OpKind::FlatArea, OpKind::Parallel, OpKind::Waterline, OpKind::Scallop, OpKind::Radial, OpKind::Spiral, OpKind::Pencil, OpKind::Project, OpKind::Swarf];
    pub const LATHE: [OpKind; 9] = [OpKind::TurnFace, OpKind::TurnRough, OpKind::TurnFinish, OpKind::Drill, OpKind::BoreRough, OpKind::BoreFinish, OpKind::Groove, OpKind::TurnThread, OpKind::CutOff];

    pub fn name(self) -> &'static str {
        match self {
            OpKind::Face => "Face Mill",
            OpKind::Pocket => "Pocket",
            OpKind::Contour => "Contour",
            OpKind::Drill => "Drill",
            OpKind::Chamfer => "Chamfer",
            OpKind::ThreadMill => "Thread Mill",
            OpKind::Engrave => "Engrave",
            OpKind::VCarve => "V-Carve",
            OpKind::Rough => "Area Clearance",
            OpKind::Parallel => "Parallel",
            OpKind::Waterline => "Z Level",
            OpKind::Scallop => "Constant Stepover",
            OpKind::Radial => "Radial",
            OpKind::Spiral => "Spiral",
            OpKind::HelixBore => "Helical Bore",
            OpKind::SlotMill => "Slot Mill",
            OpKind::PeelMill => "Peel Mill",
            OpKind::Swarf => "Swarf Mill",
            OpKind::FlatArea => "Flat Area",
            OpKind::Pencil => "Pencil Mill",
            OpKind::Project => "Curve Project",
            OpKind::TurnFace => "Turn Face",
            OpKind::TurnRough => "Turn Rough",
            OpKind::TurnFinish => "Turn Finish",
            OpKind::Groove => "Groove",
            OpKind::CutOff => "Cut Off",
            OpKind::TurnThread => "Turn Thread",
            OpKind::BoreRough => "Bore Rough",
            OpKind::BoreFinish => "Bore Finish",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            OpKind::Face => "Takes the top of the stock down to the part, or to a face.",
            OpKind::Pocket => "Clears what lies over flat floors, or within closed edges or a sketch.",
            OpKind::Contour => "Goes along the outline of the part, of faces, edges or a sketch. Tabs can hold a part that is cut out.",
            OpKind::Drill => "Drills, taps or reams round holes. With none selected: all that look up.",
            OpKind::Chamfer => "Breaks edges with a V-bit.",
            OpKind::ThreadMill => "Cuts threads in round holes, going round in a helix.",
            OpKind::Engrave => "Follows edges or the lines of a sketch at a small depth.",
            OpKind::VCarve => "Carves letters and shapes with a V-bit: the wider, the deeper.",
            OpKind::Rough => "Takes most of the material away in levels, whatever the shape is.",
            OpKind::Parallel => "Finishes a shape in lines side by side. Best where it is not steep.",
            OpKind::Waterline => "Finishes steep walls, going round at one height after the other.",
            OpKind::Scallop => "Finishes with passes that are the same distance apart on the surface, flat or steep.",
            OpKind::Radial => "Finishes in lines out of the middle, for round shapes.",
            OpKind::Spiral => "Finishes in one spiral out of the middle, for round shapes.",
            OpKind::HelixBore => "Mills round holes that are wider than the tool, going down in a helix.",
            OpKind::SlotMill => "Cuts slots along their middle: floors of slots, or lines with a width. In loops where the slot is wider than the tool.",
            OpKind::PeelMill => "Cuts what stands between two walls, or beside one, at full depth in loops that bite evenly and go back fast.",
            OpKind::Swarf => "Finishes leaning walls with the side of the tool, which leans along (5 axes at once).",
            OpKind::FlatArea => "Finishes the flat places of a shape, each in one level. Clear the rest away first.",
            OpKind::Pencil => "Goes once along the inside corners of a shape, where the tools before left the most.",
            OpKind::Project => "Cuts the lines of a sketch into a shape, as deep all over as it is told.",
            OpKind::TurnFace => "Turns the end flat.",
            OpKind::TurnRough => "Turns the outside in passes along the axis.",
            OpKind::TurnFinish => "Turns once along the finished outside.",
            OpKind::Groove => "Cuts the grooves a turning tool cannot get into.",
            OpKind::CutOff => "Parts the finished piece off the bar.",
            OpKind::TurnThread => "Cuts a thread on a round face.",
            OpKind::BoreRough => "Turns the inside in passes along the axis.",
            OpKind::BoreFinish => "Turns once along the finished inside.",
        }
    }

    /// The tools it can be done with, the usual one first.
    pub fn tools(self) -> &'static [ToolKind] {
        use ToolKind::*;
        match self {
            OpKind::Face => &[FaceMill, EndMill, BullNose],
            OpKind::Pocket | OpKind::Contour => &[EndMill, BullNose, BallEnd],
            OpKind::Rough => &[EndMill, BullNose, BallEnd],
            OpKind::HelixBore | OpKind::SlotMill | OpKind::PeelMill | OpKind::Swarf => &[EndMill, BullNose],
            OpKind::FlatArea => &[EndMill, BullNose, FaceMill],
            OpKind::Pencil => &[BallEnd, BullNose],
            OpKind::Project => &[BallEnd, VBit, EndMill],
            OpKind::Drill => &[Drill, SpotDrill, Reamer, Tap],
            OpKind::Chamfer | OpKind::VCarve => &[VBit],
            OpKind::Engrave => &[VBit, BallEnd, EndMill],
            OpKind::ThreadMill => &[ThreadMill],
            OpKind::Parallel | OpKind::Waterline | OpKind::Scallop | OpKind::Radial | OpKind::Spiral => &[BallEnd, BullNose, EndMill],
            OpKind::TurnFace | OpKind::TurnRough | OpKind::TurnFinish => &[Turning],
            OpKind::BoreRough | OpKind::BoreFinish => &[Boring],
            OpKind::Groove | OpKind::CutOff => &[Grooving],
            OpKind::TurnThread => &[Threading],
        }
    }

    /// Of a shape that is not flat, followed by its height.
    pub fn follows(self) -> bool {
        matches!(self, OpKind::Parallel | OpKind::Waterline | OpKind::Scallop | OpKind::Radial | OpKind::Spiral)
    }

    /// It can be told to lean its tool (a ball) along the shape.
    pub fn leans(self) -> bool {
        self.follows() || matches!(self, OpKind::Pencil | OpKind::Project)
    }

    /// Done on a part that turns in a rotary axis.
    pub fn round(self) -> bool {
        !matches!(self, OpKind::ThreadMill | OpKind::HelixBore | OpKind::Radial | OpKind::Spiral | OpKind::Swarf) && OpKind::MILL.contains(&self)
    }

    pub fn by_name(n: &str) -> Option<OpKind> {
        let plain = |s: &str| s.to_lowercase().replace([' ', '-', '_'], "");
        OpKind::MILL.into_iter().chain(OpKind::LATHE).find(|k| plain(k.name()) == plain(n) || plain(&format!("{k:?}")) == plain(n))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pattern {
    /// Rings from the middle out.
    #[default]
    Offset,
    Zigzag,
    /// The tool never bites wider than the stepover.
    Adaptive,
}

impl Pattern {
    pub const ALL: [Pattern; 3] = [Pattern::Offset, Pattern::Zigzag, Pattern::Adaptive];
    pub fn name(self) -> &'static str {
        match self {
            Pattern::Offset => "Pocket Out",
            Pattern::Zigzag => "Zigzag",
            Pattern::Adaptive => "Adaptive",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    #[default]
    Outside,
    Inside,
    On,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Entry {
    /// Down along its own way.
    #[default]
    Ramp,
    Helix,
    Plunge,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Coolant {
    #[default]
    Off,
    Flood,
    Mist,
}

fn none(x: &f64) -> bool {
    *x == 0.0
}

/// An operation done in more than one place, in the setup's own X and Y.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Copies {
    /// So many along X and Y, so far apart.
    Linear { count: [u32; 2], step: [f64; 2] },
    /// So many about a point, over so many degrees (360: all round).
    Circular { count: u32, center: [f64; 2], angle: f64 },
    /// Once more on the other side of a line across X (or across Y), which
    /// lies at so much. `alone`: only there.
    Mirror { y: bool, at: f64, alone: bool },
}

impl Copies {
    /// Where each goes: turned about a point, then moved.
    pub fn places(&self) -> Vec<(f64, [f64; 2], [f64; 2])> {
        match *self {
            Copies::Linear { count, step } => (0..count[1].clamp(1, 1000)).flat_map(|y| (0..count[0].clamp(1, 1000)).map(move |x| (0.0, [0.0; 2], [x as f64 * step[0], y as f64 * step[1]]))).collect(),
            Copies::Circular { count, center, angle } => {
                let n = count.clamp(1, 1000);
                // (All round: the last would be on the first.)
                let each = if angle.abs() > 359.999 { angle / n as f64 } else { angle / (n - 1).max(1) as f64 };
                (0..n).map(|i| (i as f64 * each, center, [0.0; 2])).collect()
            }
            // (Not to be had by turning.)
            Copies::Mirror { .. } => vec![(0.0, [0.0; 2], [0.0; 2])],
        }
    }
}

/// One thing that is cut. All it can be told is in it; what does not
/// matter to its kind is left as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Op {
    pub name: String,
    pub kind: OpKind,
    /// The number of its tool.
    pub tool: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<FaceRef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<EdgeRef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sketches: Vec<FeatureId>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub suppressed: bool,
    /// How deep, from the top of what was selected; None: as the part is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// Through the part, and so much more.
    pub through: f64,
    pub step_down: f64,
    /// Part of the diameter; mm for finishing.
    pub step_over: f64,
    /// Left on walls and floors.
    pub leave: f64,
    pub leave_floor: f64,
    /// A last pass along the walls takes `leave` off... of its own.
    pub finish: bool,
    pub pattern: Pattern,
    pub side: Side,
    pub climb: bool,
    pub entry: Entry,
    /// Degrees.
    pub ramp: f64,
    pub lead: f64,
    /// Of zigzags and parallel passes, degrees.
    pub angle: f64,
    pub tabs: u32,
    pub tab_width: f64,
    pub tab_height: f64,
    /// 0: in one go.
    pub peck: f64,
    pub dwell: f64,
    /// Width of a chamfer.
    pub width: f64,
    /// Of a thread: over its crests, and from turn to turn (0: the tool's).
    pub thread: f64,
    pub pitch: f64,
    pub left_hand: bool,
    pub passes: u32,
    /// Only where a tool so thick did not get to (0: everywhere).
    pub rest: f64,
    /// All of it, also what the operations before have cut already.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    /// Beside each other, toward the wall, and how far apart.
    pub cuts: u32,
    pub cut_step: f64,
    /// The last pass once more, for what the tool was bent away.
    pub spring: u32,
    /// The control corrects the wear of the tool (G41, G42).
    pub wear: bool,
    /// The middle of the tool stays in this sketch, the tool out of that one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contain: Option<FeatureId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avoid: Option<FeatureId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copies: Option<Copies>,
    /// The feed in inside corners, percent of the usual one.
    pub corner_feed: f64,
    /// The way back of a loop, percent of the feed.
    pub back_feed: f64,
    /// Most degrees the tool may lean out of the upright, five axes at once
    /// (0: it does not); and how far it stays off the surface's own way.
    #[serde(skip_serializing_if = "none")]
    pub lean: f64,
    pub lean_off: f64,
    pub tolerance: f64,
    /// Its own, in place of the tool's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plunge: Option<f64>,
    pub coolant: Coolant,
}

impl Default for Op {
    fn default() -> Self {
        Op::new(OpKind::Pocket, 1)
    }
}

impl Op {
    pub fn new(kind: OpKind, tool: u32) -> Op {
        Op {
            name: kind.name().into(),
            kind,
            tool,
            faces: vec![],
            edges: vec![],
            sketches: vec![],
            suppressed: false,
            depth: None,
            through: match kind { OpKind::Contour => 0.2, OpKind::Swarf => 0.0, _ => 1.0 },
            step_down: 2.0,
            step_over: if kind.follows() { 0.5 } else if matches!(kind, OpKind::SlotMill | OpKind::PeelMill) { 0.12 } else if kind == OpKind::Face { 0.6 } else { 0.45 },
            leave: if matches!(kind, OpKind::Rough | OpKind::TurnRough | OpKind::BoreRough) { 0.3 } else { 0.0 },
            leave_floor: if kind == OpKind::Rough { 0.3 } else { 0.0 },
            finish: false,
            pattern: Pattern::Offset,
            side: Side::Outside,
            climb: true,
            entry: Entry::Ramp,
            ramp: 3.0,
            lead: 1.0,
            angle: 0.0,
            tabs: 0,
            tab_width: 5.0,
            tab_height: 1.0,
            peck: 0.0,
            dwell: 0.0,
            width: if matches!(kind, OpKind::SlotMill | OpKind::PeelMill) { 0.0 } else { 0.5 },
            thread: 0.0,
            pitch: 0.0,
            left_hand: false,
            passes: if kind == OpKind::TurnThread { 6 } else { 1 },
            rest: 0.0,
            again: false,
            cuts: 1,
            cut_step: 1.0,
            spring: 0,
            wear: false,
            contain: None,
            avoid: None,
            copies: None,
            corner_feed: 100.0,
            back_feed: 200.0,
            lean: 0.0,
            lean_off: 15.0,
            tolerance: 0.01,
            rpm: None,
            feed: None,
            plunge: None,
            coolant: Coolant::Off,
        }
    }

    /// Set for a tool and a material.
    pub fn suit(&mut self, t: &Tool, stuff: Stuff) {
        let round = |x: f64| (x * 20.0).round().max(1.0) / 20.0;
        if t.kind.mills() {
            self.step_down = round(if self.kind.follows() { t.diameter * 0.08 } else if t.kind == ToolKind::FaceMill { 1.0 } else { t.diameter * stuff.bite() });
            if self.kind.follows() {
                self.step_over = round(t.diameter * 0.08);
            }
            if matches!(self.kind, OpKind::PeelMill | OpKind::Swarf) {
                self.step_down = round(t.flute * 0.8);
            }
            self.lead = round(t.diameter * 0.25);
        }
        if t.kind == ToolKind::Drill {
            self.peck = round(t.diameter);
        }
        if t.kind.lathe() {
            self.step_down = 1.0;
        }
    }

    /// The same where the part turns in a rotary axis: the flat end of a tool
    /// leaves flats about it, so what is faced goes in small steps.
    pub fn suit_in(&mut self, t: &Tool, stuff: Stuff, round: bool) {
        self.suit(t, stuff);
        if round && self.kind == OpKind::Face && t.diameter > 0.0 {
            self.step_over = (2.0 / t.diameter).clamp(0.05, 0.6);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cam {
    pub machine: Machine,
    pub stuff: Stuff,
    pub tools: Vec<Tool>,
    pub setups: Vec<Setup>,
}

impl Cam {
    /// To begin with: a small mill and the tools one usually has.
    pub fn new(material: Option<&str>) -> Cam {
        let mut c = Cam { stuff: material.map_or(Stuff::Aluminum, Stuff::of), ..Default::default() };
        for (k, d) in [(ToolKind::EndMill, 6.0), (ToolKind::EndMill, 3.0), (ToolKind::BallEnd, 6.0), (ToolKind::BallEnd, 3.0), (ToolKind::VBit, 6.0), (ToolKind::SpotDrill, 6.0), (ToolKind::Drill, 5.0)] {
            c.add_tool(k, d);
        }
        c
    }

    /// The usual order: the top, the rough work, floors and walls, shapes,
    /// holes from the center drill to the tap, edges and letters, and last what
    /// cuts the part out. Mills from thick to thin, drills from thin to thick;
    /// else as they were.
    pub fn sort_ops(&mut self, setup: usize) {
        let tools: Vec<Tool> = self.tools.clone();
        let Some(s) = self.setups.get_mut(setup) else { return };
        let key = |o: &Op| {
            let t = tools.iter().find(|t| t.number == o.tool);
            let kind = t.map(|t| t.kind);
            let d = t.map_or(0, |t| (t.diameter * 1000.0) as i64);
            let whole = o.faces.is_empty() && o.edges.is_empty() && o.sketches.is_empty();
            let rank = match o.kind {
                OpKind::Face | OpKind::TurnFace => 0,
                OpKind::Rough => 1,
                OpKind::Pocket | OpKind::PeelMill => 2,
                OpKind::SlotMill => 5,
                OpKind::Swarf => 6,
                OpKind::Contour if o.tabs > 0 || whole && o.side == Side::Outside => 30,
                OpKind::Contour if o.leave > 0.0 => 3,
                OpKind::FlatArea => 4,
                OpKind::Contour => 5,
                k if k.follows() => 6,
                OpKind::Pencil => 7,
                OpKind::Drill => match kind { Some(ToolKind::SpotDrill) => 8, Some(ToolKind::Reamer) => 11, Some(ToolKind::Tap) => 13, _ => 9 },
                OpKind::HelixBore => 10,
                OpKind::ThreadMill => 12,
                // (The drill goes first: a bar has to get in.)
                OpKind::TurnRough => 14,
                OpKind::BoreRough => 15,
                OpKind::TurnFinish => 16,
                OpKind::BoreFinish => 17,
                OpKind::Groove => 18,
                OpKind::TurnThread => 19,
                OpKind::Chamfer => 20,
                OpKind::Project | OpKind::Engrave | OpKind::VCarve => 21,
                OpKind::CutOff => 31,
                _ => 6,
            };
            (rank, if o.kind == OpKind::Drill { d } else { -d })
        };
        s.ops.sort_by_key(key);
    }

    pub fn tool(&self, n: u32) -> Option<&Tool> {
        self.tools.iter().find(|t| t.number == n)
    }

    pub fn add_tool(&mut self, k: ToolKind, d: f64) -> u32 {
        let n = (1..).find(|n| self.tool(*n).is_none()).unwrap();
        let mut t = Tool::new(n, k, d);
        t.suggest(self.stuff, &self.machine);
        self.tools.push(t);
        n
    }

    /// One it can be done with, made if there is none.
    pub fn tool_for(&mut self, k: OpKind) -> u32 {
        for kind in k.tools() {
            if let Some(t) = self.tools.iter().find(|t| t.kind == *kind) {
                return t.number;
            }
        }
        let kind = k.tools()[0];
        self.add_tool(kind, match kind { ToolKind::FaceMill => 25.0, ToolKind::Grooving => 3.0, ToolKind::ThreadMill => 4.0, _ => 6.0 })
    }

    pub fn new_setup(&mut self, kind: SetupKind) -> usize {
        let word = if kind == SetupKind::Mill { "Mill Setup" } else { "Turn Setup" };
        let name = (1..).map(|n| format!("{word} {n}")).find(|n| !self.setups.iter().any(|s| s.name == *n)).unwrap();
        let mut s = Setup { name, kind, offset: (self.setups.len() as u8 + 1).min(6), ..Default::default() };
        // The next one goes on with what is left, the other side up; its zero is
        // on the part, for the sides of the stock may be gone.
        if kind == SetupKind::Mill && let Some(b) = self.setups.last().filter(|b| b.kind == kind) {
            (s.up, s.face, s.flip, s.along, s.against, s.turned) = (b.up, b.face, b.flip, b.along, b.against, b.turned);
            s.turn_over();
            s.stock = Stock::Before;
            s.origin.stock = false;
        }
        if kind == SetupKind::Lathe {
            s.stock = Stock::Bar([1.0, 10.0, 1.0]);
            s.origin = Origin { x: 0, y: 0, z: 1, stock: false };
        }
        self.setups.push(s);
        self.setups.len() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_are_right_handed() {
        for t in [Toward::X, Toward::Y, Toward::Z] {
            for reverse in [false, true] {
                let m = Setup { up: Way { toward: t, reverse }, turned: 30.0, ..Default::default() }.axes(None);
                assert!((m.determinant() - 1.0).abs() < 1e-12);
                assert!(m.z_axis.distance(t.vector().unwrap() * if reverse { -1.0 } else { 1.0 }) < 1e-12);
            }
        }
    }

    #[test]
    fn turned_over_along_an_edge_and_tilted() {
        let e = EdgeRef { a: DVec3::ZERO, b: DVec3::new(0.0, 3.0, 3.0), mid: DVec3::new(0.0, 1.5, 1.5) };
        let mut s = Setup { up: Way { toward: Toward::Z, reverse: false }, along: Some(e), ..Default::default() };
        assert!(s.axes(None).x_axis.distance(DVec3::Y) < 1e-12);
        s.against = true;
        assert!(s.axes(None).x_axis.distance(-DVec3::Y) < 1e-12);
        s.along = None;
        s.tilt = [90.0, 0.0];
        assert!(s.axes(None).z_axis.distance(-DVec3::Y) < 1e-12, "{}", s.axes(None).z_axis);
        s.turn_over();
        assert!(s.axes(None).z_axis.distance(-DVec3::Z) < 1e-12);
        s.face = Some(FaceRef { point: DVec3::ZERO, normal: DVec3::X, radius: 0.0 });
        s.turn_over();
        assert!(s.axes(None).z_axis.distance(-DVec3::X) < 1e-12);
        assert!((s.axes(None).determinant() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn the_next_setup_goes_on_with_what_is_left() {
        let mut c = Cam::new(None);
        c.new_setup(SetupKind::Mill);
        let i = c.new_setup(SetupKind::Mill);
        assert_eq!((c.setups[i].stock, c.setups[i].up.reverse), (Stock::Before, true));
        c.setups[i].holds.push(Hold::new(HoldKind::Clamp));
        assert_eq!(serde_json::from_str::<Cam>(&serde_json::to_string(&c).unwrap()).unwrap(), c);
    }

    #[test]
    fn kept_and_read_again() {
        let mut c = Cam::new(Some("AISI 1020 Steel"));
        assert_eq!(c.stuff, Stuff::Steel);
        let s = c.new_setup(SetupKind::Mill);
        let t = c.tool_for(OpKind::Pocket);
        c.setups[s].ops.push(Op::new(OpKind::Pocket, t));
        let text = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Cam>(&text).unwrap(), c);
        // Older files lack what came later.
        assert!(serde_json::from_str::<Cam>(r#"{"setups":[{"ops":[{"kind":"Drill"}]}]}"#).is_ok());
    }
}
