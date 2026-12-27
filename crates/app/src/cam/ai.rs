//! CAM made, run and read by AI programs.

use super::*;
use mendy_document::cam::{Machine, SetupKind, Tool};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

type Answer = Result<Value, String>;

pub const ARGS: &str = r#"{"setup":{"type":"object","description":"How the part lies in the machine. With the name of one there is, that is changed and opened; else a new one is made. type: mill, lathe or rotary (4 axis: the part turns about an axis that lies along the setup's X, and is cut all round; give the machine rotary A or B). up: which way of the part looks to the spindle (lathe: away from the chuck): x, y, z, -x, -y, -z. face: [x,y,z] on a flat face that is to look up, or on the round face a lathe or a rotary axis turns it about (up is that axis for rotary). flip: that face lies on the table. x_along: an edge ([x,y,z] on it) that X goes along, against: the other way. turned: degrees about the spindle; tilt: [about X, about Y] degrees. opposite: the name of a setup, turned over. stock: {\"block\": [x-, x+, y-, y+, below, above]} or {\"bar\": [on the radius, below, above]}, mm more than the part, (rotary: on the radius, held end, free end) or \"before\": what the setup before leaves (usual for the second and later ones). apart: mm the tools stay away from fixtures. origin: {x, y, z: -1, 0 or 1 (low side, middle, high side), stock: on the block (true) or on the part}. clearance, retract: mm over the stock. offset: 1 is G54","properties":{"name":{"type":"string"},"type":{"type":"string","enum":["mill","lathe","rotary"]},"up":{"type":"string"},"face":{"type":"array"},"turned":{"type":"number"},"flip":{"type":"boolean"},"x_along":{},"against":{"type":"boolean"},"tilt":{"type":"array"},"opposite":{"type":"string"},"apart":{"type":"number"},"stock":{},"origin":{"type":"object"},"clearance":{"type":"number"},"retract":{"type":"number"},"offset":{"type":"integer"}}},"fixtures":{"type":"array","description":"What holds the stock of this setup: toolpaths go around it, and it is checked. type: Vise, Clamp, Screw, Block; on a lathe Chuck, Tailstock. With the name of one there is, that is changed ({\"name\", \"delete\": true} takes it out). Without more it is put where one usually would. at: [x, y] mm from the middle of the stock (the end of a strap; a vise only along its jaws). turned: degrees (a vise presses along Y with 0, along X with 90; a strap comes from +X with 0, from the left with 180). grip: mm between the jaws. wide (jaw or strap width, diameter), long, thick, high (jaws; stud over a strap), down (mm below the top of the stock), part: a vise holds the finished sides, suppressed","items":{"type":"object"}},"operations":{"type":"array","description":"In the order they are cut. With the name of one there is, that is changed ({\"name\", \"delete\": true} takes it out); else type is needed: Face Mill, Pocket, Contour, Drill, Chamfer, Thread Mill, Engrave, V-Carve, Helical Bore, Slot Mill (floors of slots, or lines with width; pattern Adaptive: in loops), Peel Mill (edges of two walls, or one and width), Area Clearance, Flat Area, Parallel, Z Level, Constant Stepover, Radial, Spiral, Pencil Mill, Curve Project, Swarf Mill (leaning walls with the side of the tool, 5 axis); on a lathe Turn Face, Turn Rough, Turn Finish, Drill, Bore Rough, Bore Finish, Groove, Turn Thread, Cut Off. tool: a number of the tool table, or {\"kind\": \"EndMill\", \"diameter\": 6, ...}, which is found or added, or {\"library\": \"name\"} of the user's tool library. faces, edges: points [x,y,z] on them (or indexes); sketches: names. Without any, the whole part is meant. The rest are its parameters, in mm and degrees: depth, through, step_down, step_over (part of the diameter; mm for Parallel to Spiral), leave, leave_floor, finish, pattern (Offset, Zigzag, Adaptive), side (Outside, Inside, On), climb, entry (Ramp, Helix, Plunge), ramp, lead, angle, tabs, tab_width, tab_height, peck, dwell, width, thread, pitch, left_hand, passes, again (each clearing operation takes only what those before it left; true: all of it once more), rest (diameter of a thicker tool before: only where that did not get to), cuts and cut_step (Contour: side passes, mm between them), spring (passes), wear (G41, G42), contain and avoid (names of closed sketches the tool stays in, or out of), copies ({\"Linear\": {\"count\": [nx, ny], \"step\": [dx, dy]}} or {\"Circular\": {\"count\", \"center\": [x, y], \"angle\"}} or {\"Mirror\": {\"y\": false (left and right), \"at\": mm, \"alone\": false}} in the setup's X and Y), corner_feed (percent of the feed in inside corners, 100 is off), back_feed (percent, way back of the loops of Slot and Peel Mill), lean and lean_off (Parallel, Z Level, Constant Stepover, Radial, Spiral, Pencil Mill, Curve Project with a BallEnd: degrees the tool may lean along the shape, 5 axes at once, 0 is upright; and degrees off its tip), tolerance, rpm, feed, plunge, coolant (Off, Flood, Mist), suppressed","items":{"type":"object"}},"plan":{"type":"boolean","description":"Add the operations one usually has for this part and setup"},"sort":{"type":"boolean","description":"Put the operations of the setup in the usual order: face, rough from thick to thin tools, floors and walls, shapes, holes, edges, and last what cuts the part out"},"machine":{"type":"object","description":"post (Grbl, LinuxCnc, Mach3, Fanuc, Haas, Sinumerik), inch, max_rpm, min_rpm, max_feed, rapid (mm/min), changer, rotary (None; A or B: one axis along X or Y, 4 axis; Ac or Bc: a table that tilts and turns, 5 axis), reversed (they count the other way), tcp (the control follows the table), pivot ([x,y,z] where the axes of the table meet, from the zero, without tcp)"},"stuff":{"type":"string","description":"What is cut, for the speeds of new tools: Wood, Plastic, Aluminum, Brass, CastIron, Steel, Stainless, Titanium; else from the material of the part"},"tools":{"type":"array","description":"Tools to add or, by number, to change: number, kind (EndMill, BallEnd, BullNose, FaceMill, Drill, SpotDrill, Reamer, Tap, VBit, ThreadMill, Turning, Boring, Grooving, Threading), diameter, corner, angle, tip, flutes, flute, length, shank, holder, rpm, feed, plunge, pitch","items":{"type":"object"}},"save_to_library":{"type":"array","description":"Numbers of tools to keep in the user's tool library, for every part. Only when the user wants it","items":{"type":"integer"}},"generate":{"type":"boolean","description":"Make and try out the toolpaths (true unless told)"}}"#;

