//! Icons on the command map. Datablocks and the map's own settings say which
//! pictures they have.
use super::{
    super::{goals::Kind, Sim},
    art::Image,
    look::Color,
    map::Sight,
    paint::{Area, Painter, WHITE},
    Rect,
};
use crate::engine::{
    matrix::{self, Vector},
    vm::Vm,
};
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Icon {
    /// Of the target, or of the goal.
    pub number: u32,
    /// The object or the goal itself.
    pub object: u32,
    /// Type as the number of a tag.
    pub kind: Rc<str>,
    name: Rc<str>,
    color: Color,
    pub player: bool,
    pub at: Vector,
    /// The middle on the screen, and the size there.
    pub place: [f32; 2],
    pub size: [i32; 2],
    /// Of its picture.
    scale: f32,
    /// How much of its text shows from this far.
    fade: f32,
    /// The pictures come from here.
    data: u32,
    /// Its category is open.
    open: bool,
}
impl Icon {
    pub fn rect(&self) -> Rect {
        around(self.place, self.size)
    }
}
fn around(middle: [f32; 2], size: [i32; 2]) -> Rect {
    Rect {
        at: std::array::from_fn(|i| middle[i] as i32 - size[i] / 2),
        size,
    }
}
/// One picture of an icon, and whether it takes the colour of the team.
type Look = (Rc<Image>, bool);

