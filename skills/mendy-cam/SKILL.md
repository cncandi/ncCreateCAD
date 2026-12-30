---
name: mendy-cam
description: Use when the user asks in ncCreateCAD to machine a part, for CAM, toolpaths, G-code, a CNC mill, router or lathe, for speeds and feeds, for engraving or carving letters, or how long a part takes to cut. Plan it with cam, mend what cam_results finds, and write the program with cam_program.
---

# CAM in ncCreateCAD

**It is experimental: no part has been cut with it yet.** Say so to the user every time a program is written, and tell them to run it in the air first, well above the stock, with a hand on the stop.

`cam` keeps the machine, the tools, the setups (how the part is held) and the operations (what is cut) with the part, makes the toolpaths and tries them on the stock. It works in parts, not in assemblies: open the part.

## Ask before planning

Do not guess these; a wrong guess breaks tools:

1. **Machine:** its control (`post`), its greatest spindle speed and feed, whether it changes tools by itself, and how far it travels.
2. **Material and stock:** `set_appearance {"material": ...}` for the part, and the real size of the block.
3. **Tools the user has:** kind, diameter, how far each stands out of its holder, how high it cuts.
4. **How it is held:** a vise (its jaws, and how much of the stock is between them), clamps and where they stand, screws, or a chuck. Give each as one of the `fixtures`; what is not given is not checked.

## Order

1. Setup: the way that is `up` looks to the spindle. Pick the side with the most to cut.
2. Operations in the usual order: `Face Mill`; `Area Clearance` with `"pattern": "Adaptive"` and the thickest tool that gets in, then once more with a thinner one; `Pocket` or `Flat Area` for flat floors, `Contour` for walls; `Constant Stepover`, `Parallel` or `Z Level` for shapes, `Pencil Mill` for their inside corners; holes: a center drill, `Drill`, `Helical Bore` for wide ones, reamer, `Thread Mill` or tap; `Chamfer`, letters; and last the `Contour` that cuts it out, with `tabs` if nothing else holds it. `"plan": true` proposes these; read what it made and change it. `"sort": true` puts those there are in this order.
3. Read the answer. `failed` and every problem with `must_be_mended` have to be gone. `cut_into_the_part_mm` should be near 0 (up to about 0.05 for shapes that are not flat), and `left_over_the_part_mm` shows what no operation reached: often inside corners that are tighter than the tool, or the underside.
4. `cam_program` with `save`. A machine that does not change tools gets one file for each change, numbered in the order they are run; the zero must be found again in Z after each.
5. For the person at the machine: `cam_program` with `"report": "job.pdf"` writes a job report of all setups, each on its own sheet: pictures of the part in its stock with the zero and the fixtures, where X0, Y0 and Z0 are, and for each program its tools, speeds, lowest Z and time.

When it answers `running`, call `cam_results` until it is done.

## Example: a plate with a pocket and four holes

Y is up; the pocket is 6 deep. The 6 mm end mill clears and cuts out, a 5 mm drill makes the holes.

```json
{"commands": [
  {"command": "box", "params": {"size": [80, 12, 50], "center": [0, 6, 0]}},
  {"command": "box", "params": {"size": [50, 6, 25], "center": [0, 9, 0], "cut": true}},
  {"command": "cylinder", "params": {"diameter": 5, "height": 12, "base": [-33, 0, -18], "axis": "y", "cut": true}},
  {"command": "cylinder", "params": {"diameter": 5, "height": 12, "base": [33, 0, -18], "axis": "y", "cut": true}},
  {"command": "cylinder", "params": {"diameter": 5, "height": 12, "base": [33, 0, 18], "axis": "y", "cut": true}},
  {"command": "cylinder", "params": {"diameter": 5, "height": 12, "base": [-33, 0, 18], "axis": "y", "cut": true}},
  {"command": "cam", "params": {
    "machine": {"post": "Grbl", "max_rpm": 24000, "max_feed": 3000},
    "stuff": "Aluminum",
    "setup": {"type": "mill", "up": "y", "stock": {"block": [5, 5, 5, 5, 0, 1]}},
    "operations": [
      {"type": "Face Mill", "tool": {"kind": "EndMill", "diameter": 6}},
      {"type": "Pocket", "tool": {"kind": "EndMill", "diameter": 6}, "faces": [[0, 6, 0]], "pattern": "Adaptive"},
      {"type": "Drill", "tool": {"kind": "Drill", "diameter": 5}},
      {"type": "Contour", "tool": {"kind": "EndMill", "diameter": 6}, "tabs": 4}
    ]}}
]}
```

The corners of the pocket are square here, and the tool is round: some stands in them, and the answer says so in `left_over_the_part_mm`. Give inside corners a fillet a little larger than the radius of the tool.

To change something, name it: `{"operations": [{"name": "Pocket1", "step_down": 1.5}]}`. `{"name": "Pocket1", "delete": true}` takes it out.

## Rest machining

Operations of a setup, and setups that go on from another, know what was cut before. `Face Mill`, `Area Clearance`, `Pocket`, `Flat Area`, `Contour`, `Helical Bore` and the rough ones of a lathe take only what is left, down to a thin skin on a wall. So a second, thinner tool is the same operation once more: it goes into the corners the first one missed. One that finds nothing is left out, and the answer says so: move or delete it, or give `"again": true` to cut all of it once more (a last light pass, a tool that was bent away).

Finishing operations for shapes go over all of their faces. Give them `rest`, the diameter of the ball before, to send a thinner ball only into the corners.

