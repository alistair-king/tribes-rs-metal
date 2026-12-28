//! Buildings of the first game. An index (`.dis`) names a file with the form
//! (`.dig`), one with the light (`.dil`) and a list of materials (`.dml`).
use super::{Looks, Piece, Point, LIGHT_EDGE};
use crate::{
    draw::Vertex,
    first::{lzh, materials, stored, walls::Walls},
    invalid,
};
use std::{
    collections::{BTreeMap, HashMap},
    io,
};

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let parts = self.0.split_at_checked(n);
        let (a, b) = parts.ok_or_else(|| invalid("a building ends too early"))?;
        self.0 = b;
        Ok(a)
    }
    fn int(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn size(&mut self) -> io::Result<usize> {
        Ok(self.int()? as usize)
    }
    fn floats<const N: usize>(&mut self) -> io::Result<[f32; N]> {
        super::floats(self.take(N * 4)?)
    }
    fn records<const N: usize>(&mut self, count: usize) -> io::Result<&'a [[u8; N]]> {
        let size = count.checked_mul(N);
        let size = size.ok_or_else(|| invalid("a building ends too early"))?;
        Ok(self.take(size)?.as_chunks().0)
    }
}
fn at<T>(list: &[T], i: usize) -> io::Result<&T> {
    list.get(i)
        .ok_or_else(|| invalid("bad reference in a building"))
}
fn short(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}
fn word(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// The files that belong to a building, for the finest of its details.
pub(crate) struct Index {
    pub form: String,
    pub light: String,
    /// The light that `light` may only change a part of.
    pub whole_light: String,
    pub materials: String,
}
pub(crate) fn index(bytes: &[u8]) -> io::Result<Index> {
    let mut r = Reader(bytes);
    if r.take(4)? != b"ITRs" {
        return Err(invalid("not a building"));
    }
    r.int()?; // bytes that follow
    if r.int()? != 3 {
        return Err(invalid("unsupported version of a building"));
    }
    let states = r.size()?;
    let states = r.records::<12>(states)?;
    let details = r.size()?;
    let details = r.records::<16>(details)?;
    let lights = r.size()?;
    let lights = r.records::<4>(lights)?;
    let others = r.size()?;
    r.records::<4>(others)?;
    let names = r.size()?;
    let names = r.take(names)?;
    let materials = r.size()?;
    let name = |from: usize| {
        let name = names.get(from..).unwrap_or_default();
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        String::from_utf8_lossy(name).to_ascii_lowercase()
    };
    // The state is always the same one. Its first detail is the finest.
    let finest = at(details, word(at(states, 0)?, 4))?;
    let light = name(word(at(lights, word(finest, 8))?, 0));
    // As in `bunker4-000-1.dil`, which belongs to `bunker4-000.dil`.
    let parts: Vec<_> = light.splitn(3, '-').collect();
    let whole_light = match parts[..] {
        [building, detail, _] => format!("{building}-{detail}.dil"),
        _ => light.clone(),
    };
    Ok(Index {
        form: name(word(finest, 4)),
        light,
        whole_light,
        materials: name(materials),
    })
}

struct Form<'a> {
    bounds: [Point; 2],
    surfaces: &'a [[u8; 20]],
    /// Numbers of a point and of a place in the picture.
    corners: &'a [[u8; 4]],
    points: &'a [[u8; 12]],
    places: &'a [[u8; 8]],
    /// How often the pictures were halved.
    halved: u32,
    /// The tree that says what is inside of walls: for each plane what is
    /// ahead of it and what is behind.
    nodes: &'a [[u8; 8]],
    solid: &'a [[u8; 12]],
    /// Which surfaces belong to what is solid, packed.
    seen: &'a [u8],
    planes: &'a [[u8; 16]],
}
impl<'a> Form<'a> {
    fn read(bytes: &'a [u8]) -> io::Result<Self> {
        let (version, body, _) = stored(bytes, "ITRGeometry")?;
        if version != 7 {
            return Err(invalid("unsupported version of a building"));
        }
        let mut r = Reader(body);
        r.int()?; // a number that the light has as well
        r.int()?; // the size of pictures, already part of their places
        let bounds = [r.floats()?, r.floats()?];
        let mut counts = [0; 9];
        for count in &mut counts {
            *count = r.size()?;
        }
        let [surfaces, nodes, solid, empty, seen, corners, points, places, planes] = counts;
        let surfaces = r.records(surfaces)?;
        let nodes = r.records(nodes)?;
        let solid = r.records(solid)?;
        r.records::<44>(empty)?;
        let seen = r.take(seen)?;
        let corners = r.records(corners)?;
        let points = r.records(points)?;
        let places = r.records(places)?;
        let planes = r.records(planes)?;
        let halved = r.int()?;
        if halved > 8 {
            return Err(invalid("bad pictures of a building"));
        }
        Ok(Self {
            bounds,
            surfaces,
            corners,
            points,
            places,
            halved,
            nodes,
            solid,
            seen,
            planes,
        })
    }
}

