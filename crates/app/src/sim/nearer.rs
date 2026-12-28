//! Where the stress of a steady study is highest, the mesh is made finer and
//! the study solved again, until it changes little: a hole or a fillet bears
//! more than a coarse mesh tells. And where no mesh has an answer: at sharp
//! inside corners and at the rim of a fixture.

use mendy_fea::{Answer, DVec3, Mesh, Model, Near};

type P3 = DVec3;

fn corners(m: &Mesh, s: &[u32; 6]) -> [P3; 3] {
    [s[0], s[1], s[2]].map(|i| m.nodes[i as usize])
}

/// Nodes where the stress grows for ever as the mesh gets finer, by body:
/// each with how long the sides about it are.
pub fn endless(m: &Model) -> Vec<Vec<(P3, f64)>> {
    let mut out = vec![];
    for (b, (mesh, _)) in m.bodies.iter().enumerate() {
        let held: std::collections::HashSet<u32> = m.holds.iter().flat_map(|h| &h.faces).filter(|f| f.0 == b).map(|f| f.1).collect();
        let mut at: std::collections::BTreeMap<u32, f64> = Default::default();
        // The sides of the skin, and the triangles at either hand.
        let mut sides: std::collections::HashMap<(u32, u32), Vec<usize>> = Default::default();
        for (t, s) in mesh.skin.iter().enumerate() {
            let p = corners(mesh, s);
            let long = p[0].distance(p[1]).max(p[1].distance(p[2])).max(p[2].distance(p[0]));
            if held.contains(&mesh.face[t]) {
                for i in s {
                    let l = at.entry(*i).or_default();
                    *l = l.max(long);
                }
            }
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                sides.entry((s[i].min(s[j]), s[i].max(s[j]))).or_default().push(t);
            }
        }
        for ((i, j), t) in sides {
            let [x, y] = t[..] else { continue };
            if mesh.face[x] == mesh.face[y] {
                continue;
            }
            let (p, q) = (corners(mesh, &mesh.skin[x]), corners(mesh, &mesh.skin[y]));
            let up = |p: &[P3; 3]| (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let (u, v) = (up(&p), up(&q));
            let beyond = (q[0] + q[1] + q[2]) / 3.0 - (p[0] + p[1] + p[2]) / 3.0;
            // (An inside corner, and no smooth meeting of two faces.)
            if u.dot(v) < 0.8 && beyond.dot(u) > 0.0 {
                let long = mesh.nodes[i as usize].distance(mesh.nodes[j as usize]);
                for k in [i, j] {
                    let l = at.entry(k).or_default();
                    *l = l.max(long);
                }
            }
        }
        out.push(at.into_iter().map(|(i, l)| (mesh.nodes[i as usize], l)).collect());
    }
    out
}

/// Is this place too near to one of those to be believed?
pub fn beside(e: &[(P3, f64)], p: P3) -> bool {
    e.iter().any(|(q, l)| q.distance(p) < 1.5 * l)
}

/// The nodes on round faces, by body.
fn round(m: &Mesh) -> Vec<u32> {
    let mut first: std::collections::BTreeMap<u32, (P3, bool)> = Default::default();
    for (s, f) in m.skin.iter().zip(&m.face) {
        let p = corners(m, s);
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        let e = first.entry(*f).or_insert((n, false));
        e.1 |= e.0.dot(n) < 0.995;
    }
    let mut v: Vec<u32> = m.skin.iter().zip(&m.face).filter(|(_, f)| first[f].1).flat_map(|(s, _)| *s).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The highest share of what the material bears on round faces, and where the
/// mesh is to be finer for it, by body.
pub fn hot(m: &Model, r: &Answer, share: &dyn Fn(usize, &[f64; 6]) -> f64) -> (f64, Vec<Vec<Near>>) {
    let never = endless(m);
    let mut all: Vec<(f64, usize, u32)> = vec![];
    for (b, (mesh, _)) in m.bodies.iter().enumerate() {
        all.extend(round(mesh).into_iter().map(|i| (share(b, &r.stress[b][i as usize]), b, i)));
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Vec<Near>> = vec![vec![]; m.bodies.len()];
    // How long the sides of the skin are at each node.
    let long: Vec<Vec<f64>> = m.bodies.iter().map(|(mesh, _)| {
        let mut l = vec![0f64; mesh.nodes.len()];
        for s in &mesh.skin {
            let p = corners(mesh, s);
            let most = p[0].distance(p[1]).max(p[1].distance(p[2])).max(p[2].distance(p[0]));
            s.iter().for_each(|i| l[*i as usize] = l[*i as usize].max(most));
        }
        l
    }).collect();
    let (mut most, mut some) = (0.0, 0);
    for (x, b, i) in all {
        if x < 0.7 * most || some >= 60 {
            break;
        }
        let p = m.bodies[b].0.nodes[i as usize];
        let l = long[b][i as usize];
        if out[b].iter().any(|n| n.at.distance(p) < 0.7 * n.reach) || beside(&never[b], p) {
            continue;
        }
        most = f64::max(most, x);
        out[b].push(Near { at: p, reach: l, size: l * 0.5 });
        some += 1;
    }
    (most, out)
}