pub const PROGRAM: &str = r#"{"setup":{"type":"string","description":"Name of the setup; else the open one"},"save":{"type":"string","description":"A file to write; with several tools and no changer one for each, with its number behind the name"},"report":{"type":"string","description":"A PDF file to write the job report to: for each setup a picture of the part in its stock with zero and fixtures, and tables of programs and tools"}}"#;

/// `x` with the keys of `a` in place of its own; those it lacks are an error.
fn with<T: Serialize + DeserializeOwned>(x: &T, a: &Map<String, Value>, not: &[&str], fields: &[&str]) -> Result<T, String> {
    let mut v = serde_json::to_value(x).map_err(|e| e.to_string())?;
    let o = v.as_object_mut().ok_or("Not an object.")?;
    for (k, new) in a.iter().filter(|(k, _)| !not.contains(&k.as_str())) {
        if !o.contains_key(k) && !fields.contains(&k.as_str()) {
            return Err(format!("There is no {k} here. There are: {}.", o.keys().map(String::as_str).chain(fields.iter().copied()).collect::<Vec<_>>().join(", ")));
        }
        // "adaptive" is Adaptive; "cast iron", CastIron.
        let new = match (new, o.get(k)) {
            (Value::String(s), _) if k != "name" => s.split([' ', '_', '-']).map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect()) }).collect::<String>().into(),
            // A whole number may be said as 2.0.
            (Value::Number(n), Some(Value::Number(old))) if old.is_u64() && n.as_f64().is_some_and(|x| x >= 0.0 && x.fract() == 0.0) => json!(n.as_f64().unwrap() as u64),
            _ => new.clone(),
        };
        o.insert(k.clone(), new);
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