/// The corners of each surface and the number of its material.
pub(crate) fn surfaces(form: &[u8]) -> io::Result<Vec<(Vec<Point>, usize)>> {
    let form = Form::read(form)?;
    let surfaces = form.surfaces.iter().map(|surface| {
        let first = word(surface, 8);
        let corners = form.corners.get(first..first + usize::from(surface[16]));
        let corners = corners.ok_or_else(|| invalid("bad reference in a building"))?;
        let corners = corners.iter();
        let corners = corners.map(|corner| super::floats(at(form.points, short(corner, 0))?));
        Ok((corners.collect::<io::Result<_>>()?, surface[1].into()))
    });
    surfaces.collect()
}
/// Where walls are.
pub(crate) fn walls(form: &[u8]) -> io::Result<Walls> {
    let form = Form::read(form)?;
    let nodes = form.nodes.iter().enumerate().map(|(i, node)| {
        let sides = [2, 4].map(|at| short(node, at) as u16 as i16);
        // A tree that leads back to itself would never end.
        let known = |next: &i16| {
            let next = usize::try_from(*next);
            next.map_or(true, |next| (i + 1..form.nodes.len()).contains(&next))
        };
        let plane = short(node, 0);
        if plane >= form.planes.len() || !sides.iter().all(known) {
            return Err(invalid("bad reference in a building"));
        }
        Ok((plane, sides))
    });
    let solid = form.solid.iter().map(|solid| {
        let first = word(solid, 0);
        let bytes = form.seen.get(first..first + short(solid, 8));
        let bytes = bytes.ok_or_else(|| invalid("bad reference in a building"))?;
        let surfaces = numbers(bytes).into_iter().map(|i| {
            let surface: io::Result<&[u8; 20]> = at(form.surfaces, i);
            surface.map(|surface| short(surface, 6))
        });
        surfaces.collect::<io::Result<_>>()
    });
    Ok(Walls {
        bounds: form.bounds,
        nodes: nodes.collect::<io::Result<_>>()?,
        solid: solid.collect::<io::Result<_>>()?,
        planes: (form.planes.iter())
            .map(|plane| super::floats(plane))
            .collect::<io::Result<_>>()?,
    })
}
/// Numbers packed as one bit each. A 0 and a count stand for that many bytes
/// without any.
fn numbers(bytes: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut first = 0;
    let mut bytes = bytes.iter();
    while let Some(byte) = bytes.next() {
        if *byte == 0 {
            first += usize::from(bytes.next().copied().unwrap_or_default()) * 8;
            continue;
        }
        let bits = (0..8).filter(|i| byte & 0x80 >> i != 0);
        found.extend(bits.map(|i| first + i));
        first += 8;
    }
    found
}

