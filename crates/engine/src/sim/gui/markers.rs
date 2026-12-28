//! Marks over players, flags and waypoints, and the name and health of what
//! the player looks at. Datablocks say which picture stands for what.
use super::{
    super::{
        goals::Kind,
        lock,
        methods::{truth, Row},
        targets::LISTED,
        Sim,
    },
    art::Font,
    art::Image,
    look::Color,
    paint::{Area, Painter},
    Rect,
};
use crate::{
    matrix::Vector,
    vm::{number::to_int, Objects, Vm},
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
/// What hides most marks behind it.
const SOLID: [&str; 8] = [
    "Environment",
    "Terrain",
    "Interior",
    "Water",
    "StaticShape",
    "Player",
    "Item",
    "Vehicle",
];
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

/// Marks that players can switch off, in the order of their pictures. The one
/// without a name is for beacons.
pub(super) const KINDS: [&str; 6] = [
    "MissionWaypoint",
    "PotentialTask",
    "AssignedTask",
    "ClientWaypoint",
    "",
    "Target",
];
const WAYPOINT: usize = 0;
const TARGET: usize = 5;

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
    /// A name such as `Main Generator`. Words that begin with an underscore
    /// are for scripts only.
    fn target_name(&self, id: u32) -> String {
        if self.host.is_a(id, "BeaconObject") {
            let name = &self.host.screen.beacons[lock::beacon_kind(&self.host, id)];
            return (**name).into();
        }
        let words = self.host.targets.words(id);
        let words = words.map(|tag| self.tagged(&tag));
        let shown = words.iter().filter(|word| !word.starts_with('_'));
        let shown: Vec<_> = shown.map(|word| &**word).collect();
        shown.join(" ").trim().into()
    }
    /// The dead and the cloaked carry no marks and don't tell their names.
    pub(in crate::sim) fn can_be_marked(&self, id: u32) -> bool {
        let hidden = |id| self.host.shapes.get(&id).is_some_and(|s| s.cloaked);
        let player = self.host.is_a(id, "Player");
        !self.host.is_hidden(id) && !(player && (!self.host.is_alive(id) || hidden(id)))
    }
    /// Whether nothing is between a place and something else, and it isn't too
    /// far away.
    pub(in crate::sim) fn in_sight(&mut self, eye: Vector, viewer: u32, id: u32) -> bool {
        let at = if self.host.is_a(id, "Player") {
            self.eye(id).position
        } else {
            let [low, high] = self.world_box(id);
            std::array::from_fn(|i| (low[i] + high[i]) / 2.)
        };
        let sky = self.first_of("Sky");
        let reach = sky.map(|sky| self.host.number(sky, "visibleDistance"));
        if reach.is_some_and(|reach| distance(eye, at) > reach) {
            return false;
        }
        let mounts = [viewer, id].map(|id| self.host.mount(id).map_or(id, |(host, _)| host));
        let mask = self.types(&SOLID);
        let exempt = [viewer, id, mounts[0], mounts[1]];
        self.cast(eye, at, mask, &exempt).is_none()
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
            *visible && !own.contains(id) && !marker && self.can_be_marked(*id)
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
/// What draws all marks of one picture.
struct Marks<'a> {
    area: &'a Area,
    font: &'a Font,
    eye: Vector,
    fade: Fade,
    alpha: u8,
    /// Room between text and the edge of the view.
    margin: i32,
}
impl Marks<'_> {
    /// Whether a mark over a place could be in view.
    fn is_near_view(&self, p: &Painter, at: Vector) -> bool {
        let Rect { at: low, size } = self.area.rect;
        let is_near = |i: usize, n: f32| {
            let beside = n - low[i] as f32;
            (-(size[i] as f32)..2. * size[i] as f32).contains(&beside)
        };
        let place = p.project(at);
        place.is_some_and(|[x, y]| is_near(0, x) && is_near(1, y))
    }
    /// A picture with a line above and one below. Unless `edge` is set it has
    /// to be in view.
    fn draw(
        &self,
        p: &mut Painter,
        image: &Image,
        at: Vector,
        color: Color,
        [above, below]: [&str; 2],
        edge: bool,
    ) {
        let place = if edge {
            Some(p.project_inside(at, self.area.rect))
        } else {
            p.project(at)
        };
        let Some(place) = place else { return };
        let alpha = f32::from(self.alpha) * self.fade.at(distance(self.eye, at));
        let color = [color[0], color[1], color[2], alpha as u8];
        let rect = self.area.rect;
        let size = image.size;
        let [x, y] = std::array::from_fn(|i| {
            let place = place[i] as i32 - size[i] / 2;
            match edge {
                true => place.min(rect.end()[i] - size[i]).max(rect.at[i]),
                false => place,
            }
        });
        p.image(image, [x, y], color);
        for (words, y) in [(above, y - self.font.height), (below, y + size[1])] {
            let wide = self.font.width(words);
            let (start, end) = (rect.at[0] + self.margin, rect.end()[0] - self.margin);
            let x = (x + (size[0] - wide) / 2).min(end - wide).max(start);
            p.text(self.font, [x, y], words, [255, 255, 255, color[3]], &[]);
        }
    }
    /// Waypoints of the mission, and what the player's own list has.
    fn goals(&self, p: &mut Painter, vm: &mut Vm<Sim>, team: u32) {
        let mut marks = Vec::new();
        let waypoints = vm.host.space.placed.iter().copied();
        let waypoints = waypoints.filter(|id| vm.host.is_a(*id, "WayPoint"));
        for id in waypoints.filter(|id| !vm.host.is_hidden(*id)) {
            let side = to_int(&vm.host.text(id, "team"));
            let color = vm.host.targets.group_color(team, side);
            let name = vm.host.text(id, "name");
            marks.push((WAYPOINT, vm.host.position(id), color, name));
        }
        let plain = vm.color(self.area.id, "defaultMarkerColor");
        for (_, goal) in vm.host.shown_goals() {
            let kind = match goal.kind {
                Kind::Potential => 1,
                Kind::Assigned => 2,
                Kind::Waypoint | Kind::Unused => 3,
            };
            let color = match vm.host.targets.object(goal.target) {
                Some(_) => {
                    let side = vm.host.targets.team(goal.target);
                    vm.host.targets.group_color(team, side)
                }
                None => plain,
            };
            marks.push((kind, goal.position, color, goal.text));
        }
        for (kind, at, color, words) in marks {
            if vm.host.screen.hidden_marks[kind] {
                continue;
            }
            let name = vm
                .host
                .text_at(self.area.id, "markerimagenames", &kind.to_string());
            if let Some(image) = vm.image(&name) {
                let far = format!("{:.1}", distance(self.eye, at));
                self.draw(p, &image, at, color, [&far, &words], true);
            }
        }
    }
}
fn center(rect: Rect) -> [i32; 2] {
    std::array::from_fn(|i| rect.at[i] + rect.size[i] / 2)
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let control = vm.host.own_control();
    let (Some(control), Some(font)) = (control, area.look.font.clone()) else {
        return;
    };
    let alpha = super::hud::opacity(vm, area.id);
    let eye = {
        let viewer = vm.host.viewpoint(control);
        vm.eye(viewer).position
    };
    let [margin] = vm.host.ints(area.id, "markerTextEdgeOffset");
    let marks = Marks {
        area,
        font: &font,
        eye,
        alpha,
        margin,
        fade: Fade {
            reach: vm.field_number(area.id, "markerScaleDistance"),
            least: vm.field_number(area.id, "minMarkerScale"),
        },
    };
    // A camera has a team as well, but no target.
    let team = vm.own_team();
    marks.goals(p, vm, team);
    let above = vm.field_number(area.id, "playerEyeZOffset");
    let listed = match vm.host.screen.hidden_marks[TARGET] {
        true => Vec::new(),
        false => vm.host.targets.listed(control),
    };
    for (id, visible, friendly, mask) in listed {
        let data = vm.host.reference(id, "dataBlock");
        let Some(data) = data.filter(|_| id != control && vm.can_be_marked(id)) else {
            continue;
        };
        let [low, high] = vm.world_box(id);
        let at = p.shown(vm, id, low, high);
        let styles = (0..STYLES).filter(|i| mask & 1 << i != 0);
        let styles: Vec<_> = styles.map(|i| (i, vm.style(data, i))).collect();
        // One that always shows brings the others along.
        let always = mask & LISTED != 0 || styles.iter().any(|(_, style)| style.always);
        let seen = visible && marks.is_near_view(p, at);
        if styles.is_empty() || !always && !(seen && vm.in_sight(eye, control, id)) {
            continue;
        }
        for (i, style) in styles {
            let side = if friendly { "friendly" } else { "enemy" };
            let field = format!("hudimagename{side}");
            let name = vm.host.text_at(data, &field, &i.to_string());
            let Some(image) = vm.image(&name) else {
                continue;
            };
            let far = distance(eye, at);
            let mut at = at;
            if !style.centered {
                let middle = (low[2] + high[2]) / 2.;
                at[2] += vm.eye(id).position[2] - middle + above;
            }
            let color = match style.tinted {
                true => vm.host.targets.color(control, id),
                false => [255; 4],
            };
            let far = if style.distance {
                format!("{far:.1}")
            } else {
                String::new()
            };
            let name = if style.name {
                vm.target_name(id)
            } else {
                String::new()
            };
            // Marks that always show wait at the edge of the view.
            marks.draw(p, &image, at, color, [&far, &name], style.always);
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

fn kind(name: &str) -> Option<usize> {
    let mut kinds = KINDS.iter();
    kinds.position(|kind| !kind.is_empty() && kind.eq_ignore_ascii_case(name))
}
pub(super) const CALLS: &[Row] = &[
    ("HudNavDisplay", "setMarkerTypeVisible", |vm, a| {
        if let Some(kind) = kind(&a[1]) {
            vm.host.screen.hidden_marks[kind] = !truth(&a[2]);
        }
        ().into()
    }),
    ("HudNavDisplay", "isMarkerTypeVisible", |vm, a| {
        let kind = kind(&a[1]);
        kind.is_some_and(|kind| !vm.host.screen.hidden_marks[kind])
            .into()
    }),
    ("HudNavDisplay", "keepClientTargetAlive", |vm, a| {
        if let Some(before) = vm.host.screen.kept_goal.take() {
            vm.host.hold_goal(before, false);
        }
        if let Some(goal) = vm.host.find(&a[1]) {
            vm.host.screen.kept_goal = Some(goal);
            vm.host.hold_goal(goal, true);
        }
        ().into()
    }),
];