fn object(v: &Value) -> Result<&Map<String, Value>, String> {
    v.as_object().ok_or_else(|| "An object was expected.".into())
}

/// The tool library as it is kept.
fn shelf() -> Vec<super::shelf::Entry> {
    let mut s = super::shelf::Shelf::default();
    s.ready();
    s.list
}

/// A tool from the table, changed or added.
fn tool(c: &mut Cam, a: &Value) -> Result<u32, String> {
    if let Some(n) = a.as_u64() {
        return c.tool(n as u32).map(|t| t.number).ok_or_else(|| format!("There is no tool {n}."));
    }
    let o = object(a)?;
    if let Some(n) = a["library"].as_str() {
        let l = shelf();
        let plain = |s: &str| s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        let e = l.iter().find(|e| plain(&e.tool.name) == plain(n)).ok_or_else(|| format!("There is no {n} in the tool library. There are: {}.", l.iter().map(|e| e.tool.name.as_str()).collect::<Vec<_>>().join(", ")))?;
        return Ok(super::shelf::take(c, e));
    }
    let kind = match a["kind"].as_str() {
        Some(k) => Some(*ToolKind::ALL.iter().find(|x| { let p = |s: &str| s.to_lowercase().replace([' ', '-', '_'], ""); p(&format!("{x:?}")) == p(k) || p(x.name()) == p(k) }).ok_or_else(|| format!("There is no tool of the kind {k}."))?),
        None => None,
    };
    let sized = |t: &mut Tool| { if o.contains_key("name") { return; } t.name = t.title(); };
    if let Some(i) = a["number"].as_u64().and_then(|n| c.tools.iter().position(|t| t.number as u64 == n)) {
        let mut t = with(&c.tools[i], o, &["kind"], &[])?;
        t.kind = kind.unwrap_or(t.kind);
        sized(&mut t);
        c.tools[i] = t;
        return Ok(c.tools[i].number);
    }
    let kind = kind.ok_or("A tool needs a kind.")?;
    let d = a["diameter"].as_f64().filter(|d| *d > 0.0).ok_or("A tool needs a diameter.")?;
    // One there is that is all of this.
    if !o.contains_key("number") && let Some(t) = c.tools.iter().find(|t| t.kind == kind && with(*t, o, &["kind"], &[]).is_ok_and(|w| w == **t)) {
        return Ok(t.number);
    }
    let n = a["number"].as_u64().map(|n| n as u32).unwrap_or_else(|| (1..).find(|n| c.tool(*n).is_none()).unwrap());
    let mut t = Tool::new(n, kind, d);
    t.suggest(c.stuff, &c.machine);
    let mut t: Tool = with(&t, o, &["kind", "number"], &[])?;
    sized(&mut t);
    c.tools.push(t);
    Ok(n)
}

fn six(d: &str) -> Result<Way, String> {
    let toward = match d.trim_start_matches(['+', '-']).to_lowercase().as_str() { "x" => Toward::X, "y" => Toward::Y, "z" => Toward::Z, _ => return Err(format!("up is x, y, z, -x, -y or -z; not {d}.")) };
    Ok(Way { toward, reverse: d.starts_with('-') })
}

