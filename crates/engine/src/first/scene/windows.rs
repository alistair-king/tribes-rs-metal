//! Smaller views inside of pages: the map of the commander, its camera, and
//! the shape of an item.
use super::*;
use crate::first::screen::{Scenery, Window};

/// Metres above and below the ground that the map reaches.
const HIGH: f32 = 5000.;
/// The width of what the model stands in, in metres.
/// Large shapes need so many times their radius.
const USUAL: f32 = 2.;
const LARGE: f32 = 2.5;
/// Half of what the camera of a model sees from side to side, a metre ahead.
const WIDE: f32 = 0.5;

impl Scene {
    /// Put the views between the draws that are below and above them.
    pub fn fill_windows(
        &mut self,
        vm: &mut Vm<World>,
        feed: &mut Feed,
        windows: Vec<Window>,
        aim: Option<Aim>,
    ) {
        let mut added = 0;
        for window in windows {
            let first = window.after + added;
            let above = feed.draws.split_off(first);
            match window.scenery {
                Scenery::Map(corners) => self.map(feed, window.area, corners),
                Scenery::Camera => {
                    if let Some(aim) = aim {
                        self.draw(feed, aim.eye, aim.wide, window.area);
                    }
                }
                Scenery::Model(model) => {
                    if let Some(thing) = self.thing(vm, feed, &model.file) {
                        self.model(feed, window.area, thing, model.turned, model.away);
                    }
                }
            }
            for draw in &mut feed.draws[first..] {
                draw.clip = window.clip;
            }
            feed.close_view(first);
            added = feed.draws.len() - window.after;
            feed.draws.extend(above);
        }
    }
    /// The ground and the buildings from straight above, all as large.
    fn map(&self, feed: &mut Feed, area: [f32; 4], [low, high]: [[f32; 2]; 2]) {
        let [x, y] = [0, 1].map(|i| (low[i] + high[i]) * 0.5);
        let [w, h] = [0, 1].map(|i| (high[i] - low[i]) * 0.5);
        feed.view = View {
            area,
            fog: [0., 0., 0., FAR],
            // From the west, the south and below, to the screen.
            camera: [
                [1. / w, 0., 0., 0.],
                [0., 1. / h, 0., 0.],
                [0., 0., -0.5 / HIGH, 0.],
                [-x / w, -y / h, 0.5, 1.],
            ],
            eye: [x, y, HIGH, 0.],
            ..self.view
        };
        feed.view.sun[3] = FAR;
        let shows = |at: Vector, radius: f32| {
            (0..2).all(|i| at[i] + radius >= low[i] && at[i] - radius <= high[i])
        };
        for corner in &self.copies {
            let tiles = self.ground.iter();
            let tiles = tiles.filter(|tile| shows(matrix::add(*corner, tile.center), tile.radius));
            let place = draw::place(
                Transform {
                    position: *corner,
                    rotation: matrix::IDENTITY,
                },
                [1.; 3],
            );
            feed.draws
                .extend(tiles.flat_map(|tile| &tile.parts).map(|part| Draw {
                    buffer: self.ground_buffer,
                    first: part.first,
                    count: part.count,
                    place,
                    ..part.look
                }));
        }
        let buildings = self.things.iter().filter(|it| it.thing.model.is_none());
        for Placed { at, thing, .. } in buildings {
            if !shows(at.point(thing.center), thing.radius) {
                continue;
            }
            let bodies = thing
                .details
                .iter()
                .take(1)
                .flat_map(|detail| &detail.bodies);
            for (buffer, parts) in bodies.filter_map(|body| body.frames.first()) {
                feed.draws.extend(parts.iter().map(|part| Draw {
                    buffer: *buffer,
                    first: part.first,
                    count: part.count,
                    place: draw::place(*at, [1.; 3]),
                    ..part.look
                }));
            }
        }
    }
    fn model(
        &self,
        feed: &mut Feed,
        area: [f32; 4],
        thing: Rc<Thing>,
        [up, around]: [f32; 2],
        away: f32,
    ) {
        let shown = (thing.radius * LARGE).max(USUAL);
        let far = (shown * 0.5 / WIDE + away).max(thing.radius * 0.5 + NEAR);
        let rotation = matrix::from_euler([up, 0., around]);
        let ahead = matrix::apply(rotation, [0., 1., 0.]);
        let eye = Transform {
            position: std::array::from_fn(|i| thing.center[i] - ahead[i] * far),
            rotation,
        };
        // The light comes from behind the camera.
        let [x, y, z] = matrix::apply(rotation, [0.33, 0.8, -0.5]);
        feed.view = View {
            area,
            fog: [0., 0., 0., FAR],
            sun: [x, y, z, 0.],
            sun_color: [0.7, 0.7, 0.7, 1.],
            ambient: [0.4, 0.4, 0.4, 1.],
            ..View::default()
        };
        let sight = Sight::aim(&mut feed.view, eye, WIDE, NEAR, FAR);
        let origin = Transform {
            position: [0.; 3],
            rotation: matrix::IDENTITY,
        };
        let pose = thing.still.clone();
        let (mut draws, mut see_through) = (Vec::new(), Vec::new());
        let placed = [Placed::new(origin, thing, pose)];
        self.show(&placed, &sight, &mut draws, &mut see_through);
        see_through.sort_by(|(a, _), (b, _)| b.total_cmp(a));
        feed.draws.extend(draws);
        feed.draws
            .extend(see_through.into_iter().map(|(_, draw)| draw));
    }
}
