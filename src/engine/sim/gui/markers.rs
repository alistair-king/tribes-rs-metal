//! Marks over players, flags and waypoints, and the name and health of what
//! the player looks at. Datablocks say which picture stands for what.
use super::{
    super::{connection::CLIENT, Sim},
    look::Color,
    paint::{Area, Painter},
    Rect,
};
use crate::engine::{
    matrix::Vector,
    vm::{Objects, Vm},
};

/// What one bit of a target's render mask shows.
struct Style {
    centered: bool,
    /// In the colour of the team.
    tinted: bool,
    /// Even if no sensor sees the target.
    always: bool,
    distance: bool,
    name: bool,
}
const STYLES: usize = 8;
/// Marks far away are fainter.
struct Fade {
    reach: f32,
    least: f32,
}
impl Fade {
    fn at(&self, distance: f32) -> f32 {
        (1. - distance / self.reach.max(1.)).max(self.least)
    }
}

fn distance(a: Vector, b: Vector) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

impl Vm<Sim> {
    fn style(&self, data: u32, i: usize) -> Style {
        let on = |name: &str| {
            let name = format!("hudrender{name}");
            &*self.host.text_at(data, &name, &i.to_string()) == "1"
        };
        Style {
            centered: on("center"),
            tinted: on("modulated"),
            always: on("always"),
            distance: on("distance"),
            name: on("name"),
        }
    }
    /// A name such as `Main Generator`.
    fn target_name(&self, id: u32) -> String {
        let words = self.host.targets.words(id);
        let words = words.map(|tag| self.tagged(&tag));
        words.join(" ").trim().into()
    }
    /// The nearest thing with a name in the middle of the view.
    fn looked_at(&mut self, p: &Painter, area: &Area, viewer: u32) -> Option<u32> {
        let reach = self.field_number(area.id, "acquireScreenRadius");
        let middle = center(area.rect);
        let own = [
            viewer,
            self.host.mount(viewer).map_or(viewer, |(host, _)| host),
        ];
        let eye = self.eye(viewer).position;
        let shapes = self.host.targets.listed(viewer);
        let shapes = shapes.into_iter().filter(|(id, visible, ..)| {
            let marker = self.host.is_a(*id, "MissionMarker");
            *visible && !own.contains(id) && !marker && !self.host.is_hidden(*id)
        });
        let mut near: Vec<_> = shapes
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|(id, ..)| {
                let [low, high] = self.world_box(id);
                let at = std::array::from_fn(|i| (low[i] + high[i]) / 2.);
                let [x, y] = p.project(at)?;
                let away = (x - middle[0] as f32).hypot(y - middle[1] as f32);
                // Something large counts from its edge.
                let radius = distance(low, high) / 2.;
                let away = away - radius / distance(eye, at).max(0.1) * p.focal();
                (away < reach).then_some((id, at, away))
            })
            .collect();
        near.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mask = self.types(&["Terrain", "Interior", "StaticShape", "ForceField"]);
        near.into_iter()
            .map(|(id, at, _)| (id, at))
            .find_map(|(id, at)| {
                let exempt = [own[0], own[1], id];
                self.cast(eye, at, mask, &exempt).is_none().then_some(id)
            })
    }
}
fn center(rect: Rect) -> [i32; 2] {
    std::array::from_fn(|i| rect.at[i] + rect.size[i] / 2)
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let control = vm.host.find(CLIENT).and_then(|id| vm.host.control(id));
    let (Some(control), Some(font)) = (control, area.look.font.clone()) else {
        return;
    };
    let alpha = super::hud::opacity(vm, area.id);
    let eye = {
        let viewer = vm.host.viewpoint(control);
        vm.eye(viewer).position
    };
    let fade = Fade {
        reach: vm.field_number(area.id, "markerScaleDistance"),
        least: vm.field_number(area.id, "minMarkerScale"),
    };
    let [edge] = vm.host.ints(area.id, "markerTextEdgeOffset");
    let above = vm.field_number(area.id, "playerEyeZOffset");
    for (id, visible, friendly, mask) in vm.host.targets.listed(control) {
        let data = vm.host.reference(id, "dataBlock");
        let Some(data) = data.filter(|_| id != control && !vm.host.is_hidden(id)) else {
            continue;
        };
        for i in (0..STYLES).filter(|i| mask & 1 << i != 0) {
            let side = if friendly { "friendly" } else { "enemy" };
            let field = format!("hudimagename{side}");
            let name = vm.host.text_at(data, &field, &i.to_string());
            let style = vm.style(data, i);
            if !(visible || style.always) {
                continue;
            }
            let Some(image) = vm.image(&name) else {
                continue;
            };
            let [low, high] = vm.world_box(id);
            let mut at = p.shown(vm, id, low, high);
            let far = distance(eye, at);
            if !style.centered {
                let middle = (low[2] + high[2]) / 2.;
                at[2] += vm.eye(id).position[2] - middle + above;
            }
            let Some(at) = p.project(at) else { continue };
            let mut color: Color = match style.tinted {
                true => vm.host.targets.color(control, id),
                false => [255; 4],
            };
            color[3] = (f32::from(alpha) * fade.at(far)) as u8;
            // Marks that always show wait at the edge of the view.
            let size = image.size;
            let [x, y] = std::array::from_fn(|i| {
                let (start, end) = (area.rect.at[i], area.rect.end()[i] - size[i]);
                let place = at[i] as i32 - size[i] / 2;
                if style.always {
                    place.min(end).max(start)
                } else {
                    place
                }
            });
            p.image(&image, [x, y], color);
            let text = [255, 255, 255, color[3]];
            let mut line = |words: &str, y| {
                let wide = font.width(words);
                let (start, end) = (area.rect.at[0] + edge, area.rect.end()[0] - edge);
                let x = (x + (size[0] - wide) / 2).min(end - wide).max(start);
                p.text(&font, [x, y], words, text, &[]);
            };
            if style.name {
                line(&vm.target_name(id), y + size[1]);
            }
            if style.distance {
                line(&format!("{far:.1}"), y - font.height);
            }
        }
    }
    if let Some(id) = vm.looked_at(p, area, control) {
        let [x, y] = center(area.rect);
        let [dx, dy] = vm.host.ints::<2>(area.id, "infoOffset");
        let at = [x + dx, y + dy];
        let name = vm.target_name(id);
        p.text(&font, at, &name, [255, 255, 255, alpha], &area.look.colors);
        let most = vm.host.data_number(id, "maxDamage");
        if most > 0. && vm.host.shapes.contains_key(&id) {
            let left = 1. - vm.host.shape(id).damage / most;
            let [width, height] = vm.host.ints(area.id, "damageRectSize");
            let frame = Rect::new(at[0], at[1] + font.height + 2, width, height);
            let mut bar = frame.inset(1);
            bar.size[0] = (bar.size[0] as f32 * left.clamp(0., 1.)) as i32;
            let [r, g, b, _] = vm.host.targets.color(control, id);
            p.fill(bar, [r, g, b, alpha]);
            let [r, g, b, _] = vm.color(area.id, "damageFrameColor");
            p.outline(frame, [r, g, b, alpha]);
        }
    }
}