fn setup(cad: &Cad, c: &mut Cam, a: &Value) -> Result<usize, String> {
    let o = object(a)?;
    let old = a["name"].as_str().and_then(|n| c.setups.iter().position(|s| s.name.eq_ignore_ascii_case(n)));
    let kind = match a["type"].as_str() {
        None => None,
        Some("mill") => Some(SetupKind::Mill),
        Some("rotary") => Some(SetupKind::Mill),
        Some("lathe" | "turn") => Some(SetupKind::Lathe),
        Some(k) => return Err(format!("type is mill, lathe or rotary, not {k}.")),
    };
    let round = a["type"] == "rotary";
    let i = old.unwrap_or_else(|| {
        let i = c.new_setup(kind.unwrap_or_default());
        c.setups[i].up = lies(cad);
        if c.setups[i].kind == SetupKind::Lathe {
            c.setups[i].face = turned_face(cad);
        }
        if round {
            make_round(cad, c, i);
        }
        i
    });
    if a["type"].is_string() && c.setups[i].round != round {
        return Err("A setup stays what it is: make another one.".into());
    }
    if kind.is_some_and(|k| k != c.setups[i].kind) {
        return Err("A setup stays what it is: make another one.".into());
    }
    let mut s: Setup = with(&c.setups[i], o, &["type", "up", "face", "stock", "origin", "kind", "ops", "holds", "along", "x_along", "opposite"], &[])?;
    if let Some(n) = a["opposite"].as_str() {
        let b = c.setups.iter().find(|s| s.name.eq_ignore_ascii_case(n) && s.kind == SetupKind::Mill).ok_or_else(|| format!("There is no mill setup {n}."))?;
        (s.up, s.face, s.flip, s.along, s.against, s.turned) = (b.up, b.face, b.flip, b.along, b.against, b.turned);
        s.turn_over();
    }
    if !a["x_along"].is_null() {
        s.along = Some(cad.out.edges[crate::mcp::pick_edge(cad, &a["x_along"])?].edge_ref());
    }
    if let Some(u) = a["up"].as_str() {
        s.up = six(u)?;
        if s.kind == SetupKind::Mill || s.round {
            s.face = None;
        }
    }
    if !a["face"].is_null() {
        let f = &cad.out.faces[crate::mcp::pick_face(cad, &a["face"])?];
        if f.axis.is_none() && (!f.planar || s.kind == SetupKind::Lathe || s.round) {
            return Err("The face of a setup is flat, or round for a lathe and a rotary axis.".into());
        }
        s.face = Some(f.face_ref());
    }
    if s.kind == SetupKind::Mill && a["stock"] == "before" {
        s.stock = Stock::Before;
    }
    let many = |v: &Value, n: usize| -> Result<Vec<f64>, String> { v.as_array().map(|l| l.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).filter(|l| l.len() == n).ok_or_else(|| format!("stock is a list of {n} numbers.")) };
    if !a["stock"]["bar"].is_null() {
        s.stock = Stock::Bar(many(&a["stock"]["bar"], 3)?.try_into().unwrap());
    } else if !a["stock"]["block"].is_null() {
        s.stock = Stock::Block(many(&a["stock"]["block"], 6)?.try_into().unwrap());
    } else if !a["stock"].is_null() && !(a["stock"] == "before" && s.stock == Stock::Before) {
        return Err("stock is {\"block\": [6 numbers]}, {\"bar\": [3 numbers]} or \"before\".".into());
    }
    if a["origin"].is_object() {
        s.origin = with(&s.origin, object(&a["origin"])?, &[], &[])?;
    }
    c.setups[i] = s;
    sound(&Edit { what: What::Setup(i), cam: c.clone(), fresh: false, error: None })?;
    Ok(i)
}

fn fixture(cad: &Cad, c: &mut Cam, s: usize, a: &Value) -> Result<(), String> {
    let o = object(a)?;
    let old = a["name"].as_str().and_then(|n| c.setups[s].holds.iter().position(|x| x.name.eq_ignore_ascii_case(n)));
    if a["delete"] == true {
        c.setups[s].holds.remove(old.ok_or("There is no fixture of this name to delete.")?);
        return Ok(());
    }
    let i = match (old, a["type"].as_str()) {
        (Some(i), _) => i,
        (None, Some(k)) => {
            let all = HoldKind::MILL.iter().chain(&HoldKind::LATHE);
            let k = *all.clone().find(|x| x.name().eq_ignore_ascii_case(k)).ok_or_else(|| format!("There is no fixture {k}. There are: {}.", all.map(|k| k.name()).collect::<Vec<_>>().join(", ")))?;
            let h = placed_hold(cad, c, s, k);
            c.setups[s].holds.push(h);
            c.setups[s].holds.len() - 1
        }
        _ => return Err("A fixture needs a type, or the name of one there is.".into()),
    };
    c.setups[s].holds[i] = with(&c.setups[s].holds[i], o, &["type", "kind", "delete"], &["suppressed"])?;
    sound(&Edit { what: What::Hold(s, i), cam: c.clone(), fresh: false, error: None })
}