/// Where the light of one surface is. No two surfaces share theirs.
struct Chart {
    start: Option<usize>,
    size: [usize; 2],
    /// Sixteenths of a dot.
    shift: [u8; 2],
}
struct Light<'a> {
    charts: Vec<Chart>,
    bits: &'a [u8],
    /// Packed as a tree. Below zero is the number of a colour.
    nodes: &'a [[u8; 8]],
    colors: &'a [[u8; 4]],
    /// For the light of a mission: which surface each chart is for, by the
    /// start of that surface's own chart.
    replaces: Vec<usize>,
}
impl<'a> Light<'a> {
    fn read(bytes: &'a [u8]) -> io::Result<Self> {
        let mission = stored(bytes, "ITRMissionLighting");
        let is_part = mission.is_ok();
        let (version, body, _) = mission.or_else(|_| stored(bytes, "ITRLighting"))?;
        if version != 7 {
            return Err(invalid("unsupported light of a building"));
        }
        let mut r = Reader(body);
        r.int()?;
        r.int()?;
        let [_, states, data, lamps] = [r.size()?, r.size()?, r.size()?, r.size()?];
        let (surfaces, size) = (r.size()?, r.size()?);
        r.records::<16>(states)?;
        r.records::<24>(lamps)?;
        r.records::<8>(data)?;
        let charts = r.records::<12>(surfaces)?.iter().map(|chart| Chart {
            start: Some(word(chart, 0))
                .filter(|start| *start != u32::MAX as usize)
                .map(|start| start & 0xff_ffff),
            size: [chart[8].into(), chart[9].into()],
            shift: [chart[10], chart[11]],
        });
        let charts = charts.collect();
        let bits = r.take(size)?;
        let names = r.size()?;
        r.take(names + 1)?;
        let (nodes, colors) = (r.size()?, r.size()?);
        let (nodes, colors) = (r.records(nodes)?, r.records(colors)?);
        let mut replaces = Vec::new();
        if is_part {
            if r.size()? != surfaces {
                return Err(invalid("bad light of a mission"));
            }
            let (pairs, _) = lzh::unpack(r.0, surfaces * 8)?;
            replaces.extend(pairs.as_chunks::<8>().0.iter().map(|pair| word(pair, 0)));
        }
        Ok(Self {
            charts,
            bits,
            nodes,
            colors,
            replaces,
        })
    }
    fn unpack(&self, chart: &Chart) -> io::Result<Vec<[u8; 4]>> {
        let count = chart.size[0] * chart.size[1];
        let Some(start) = chart.start else {
            return Ok(vec![[0, 0, 0, 255]; count]);
        };
        let bytes = self.bits.get(start..).unwrap_or_default().iter();
        let mut bits = bytes.flat_map(|byte| (0..8).map(move |i| byte >> i & 1));
        let mut dots = Vec::with_capacity(count);
        for _ in 0..count {
            let mut node = 0i32;
            loop {
                let bit = bits.next();
                let bit = bit.ok_or_else(|| invalid("the light of a building ends too early"))?;
                let pair = at(self.nodes, node as usize)?;
                node = word(pair, if bit == 1 { 0 } else { 4 }) as u32 as i32;
                if node < 0 {
                    break;
                }
            }
            let color = at(self.colors, (-(node + 1)) as usize)?;
            let [r, g, b] = crate::first::ground::light_color([color[0], color[1]]);
            dots.push([r, g, b, 255]);
        }
        Ok(dots)
    }
}

/// Puts small pictures next to each other into larger ones.
#[derive(Default)]
struct Sheets {
    pixels: Vec<Vec<u8>>,
    /// The next free place in the row, and how high the row is.
    next: [usize; 2],
    row: usize,
}
impl Sheets {
    /// The sheet and the place on it.
    fn add(&mut self, dots: &[[u8; 4]], [width, height]: [usize; 2]) -> (usize, [usize; 2]) {
        const EDGE: usize = LIGHT_EDGE as usize;
        if self.next[0] + width > EDGE {
            self.next = [0, self.next[1] + self.row];
            self.row = 0;
        }
        if self.pixels.is_empty() || self.next[1] + height > EDGE {
            self.pixels.push(vec![0; EDGE * EDGE * 4]);
            self.next = [0; 2];
            self.row = 0;
        }
        let place = self.next;
        let sheet = self.pixels.len() - 1;
        for (y, row) in dots.chunks_exact(width.max(1)).enumerate() {
            let start = ((place[1] + y) * EDGE + place[0]) * 4;
            self.pixels[sheet][start..start + width * 4].copy_from_slice(row.as_flattened());
        }
        self.next[0] += width;
        self.row = self.row.max(height);
        (sheet, place)
    }
}