impl Vm<Sim> {
    pub(super) fn list_icons(&mut self, id: u32, sight: Sight) -> Vec<Icon> {
        let team = self.own_team();
        let mut icons = Vec::new();
        for target in self.host.targets.titled(team) {
            let Some(object) = target.object else {
                continue;
            };
            let data = self.host.reference(object, "dataBlock");
            let data = data.and_then(|data| self.host.reference(data, "cmdIcon"));
            let Some(data) = data.filter(|_| !self.host.is_hidden(object)) else {
                continue;
            };
            let name = target.name.clone();
            icons.push(Icon {
                number: target.number,
                object,
                name: self.tagged(&name),
                kind: target.kind,
                color: self.host.targets.group_color(team, target.group),
                player: self.host.is_a(object, "Player"),
                at: self.host.position(object),
                data,
                ..Icon::none()
            });
        }
        for (object, goal) in self.host.shown_goals() {
            let field = match goal.kind {
                Kind::Assigned => "assignedTaskIconName",
                Kind::Potential => "potentialTaskIconName",
                Kind::Waypoint | Kind::Unused => "waypointIconName",
            };
            let data = self.host.text(id, field);
            let data = crate::engine::vm::Objects::find(&self.host, &data);
            let (Some(data), Some(number)) = (data, goal.number()) else {
                continue;
            };
            icons.push(Icon {
                number,
                object,
                kind: self.goal_type(&goal),
                name: goal.text,
                at: goal.position,
                data,
                ..Icon::none()
            });
        }
        let number = |vm: &Self, name| vm.field_number(id, name);
        let [least, most] = ["minIconSize", "maxIconSize"].map(|name| number(self, name));
        let [near, far] = ["minDistanceScale", "maxDistanceScale"].map(|name| number(self, name));
        let length = number(self, "iconProjLen");
        for icon in &mut icons {
            icon.open = self.map(id).shows(&icon.kind);
            icon.place = sight.place(icon.at);
            let wide = length * sight.scale(icon.at[2]);
            let size = match self.icon_look(icon.data, "baseImage") {
                Some((image, _)) => image.size,
                None => [32; 2],
            };
            icon.scale = wide.clamp(least, most.max(least)) / size[0].max(size[1]) as f32;
            icon.size = size.map(|n| (n as f32 * icon.scale) as i32);
            let part = wide / sight.width();
            icon.fade = ((part - near) / (far - near).max(1e-4)).clamp(0., 1.);
        }
        icons
    }
    /// `static NAME overlay modulate` or `animation NAME overlay modulate KIND
    /// DELAY`, where the name of an animation is a list of pictures.
    fn icon_look(&mut self, data: u32, field: &str) -> Option<Look> {
        let text = self.host.text(data, field);
        let words: Vec<_> = text.split_ascii_whitespace().collect();
        let (kind, name) = (*words.first()?, *words.get(1)?);
        let tinted = words.get(3).is_some_and(|word| super::truth(word));
        let image = if kind.eq_ignore_ascii_case("animation") {
            let frames = self.film(name);
            let delay = words.get(5).and_then(|n| n.parse().ok()).unwrap_or(100);
            let step = (self.host.screen.clock / u32::max(delay, 1)) as usize;
            let count = frames.len().max(1);
            let i = match words.get(4) {
                // There and back again.
                Some(way) if way.eq_ignore_ascii_case("flipflop") && count > 1 => {
                    let i = step % (2 * count - 2);
                    i.min(2 * count - 2 - i)
                }
                Some(way) if way.eq_ignore_ascii_case("oneshot") => step.min(count - 1),
                _ => step % count,
            };
            frames.get(i)?.clone()
        } else {
            format!("commander/icons/{name}").into()
        };
        Some((self.image(&image)?, tinted))
    }
    fn film(&mut self, name: &str) -> Rc<[Rc<str>]> {
        if let Some(film) = self.host.screen.films.get(name) {
            return film.clone();
        }
        let path = format!("textures/commander/icons/{name}.dml");
        let bytes = self.files.read(&path).unwrap_or_else(|e| {
            self.unusable(&path, e);
            Vec::new()
        });
        let text = String::from_utf8_lossy(&bytes);
        let names = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let film: Rc<[Rc<str>]> = names.map(Rc::from).collect();
        self.host.screen.films.insert(name.into(), film.clone());
        film
    }
    /// How far the sensor of an object reaches, and its colour.
    pub(super) fn sensor_of(&mut self, icon: &Icon) -> Option<(f32, Color)> {
        let sensor = self.host.targets.sensor(icon.number as usize)?;
        let sensor = crate::engine::vm::Objects::find(&self.host, &sensor)?;
        let radius = self.host.number(sensor, "detectRadius");
        (radius > 0.).then(|| (radius, self.color(sensor, "sensorColor")))
    }
}
impl Icon {
    fn none() -> Self {
        Self {
            number: 0,
            object: 0,
            kind: "".into(),
            name: "".into(),
            color: WHITE,
            player: false,
            at: [0.; 3],
            place: [0.; 2],
            size: [0; 2],
            scale: 1.,
            fade: 0.,
            data: 0,
            open: false,
        }
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area, icons: &[Icon]) {
    let id = area.id;
    let [chosen, pointed] =
        ["selectedObjectColor", "hilightedObjectColor"].map(|name| vm.color(id, name));
    let text = vm.host.is_on(id, "renderText");
    let [below] = vm.host.ints(id, "textOffset");
    let edge = vm.host.is_on(id, "enableEdgeMarkers");
    let [length, angle, offset] = ["playerMarkerLen", "playerMarkerAngle", "playerMarkerOffset"]
        .map(|name| vm.field_number(id, name));
    for icon in icons {
        let map = vm.map(id);
        let selected = map.selected.contains(&icon.number);
        let over = map.over == Some(icon.number);
        if !(icon.open || selected || over) {
            continue;
        }
        if icon.rect().within(area.rect).is_empty() {
            if edge && (selected || over) {
                let color = if selected { chosen } else { pointed };
                arrow(p, vm, area, icon, color);
            }
            continue;
        }
        let show = |p: &mut Painter, vm: &mut Vm<Sim>, field, color| {
            if let Some((image, tinted)) = vm.icon_look(icon.data, field) {
                let size = image.size.map(|n| (n as f32 * icon.scale) as i32);
                let color = if tinted { color } else { WHITE };
                p.stretch(&image, around(icon.place, size), color);
            }
        };
        show(p, vm, "baseImage", icon.color);
        if selected {
            show(p, vm, "selectImage", chosen);
        }
        if over {
            show(p, vm, "hilightImage", pointed);
        }
        if icon.player {
            // A small triangle shows where the player looks.
            let turn = vm.host.transform(icon.object).rotation;
            let [x, y, _] = matrix::apply(turn, [0., 1., 0.]);
            let far = x.hypot(y).max(1e-3);
            let ahead = [x / far, -y / far];
            let side = [-ahead[1], ahead[0]];
            let start = icon.size[0].max(icon.size[1]) as f32 / 2. + offset * icon.scale;
            let (long, half) = (
                length * icon.scale,
                angle.to_radians().tan() * length * icon.scale,
            );
            let at = |along: f32, out: f32| {
                std::array::from_fn(|i| icon.place[i] + ahead[i] * along + side[i] * out)
            };
            let corners = [at(start, half), at(start, -half)];
            p.fan(at(start + long, 0.), &corners, icon.color);
        }
        let strength = if selected || over { 1. } else { icon.fade };
        if text && strength > 0. && !icon.name.is_empty() {
            if let Some(font) = area.look.font.clone() {
                let [r, g, b, a] = area.look.colors[0];
                let color = [r, g, b, (f32::from(a) * strength) as u8];
                let rect = icon.rect();
                let x = icon.place[0] as i32 - font.width(&icon.name) / 2;
                let at = [x, rect.end()[1] + 1 + below];
                p.text(&font, at, &icon.name, color, &area.look.colors);
            }
        }
    }
}
/// Something outside of the view: an arrow at the edge points to it.
fn arrow(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area, icon: &Icon, color: Color) {
    let name = vm.host.text(area.id, "edgeMarkerTextureName");
    let Some(image) = vm.image(&name) else { return };
    let size = vm.field_number(area.id, "edgeMarkerSize");
    let half = area.rect.size.map(|n| n as f32 / 2.);
    let middle: [f32; 2] = std::array::from_fn(|i| area.rect.at[i] as f32 + half[i]);
    let way: [f32; 2] = std::array::from_fn(|i| icon.place[i] - middle[i]);
    let over = (way[0].abs() / half[0]).max(way[1].abs() / half[1]);
    let far = way[0].hypot(way[1]);
    if over <= 0. {
        return;
    }
    let ahead = way.map(|n| n / far);
    let side = [-ahead[1], ahead[0]];
    let corner = |u: f32, v: f32| {
        let at = |i: usize| {
            let edge = middle[i] + way[i] / over;
            edge + side[i] * (u - 0.5) * size - ahead[i] * v * size
        };
        ([at(0), at(1)], [u, v])
    };
    let [a, b] = [corner(0., 0.), corner(1., 0.)];
    let [c, d] = [corner(1., 1.), corner(0., 1.)];
    p.mesh(Some(&image), &[a, b, c, a, c, d], color);
}