const OWN: [&str; 9] = ["contain", "avoid", "type", "tool", "faces", "edges", "sketches", "delete", "kind"];

fn operation(cad: &Cad, c: &mut Cam, s: usize, a: &Value) -> Result<(), String> {
    let o = object(a)?;
    let old = a["name"].as_str().and_then(|n| c.setups[s].ops.iter().position(|x| x.name.eq_ignore_ascii_case(n)));
    if a["delete"] == true {
        c.setups[s].ops.remove(old.ok_or("There is no operation of this name to delete.")?);
        return Ok(());
    }
    let number = if a["tool"].is_null() { None } else { Some(tool(c, &a["tool"])?) };
    let mut op = match (old, a["type"].as_str()) {
        (Some(i), None) => c.setups[s].ops[i].clone(),
        (_, Some(k)) => {
            let k = OpKind::by_name(k).ok_or_else(|| format!("There is no operation {k}. There are: {}.", OpKind::MILL.iter().chain(&OpKind::LATHE).map(|k| k.name()).collect::<Vec<_>>().join(", ")))?;
            match old.map(|i| &c.setups[s].ops[i]).filter(|o| o.kind == k) {
                Some(o) => o.clone(),
                None => suited(c, s, k),
            }
        }
        _ => return Err("An operation needs a type, or the name of one there is.".into()),
    };
    let fits = if c.setups[s].kind == SetupKind::Lathe { &OpKind::LATHE[..] } else { &OpKind::MILL[..] };
    if !fits.contains(&op.kind) || c.setups[s].round && !op.kind.round() {
        return Err(format!("{} is not done in {}.", op.kind.name(), c.setups[s].name));
    }
    if let Some(n) = number && n != op.tool {
        op.tool = n;
        if let Some(t) = c.tool(n) {
            op.suit_in(t, c.stuff, c.setups[s].round);
        }
    }
    let t = c.tool(op.tool).ok_or_else(|| format!("{}: its tool is not in the table.", op.name))?;
    if !op.kind.tools().contains(&t.kind) {
        return Err(format!("{} is not done with a {}, but with: {}.", op.kind.name(), t.name, op.kind.tools().iter().map(|t| t.name()).collect::<Vec<_>>().join(", ")));
    }
    let mut op: Op = with(&op, o, &OWN, &["depth", "rpm", "feed", "plunge", "suppressed", "again", "copies", "lean"])?;
    let list = |k: &str| -> Result<Option<&Vec<Value>>, String> { if a[k].is_null() { Ok(None) } else { a[k].as_array().map(Some).ok_or_else(|| format!("{k} is a list.")) } };
    if let Some(l) = list("faces")? {
        op.faces = l.iter().map(|f| Ok(cad.out.faces[crate::mcp::pick_face(cad, f)?].face_ref())).collect::<Result<_, String>>()?;
    }
    if let Some(l) = list("edges")? {
        op.edges = l.iter().map(|e| Ok(cad.out.edges[crate::mcp::pick_edge(cad, e)?].edge_ref())).collect::<Result<_, String>>()?;
    }
    if let Some(l) = list("sketches")? {
        op.sketches = l.iter().map(|n| cad.doc.features.iter().find(|f| n.as_str().is_some_and(|n| f.name.eq_ignore_ascii_case(n)) && is_sketch(cad, f.id)).map(|f| f.id).ok_or_else(|| format!("There is no sketch {n}."))).collect::<Result<_, String>>()?;
    }
    for (k, to) in [("contain", &mut op.contain), ("avoid", &mut op.avoid)] {
        match &a[k] {
            Value::Null if o.contains_key(k) => *to = None,
            Value::Null => {}
            n => *to = Some(cad.doc.features.iter().find(|f| n.as_str().is_some_and(|n| f.name.eq_ignore_ascii_case(n)) && is_sketch(cad, f.id)).map(|f| f.id).ok_or_else(|| format!("There is no sketch {n}."))?),
        }
    }
    match old {
        Some(i) => c.setups[s].ops[i] = op,
        None => c.setups[s].ops.push(op),
    }
    Ok(())
}