/// `changed` is the light of a mission, where it has its own. `size` finds out
/// how large a picture is.
pub(crate) fn looks(
    form: &[u8],
    light: &[u8],
    changed: Option<&[u8]>,
    list: &[u8],
    mut size: impl FnMut(&str) -> Option<[u32; 2]>,
) -> io::Result<Looks> {
    let form = Form::read(form)?;
    let light = Light::read(light)?;
    let (list, _) = materials::read(list)?;
    if light.charts.len() != form.surfaces.len() {
        return Err(invalid("the light belongs to another building"));
    }
    let changed = changed.map(Light::read).transpose()?;
    let changes: HashMap<_, _> = changed
        .iter()
        .flat_map(|light| {
            let charts = light.replaces.iter().zip(&light.charts);
            charts.map(move |(start, chart)| (*start, (light, chart)))
        })
        .collect();
    let mut sheets = Sheets::default();
    let mut groups = BTreeMap::<(&str, usize), Vec<Vertex>>::new();
    for (surface, chart) in form.surfaces.iter().zip(&light.charts) {
        // Without a picture it only stops things.
        let material = list.get(usize::from(surface[1]));
        let Some(material) = material.filter(|material| !material.name.is_empty()) else {
            continue;
        };
        let change = chart.start.and_then(|start| changes.get(&start));
        let (light, chart) = change.copied().unwrap_or((&light, chart));
        let (sheet, place) = sheets.add(&light.unpack(chart)?, chart.size);
        let [width, height] = size(&material.name).unwrap_or([1; 2]);
        let halved = [width, height].map(|n| (n >> form.halved).max(1) as f32);
        let first = word(surface, 8);
        let corners = form.corners.get(first..first + usize::from(surface[16]));
        let corners = corners.ok_or_else(|| invalid("bad reference in a building"))?;
        let corners = corners
            .iter()
            .map(|corner| {
                let position = super::floats(at(form.points, short(corner, 0))?)?;
                let part: [f32; 2] = super::floats(at(form.places, short(corner, 2))?)?;
                let along = |i: usize| part[i] * (f32::from(surface[2 + i]) + 1.);
                let dot = |i: usize| {
                    let full = along(i) * (1 << form.halved) as f32;
                    // The middle of a dot, so that its neighbours stay out.
                    let last = chart.size[i].saturating_sub(1) as f32;
                    let dot = ((full + f32::from(chart.shift[i])) / 16.).clamp(0., last);
                    (place[i] as f32 + dot + 0.5) / LIGHT_EDGE as f32
                };
                Ok(Vertex {
                    position,
                    normal: [0.; 3],
                    uv: [0, 1].map(|i| (along(i) + f32::from(surface[4 + i])) / halved[i]),
                    light: [dot(0), dot(1)],
                    color: [255; 4],
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        let group = groups.entry((&material.name, sheet)).or_default();
        for i in 2..corners.len() {
            group.extend([corners[0], corners[i - 1], corners[i]]);
        }
    }
    let (mut vertices, mut pieces) = (Vec::new(), Vec::new());
    for ((texture, light), group) in groups {
        pieces.push(Piece {
            first: vertices.len() as u32,
            count: group.len() as u32,
            texture: texture.to_owned(),
            light,
            alarm: light,
        });
        vertices.extend(group);
    }
    Ok(Looks {
        vertices,
        pieces,
        lights: sheets.pixels,
        bounds: form.bounds,
    })
}
