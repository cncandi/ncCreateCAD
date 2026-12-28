//! Bodies to bytes and back, exactly: `MBREP1`, then for each body its
//! vertices, edges and faces. After them, if there are colors: `CDCL`, how
//! many, and for each its place (first the bodies, then their faces) and
//! red, green and blue. Numbers are little-endian.

use crate::api::{Color, Error, Solid};
use crate::curve::Curve;
use crate::math::Frame;
use crate::nurbs::{Sheet, Spline};
use crate::surf::Surf;
use crate::topo::*;
use glam::DVec3;
use crate::hash::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;

const MAGIC: &[u8; 6] = b"MBREP1";

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn n(&mut self, n: usize) {
        self.0.extend((n as u32).to_le_bytes());
    }
    fn f(&mut self, x: &[f64]) {
        x.iter().for_each(|x| self.0.extend(x.to_le_bytes()));
    }
    fn p(&mut self, p: DVec3) {
        self.f(&p.to_array());
    }
    fn fs(&mut self, x: &[f64]) {
        self.n(x.len());
        self.f(x);
    }
    fn ps(&mut self, x: &[DVec3]) {
        self.n(x.len());
        x.iter().for_each(|p| self.p(*p));
    }
    fn frame(&mut self, f: &Frame) {
        [f.o, f.x, f.y, f.z].into_iter().for_each(|p| self.p(p));
    }
    fn curve(&mut self, c: &Curve) {
        match c {
            Curve::Line { o, d } => {
                self.n(0);
                self.p(*o);
                self.p(*d);
            }
            Curve::Circle { f, r } => {
                self.n(1);
                self.frame(f);
                self.f(&[*r]);
            }
            Curve::Ellipse { f, a, b } => {
                self.n(2);
                self.frame(f);
                self.f(&[*a, *b]);
            }
            Curve::Helix { f, r, dr, rise } => {
                self.n(3);
                self.frame(f);
                self.f(&[*r, *dr, *rise]);
            }
            Curve::Spline(s) => {
                self.n(4);
                self.n(s.deg);
                self.fs(&s.knots);
                self.ps(&s.cps);
                self.fs(&s.w);
            }
        }
    }
    fn surf(&mut self, s: &Surf) {
        let (k, f, x): (usize, &Frame, &[f64]) = match s {
            Surf::Plane { f } => (0, f, &[]),
            Surf::Cylinder { f, r } => (1, f, &[*r]),
            Surf::Cone { f, r, k } => (2, f, &[*r, *k]),
            Surf::Sphere { f, r } => (3, f, &[*r]),
            Surf::Torus { f, r, t } => (4, f, &[*r, *t]),
            Surf::Sheet(s) => {
                self.n(5);
                [s.du, s.dv, s.nu, s.nv, s.closed_u as usize, s.closed_v as usize].into_iter().for_each(|n| self.n(n));
                self.fs(&s.ku);
                self.fs(&s.kv);
                self.ps(&s.cps);
                self.fs(&s.w);
                return;
            }
        };
        self.n(k);
        self.frame(f);
        self.f(x);
    }
    fn body(&mut self, b: &Body) {
        let (v, e) = (b.verts(), b.edges());
        let vi: HashMap<*const Vert, usize> = v.iter().enumerate().map(|(i, v)| (Arc::as_ptr(v), i)).collect();
        let ei: HashMap<*const Edg, usize> = e.iter().enumerate().map(|(i, e)| (Arc::as_ptr(e), i)).collect();
        self.ps(&v.iter().map(|v| v.p).collect::<Vec<_>>());
        self.n(e.len());
        for e in &e {
            self.curve(&e.c);
            self.f(&[e.a, e.b]);
            e.v.iter().for_each(|v| self.n(vi[&Arc::as_ptr(v)]));
        }
        self.n(b.faces.len());
        for f in &b.faces {
            self.surf(&f.s);
            self.n(f.flip as usize);
            self.n(f.loops.len());
            for l in &f.loops {
                self.n(l.len());
                l.iter().for_each(|c| self.n(ei[&Arc::as_ptr(&c.e)] * 2 + c.fwd as usize));
            }
        }
    }
}