/// Change the CAM of the part as told, and make its toolpaths.
pub fn cam_tool(cad: &mut Cad, kernel: &Kernel, a: &Value) -> Answer {
    if cad.in_assembly() {
        return Err("CAM is for parts: open the part itself.".into());
    }
    // All of it is read before anything is changed.
    let mut c = cam_or_new(cad);
    if a["machine"].is_object() {
        c.machine = with::<Machine>(&c.machine, object(&a["machine"])?, &[], &[])?;
    }
    if let Some(s) = a["stuff"].as_str() {
        let plain = |s: &str| s.to_lowercase().replace([' ', '-', '_'], "");
        c.stuff = *mendy_document::cam::Stuff::ALL.iter().find(|x| plain(&format!("{x:?}")) == plain(s)).ok_or_else(|| format!("stuff is Wood, Plastic, Aluminum, Brass, CastIron, Steel, Stainless or Titanium; not {s}."))?;
        let (stuff, m) = (c.stuff, c.machine.clone());
        c.tools.iter_mut().for_each(|t| t.suggest(stuff, &m));
    }
    for t in a["tools"].as_array().into_iter().flatten() {
        tool(&mut c, t)?;
    }
    for i in 0..c.tools.len() {
        sound(&Edit { what: What::Tool(i), cam: c.clone(), fresh: false, error: None }).map_err(|e| format!("{}: {e}", c.tools[i].name))?;
    }
    let s = if a["setup"].is_object() {
        setup(cad, &mut c, &a["setup"])?
    } else if c.setups.is_empty() {
        setup(cad, &mut c, &json!({}))?
    } else {
        cad.cam.open.min(c.setups.len() - 1)
    };
    for (i, o) in a["fixtures"].as_array().into_iter().flatten().enumerate() {
        fixture(cad, &mut c, s, o).map_err(|e| format!("Fixture {}: {e}", i + 1))?;
    }
    if a["plan"] == true {
        let ops = propose(cad, &mut c, s);
        c.setups[s].ops.extend(ops);
    }
    for (i, o) in a["operations"].as_array().into_iter().flatten().enumerate() {
        operation(cad, &mut c, s, o).map_err(|e| format!("Operation {}: {e}", i + 1))?;
    }
    if a["sort"] == true {
        c.sort_ops(s);
    }
    let none = c.setups[s].ops.iter().all(|o| o.suppressed);
    cad.cam.edit = None;
    change(cad, |x| *x = c);
    cad.cam.open = s;
    for n in a["save_to_library"].as_array().into_iter().flatten() {
        let c = cam_or_new(cad);
        let t = n.as_u64().and_then(|n| c.tool(n as u32)).ok_or_else(|| format!("There is no tool {n} to keep."))?.clone();
        cad.cam.shelf.put(&t, c.stuff);
    }
    if a["generate"] == false || none {
        return Ok(listed(cad));
    }
    ask(cad, s);
    start(cad, kernel);
    results(cad, 8.0)
}

