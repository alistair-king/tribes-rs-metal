//! The convex solids of a building. Players collide with these and not with the
//! faces that are drawn, so some walls can't be seen.
use super::{at, floats, invalid, short, word, Model, Point, Reader};
use std::io;

/// A flat face with any number of corners.
pub(crate) struct Side {
    pub corners: Vec<Point>,
    pub normal: Point,
    /// A bit for each group that it belongs to.
    pub groups: u8,
}
/// A convex part of a building, without the sides that nothing can reach.
pub(crate) struct Part {
    pub sides: Vec<Side>,
    /// The normals of its planes, each with the groups that count when something
    /// moves against it.
    pub planes: Vec<(Point, u8)>,
}

pub(super) struct Solids<'a> {
    solids: &'a [[u8; 52]],
    /// Lists that the solids share.
    planes: &'a [[u8; 2]],
    points: &'a [[u8; 4]],
    faces: &'a [u8],
}

impl<'a> Solids<'a> {
    /// They follow the lightmaps.
    pub fn read(r: &mut Reader<'a>) -> io::Result<Self> {
        r.records::<4>()?; // surfaces of solid leaves
        r.records::<16>()?; // lights that change
        r.records::<13>()?; // their states
        r.records::<10>()?; // the surfaces they change
        let size = r.count()?;
        r.take(4 + size)?; // flags and lightmaps for them
        r.records::<1>()?; // names
        if r.count()? != 0 {
            return Err(invalid("unsupported DIF with parts"));
        }
        let solids = r.records()?;
        r.records::<1>()?; // this and the next four are for other uses
        r.records::<4>()?;
        r.records::<2>()?;
        r.records::<4>()?;
        r.records::<4>()?;
        Ok(Self {
            solids,
            planes: r.records()?,
            points: r.records()?,
            faces: r.records::<1>()?.as_flattened(),
        })
    }
    /// Each solid. Corners go round to the right, seen from the front.
    pub fn parts(&self, model: &Model) -> io::Result<Vec<Part>> {
        let part = |solid: &[u8; 52]| {
            let [first_plane, first_point, start] = [40, 44, 48].map(|i| word(&solid[i..]));
            let faces = self.faces.get(start..);
            let mut r = Reader(faces.ok_or_else(|| invalid("DIF index out of bounds"))?);
            let byte = |r: &mut Reader| r.take(1).map(|b| b[0] as usize);
            let pair = |r: &mut Reader| r.take(2).map(|b| b[0] as usize * 256 + b[1] as usize);
            let normal = |i: usize| model.normal(short(at(self.planes, first_plane + i)?));
            let count = byte(&mut r)?;
            let groups = r.take(count)?.iter().enumerate();
            let planes = groups.map(|(i, groups)| Ok((normal(i)?, *groups)));
            let planes = planes.collect::<io::Result<_>>()?;
            let points = pair(&mut r)?;
            r.take(points)?; // their groups
            let count = byte(&mut r)?;
            let sides = (0..count).map(|_| {
                let corners = byte(&mut r)?;
                let groups = byte(&mut r)? as u8;
                let normal = normal(byte(&mut r)?)?;
                let corners = (0..corners).map(|_| {
                    let point = at(self.points, first_point + pair(&mut r)?)?;
                    floats(at(model.points, word(point))?)
                });
                Ok(Side {
                    corners: corners.collect::<io::Result<_>>()?,
                    normal,
                    groups,
                })
            });
            let sides = sides.collect::<io::Result<_>>()?;
            Ok(Part { sides, planes })
        };
        self.solids.iter().map(part).collect()
    }
}