struct In<'a>(&'a [u8]);

impl In<'_> {
    fn n(&mut self) -> Option<usize> {
        let (a, b) = self.0.split_first_chunk::<4>()?;
        self.0 = b;
        Some(u32::from_le_bytes(*a) as usize)
    }
    fn f(&mut self) -> Option<f64> {
        let (a, b) = self.0.split_first_chunk::<8>()?;
        self.0 = b;
        Some(f64::from_le_bytes(*a)).filter(|x| x.is_finite())
    }
    /// A count of things of at least so many bytes each.
    fn count(&mut self, size: usize) -> Option<usize> {
        self.n().filter(|n| n.checked_mul(size).is_some_and(|x| x <= self.0.len()))
    }
    fn p(&mut self) -> Option<DVec3> {
        Some(DVec3::new(self.f()?, self.f()?, self.f()?))
    }
    fn fs(&mut self) -> Option<Vec<f64>> {
        (0..self.count(8)?).map(|_| self.f()).collect()
    }
    fn ps(&mut self) -> Option<Vec<DVec3>> {
        (0..self.count(24)?).map(|_| self.p()).collect()
    }
    fn frame(&mut self) -> Option<Frame> {
        Some(Frame { o: self.p()?, x: self.p()?, y: self.p()?, z: self.p()? })
    }
    fn curve(&mut self) -> Option<Curve> {
        Some(match self.n()? {
            0 => Curve::Line { o: self.p()?, d: self.p()? },
            1 => Curve::Circle { f: self.frame()?, r: self.f()? },
            2 => Curve::Ellipse { f: self.frame()?, a: self.f()?, b: self.f()? },
            3 => Curve::Helix { f: self.frame()?, r: self.f()?, dr: self.f()?, rise: self.f()? },
            4 => {
                let s = Spline { deg: self.n()?, knots: self.fs()?, cps: self.ps()?, w: self.fs()? };
                let ok = s.deg > 0 && s.cps.len() > s.deg && s.knots.len() == s.cps.len() + s.deg + 1 && (s.w.is_empty() || s.w.len() == s.cps.len());
                return ok.then_some(Curve::Spline(s));
            }
            _ => return None,
        })
    }
    fn surf(&mut self) -> Option<Surf> {
        Some(match self.n()? {
            0 => Surf::Plane { f: self.frame()? },
            1 => Surf::Cylinder { f: self.frame()?, r: self.f()? },
            2 => Surf::Cone { f: self.frame()?, r: self.f()?, k: self.f()? },
            3 => Surf::Sphere { f: self.frame()?, r: self.f()? },
            4 => Surf::Torus { f: self.frame()?, r: self.f()?, t: self.f()? },
            5 => {
                let n: Vec<usize> = (0..6).map(|_| self.n()).collect::<Option<_>>()?;
                let (ku, kv, cps, w) = (self.fs()?, self.fs()?, self.ps()?, self.fs()?);
                let ok = n[0] > 0 && n[1] > 0 && n[2] > n[0] && n[3] > n[1] && ku.len() == n[2] + n[0] + 1 && kv.len() == n[3] + n[1] + 1 && n[2].checked_mul(n[3]) == Some(cps.len()) && (w.is_empty() || w.len() == cps.len());
                if !ok {
                    return None;
                }
                let mut s = Sheet::new(n[0], n[1], ku, kv, cps, w);
                (s.closed_u, s.closed_v) = (n[4] != 0, n[5] != 0);
                Surf::Sheet(s.into())
            }
            _ => return None,
        })
    }
    fn body(&mut self) -> Option<Body> {
        let v: Vec<V> = self.ps()?.into_iter().map(vert).collect();
        let n = self.count(20)?;
        let e: Vec<E> = (0..n)
            .map(|_| {
                let c = self.curve()?;
                let (a, b) = (self.f()?, self.f()?);
                Some(edge(c, a, b, v.get(self.n()?)?.clone(), v.get(self.n()?)?.clone()))
            })
            .collect::<Option<_>>()?;
        let n = self.count(12)?;
        let faces: Vec<F> = (0..n)
            .map(|_| {
                let (s, flip) = (self.surf()?, self.n()? != 0);
                let loops = (0..self.count(4)?)
                    .map(|_| {
                        (0..self.count(4)?)
                            .map(|_| {
                                let k = self.n()?;
                                Some(Co::new(e.get(k / 2)?, k % 2 == 1))
                            })
                            .collect::<Option<Loop>>()
                    })
                    .collect::<Option<_>>()?;
                Some(face(s, flip, loops))
            })
            .collect::<Option<_>>()?;
        Some(Body::new(faces))
    }
}