/// What there is, without toolpaths.
fn listed(cad: &Cad) -> Value {
    let Some(c) = cam(cad) else { return json!({}) };
    json!({
        "open": c.setups.get(cad.cam.open).map(|s| &s.name),
        "setups": c.setups.iter().map(|s| json!({ "name": s.name, "fixtures": s.holds.iter().map(|h| &h.name).collect::<Vec<_>>(), "operations": s.ops.iter().map(|o| json!({ "name": o.name, "type": o.kind.name(), "tool": o.tool, "suppressed": o.suppressed })).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "tools": c.tools.iter().map(|t| json!({ "number": t.number, "name": t.name, "rpm": t.rpm, "feed": t.feed })).collect::<Vec<_>>(),
        "post": c.machine.post.name(),
    })
}

/// How the toolpaths went; waits a little for those on their way.
pub fn results(cad: &mut Cad, wait: f64) -> Answer {
    let begin = bevy::platform::time::Instant::now();
    poll(cad);
    while cad.cam.busy() && begin.elapsed().as_secs_f64() < wait {
        std::thread::sleep(std::time::Duration::from_millis(20));
        poll(cad);
    }
    if let Some((what, part)) = cad.cam.progress() {
        return Ok(json!({ "running": what, "part_done": (part * 100.0).round() / 100.0, "next": "Call cam_results until it is done." }));
    }
    if let Some(e) = &cad.cam.error {
        return Err(e.clone());
    }
    let mut v = listed(cad);
    let Some(d) = cad.cam.result().cloned() else {
        v["next"] = "There are no toolpaths yet: use cam with generate.".into();
        return Ok(v);
    };
    let short = |x: f64| (x * 1000.0).round() / 1000.0 + 0.0;
    let ops = &d.cam.setups[d.setup].ops;
    let (most, deep) = d.off();
    v["setup"] = json!(d.cam.setups[d.setup].name);
    v["up_to_date"] = fresh(cad, &d).into();
    v["minutes"] = short(d.minutes()).into();
    v["toolpaths"] = d.paths.iter().enumerate().map(|(i, p)| json!({ "operation": ops[p.op].name, "tool": p.tool, "minutes": short(d.trial.minutes[i]) })).collect();
    v["failed"] = d.failed.iter().map(|(i, e)| json!({ "operation": ops[*i].name, "why": e })).collect();
    v["left_out"] = d.idle.iter().map(|(i, why)| json!({ "operation": ops[*i].name, "why": why })).collect();
    v["problems"] = d.trial.problems.iter().map(|p| json!({ "operation": d.paths[p.path].name, "what": p.text, "at": [short(p.at.x), short(p.at.y), short(p.at.z)], "must_be_mended": p.bad })).collect();
    v["left_over_the_part_mm"] = short(most).into();
    v["cut_into_the_part_mm"] = short(deep).into();
    v["may_be_written"] = (fresh(cad, &d) && !d.bad()).into();
    if d.job.roll.is_some() {
        v["fixtures"] = "The tools are not checked against the chuck of the rotary axis: leave enough of the bar there.".into();
    } else if d.job.holds.is_empty() {
        v["fixtures"] = "None is given: it is not known if a tool meets the vise or a clamp. Ask how the stock is held, and add it.".into();
    }
    v["notes"] = d.paths.iter().filter(|p| !p.notes.is_empty()).map(|p| json!({ "operation": p.name, "notes": p.notes })).collect();
    v["note"] = NOTE.into();
    Ok(v)
}

/// The program, to be read and saved.
pub fn program(cad: &mut Cad, a: &Value) -> Answer {
    poll(cad);
    if let Some(n) = a["setup"].as_str() {
        cad.cam.open = cam(cad).and_then(|c| c.setups.iter().position(|s| s.name.eq_ignore_ascii_case(n))).ok_or_else(|| format!("There is no setup {n}."))?;
        cad.cam.version += 1;
    }
    if cad.cam.busy() {
        return Err("The toolpaths are not ready yet: call cam_results.".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let report = match a["report"].as_str() {
        Some(to) => {
            let to = std::path::PathBuf::from(to).with_extension("pdf");
            crate::platform::write_atomic(&to, super::report::pdf(cad, None)?).map_err(|e| format!("Could not save: {e}"))?;
            json!(to.display().to_string())
        }
        None => Value::Null,
    };
    let p = programs(cad)?;
    let mut v = json!({ "note": NOTE, "programs": p.iter().map(|x| {
        let n = x.text.lines().count();
        json!({ "lines": n, "begins": x.text.lines().take(40).collect::<Vec<_>>(), "ends": x.text.lines().skip(40.max(n.saturating_sub(8))).collect::<Vec<_>>() })
    }).collect::<Vec<_>>() });
    #[cfg(not(target_arch = "wasm32"))]
    if !report.is_null() {
        v["report"] = report;
    }
    if let Some(to) = a["save"].as_str() {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut to = std::path::PathBuf::from(to);
            if to.extension().is_none() {
                to.set_extension(cam(cad).map_or("nc", |c| c.machine.post.ext()));
            }
            v["saved"] = write_all(&to, &p)?.iter().map(|p| p.display().to_string()).collect();
        }
        #[cfg(target_arch = "wasm32")]
        return Err(format!("{to} cannot be written from the browser: Post Process downloads it."));
    }
    Ok(v)
}