- `cuts` and `cut_step`: a `Contour` that comes to the wall in side passes. `spring`: the last pass again, at the same place.
- `wear`: the control corrects the wear of the tool (G41, G42). The offset holds only the wear: 0 for a new tool. Not on GRBL.
- `contain`, `avoid`: names of closed sketches the tool stays in, or out of.
- `copies`: the same toolpath at more places, `{"Linear": {"count": [3, 1], "step": [40, 0]}}` `{"Circular": {"count": 6, "center": [0, 0], "angle": 360}}` or `{"Mirror": {"y": false, "at": 0, "alone": false}}`, in the setup's X and Y. The mirrored one is planned anew, so that it still climbs.
- `corner_feed`: percent of the feed in inside corners, where the tool bites wider: 60 to 80 for thin tools and hard metal.

## Slots and narrow ways

- `Slot Mill`: the floor of a slot, or lines (`edges`, `sketches`) with `width` (0: as wide as the tool). With `"pattern": "Adaptive"` a thinner tool goes in loops: `step_over` 0.05 to 0.15, and `step_down` up to what it cuts high. `back_feed` is how fast it comes back in each loop.
- `Peel Mill`: the same between two walls: the `edges` of both, or of one and a `width`. The best way through a deep opening in hard metal.
- `"finish": true` goes once around the walls at the end.

## Fixtures

`fixtures` holds the stock of the setup. The toolpaths go around them or over them, and the check tries the tool, its shank and its holder against them.

```json
{"setup": {"name": "Mill Setup 1"}, "fixtures": [
  {"type": "Vise", "grip": 4, "wide": 100},
  {"type": "Clamp", "at": [38, 0], "turned": 0}
]}
```

- `at` is counted from the middle of the stock along the setup's X and Y. A vise presses along Y; `"turned": 90` makes it press along X. A clamp comes from the side it is `turned` to.
- `"part": true` when the jaws hold finished sides, as in the second setup.
- `apart` of the setup is how far the tools stay away (1 mm).
- `left_out` and `notes` say what could not be cut because of them: move the clamp, or cut that in another setup. Never delete a fixture only to make a problem go away.

## More than one side

Each side is its own setup with its own program: another `setup` with `"opposite": "Mill Setup 1"`, or any side by `up`, or by a `face` that looks up (`"flip": true`: that lies on the table). `x_along` turns it so that an edge goes along X, `turned` and `tilt` do the rest by degrees. With `"stock": "before"` it begins with what the setups before it left; `opposite` does that by itself. Hollows beneath are taken as full there. The fixtures of the first side do not hold the second: give new ones. On a machine with a table that turns, set `"rotary": "Ac"` or `"Bc"`; the program then turns the part from the first setup to this one.

## Rotary axis (4 axis)

`"setup": {"type": "rotary", "face": [x, y, z]}` with a point on a round face (or `"up": "x"`, the way the axis goes), and `"machine": {"rotary": "A"}` (`"B"` when it lies along Y). The part is cut from a round bar, all round, turning while it is cut; the tool always points at the axis. X0 is the free end, Z0 the axis; `"stock": {"bar": [1, 10, 2]}` leaves 10 mm at the held end. Fixtures are not given there: say to the user that nothing checks the chuck.

- Floors of `Pocket`, `Slot Mill` and `Contour` are round faces about the axis; holes point at the axis; sketches on a plane along the axis are wrapped around the part, as long as they are drawn.
- Any other shape: `Area Clearance`, then `Parallel` with a ball and `"angle": 90` (around) or 0 (along the axis).
- Feeds are written as time (G93), for the speed at the tool depends on how far out it cuts.

A part that is only to be turned to another side, and stands still while it is cut, is several mill setups on a machine with `rotary`.

## Leaning tools (5 axis)

Only for a machine with a table that tilts and turns: `"machine": {"rotary": "Ac"}` or `"Bc"`. Ask if its control follows the table (`"tcp": true`: G43.4, G234, TRAORI). If not, `pivot` is needed: where the two axes meet, measured from the zero with the part clamped. `reversed` if they count the other way. A wrong one of these cuts a wrong part: have the user check it with a tool in the air.

- `lean`: the most degrees a ball end mill leans along the shape in `Parallel`, `Z Level`, `Constant Stepover`, `Radial`, `Spiral`, `Pencil Mill` and `Curve Project`; `lean_off` keeps it off its own tip, which does not turn. So a short tool gets to steep walls: it leans away where its shank or holder would meet the part.
- `Swarf Mill`: walls that lean the same way all along, with the side of the tool in one pass. Give their `faces`; they begin and end level. Clear them first.

## Tool library

The user's tools for every part: `"tool": {"library": "6 mm Flat End Mill"}`. A wrong name answers with all there are. `"save_to_library": [3]` keeps tool 3 with its speeds; only when the user wants that.

## Lathe

`"setup": {"type": "lathe", "face": [x, y, z]}` with a point on a round face; `"stock": {"bar": [1, 10, 1]}` leaves 10 mm behind the part for the chuck and the cut off. Then `Turn Face`, `Turn Rough`, `Turn Finish`, `Drill`, `Bore Rough`, `Bore Finish`, `Groove`, `Turn Thread` and last `Cut Off`.

## Numbers to begin with

- Speeds and feeds of new tools come from the material, on the careful side. For a light router take half of the depth per pass.
- `step_down`: 0.25 of the diameter in steel, 0.4 in aluminum, 0.8 in wood and plastic. With `Adaptive` it may be 1 to 2 diameters, with a `step_over` of 0.1 to 0.2.
- `leave` 0.2 to 0.3 mm when a finishing pass follows.
- A tool must stand out further than it goes deep; longer tools bend: more than 4 diameters needs lighter cuts.

## Report

Say the machine, stock and tools you assumed, the time, what is left standing and why, which fixtures were given (without any, clamps are not checked), and that CAM is experimental.