pub fn write(bodies: &[&Body]) -> Vec<u8> {
    let mut o = Out(MAGIC.to_vec());
    o.n(bodies.len());
    bodies.iter().for_each(|b| o.body(b));
    o.0
}

pub fn read(b: &[u8]) -> Option<Vec<Body>> {
    read_some(b).map(|x| x.0)
}

/// The bodies, and what stands after them.
fn read_some(b: &[u8]) -> Option<(Vec<Body>, &[u8])> {
    let mut i = In(b.strip_prefix(MAGIC)?);
    let bodies = (0..i.count(4)?).map(|_| i.body()).collect::<Option<_>>()?;
    Some((bodies, i.0))
}

impl Solid {
    pub fn write_brep<'a, W: Write>(solids: impl IntoIterator<Item = &'a Solid>, w: &mut W) -> Result<(), Error> {
        let all: Vec<&Solid> = solids.into_iter().collect();
        let mut out = write(&all.iter().map(|s| s.body()).collect::<Vec<_>>());
        let ids = all.iter().map(|s| s.id()).chain(all.iter().flat_map(|s| s.body().faces.iter().map(|f| f.id)));
        let whose = (0..all.len()).chain(all.iter().enumerate().flat_map(|(i, s)| std::iter::repeat_n(i, s.body().faces.len())));
        let colors: Vec<(usize, Color)> = ids.zip(whose).enumerate().filter_map(|(at, (id, i))| all[i].colormap().get(&id).map(|c| (at, *c))).collect();
        if !colors.is_empty() {
            out.extend(b"CDCL");
            out.extend((colors.len() as u32).to_le_bytes());
            for (at, c) in colors {
                out.extend((at as u32).to_le_bytes());
                [c.r, c.g, c.b].into_iter().for_each(|x| out.extend(x.to_le_bytes()));
            }
        }
        w.write_all(&out).map_err(Error::Io)
    }
    /// Those written by [`Solid::write_brep`], and those of files that
    /// OpenCASCADE made.
    pub fn read_brep<R: Read>(r: &mut R) -> Result<Vec<Solid>, Error> {
        let mut b = vec![];
        r.read_to_end(&mut b).map_err(Error::Io)?;
        if crate::step::older::is(&b) {
            return crate::step::older::read(&b).map_err(Error::Validation);
        }
        let (bodies, rest) = read_some(&b).ok_or_else(|| Error::Validation("these are not bodies of this kernel".into()))?;
        let mut all: Vec<Solid> = bodies.into_iter().map(Solid::new).collect();
        let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if let Some(r) = rest.strip_prefix(b"CDCL").filter(|r| r.len() >= 4) {
            let faces: Vec<(usize, u64)> = all.iter().enumerate().flat_map(|(i, s)| s.body().faces.iter().map(move |f| (i, f.id))).collect();
            for c in r[4..].chunks_exact(16).take(word(r) as usize) {
                let at = word(c) as usize;
                let place = if at < all.len() { Some((at, all[at].id())) } else { faces.get(at - all.len()).copied() };
                let [r, g, b] = [4, 8, 12].map(|i| f32::from_bits(word(&c[i..])));
                if let Some((i, id)) = place {
                    all[i].colormap_mut().insert(id, Color { r, g, b });
                }
            }
        }
        Ok(all)
    }
}
