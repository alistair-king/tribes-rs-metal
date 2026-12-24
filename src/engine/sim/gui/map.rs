//! The command map: a view from above with an icon for each target.
use super::{
    super::{
        connection::CLIENT,
        goals::{Goal, Kind},
        methods::{this, truth, Row},
        space::Hit,
        Sim,
    },
    icons::Icon,
    layout::print,
    paint::{Area, Painter, Scenery},
    Rect,
};
use crate::engine::{
    matrix::{self, Transform, Vector},
    vm::{number::to_int, Objects, Vm},
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    rc::Rc,
};

const WAYS: [&str; 6] = ["left", "right", "up", "down", "in", "out"];
const MODES: [&str; 3] = ["select", "move", "zoom"];
const SELECT: usize = 0;
const MOVE: usize = 1;
const ZOOM: usize = 2;
const IN: usize = 4;
const OUT: usize = 5;
/// Metres to the horizon from any place on the map.
const DEEP: f32 = 3000.;
/// Pixels that the pointer moves before a press becomes a drag.
const STILL: i32 = 3;

/// Names of what has no object, as tags. Scripts have the numbers.
pub(super) const TYPES: [(&str, &str); 4] = [
    ("CMD_LOCATIONTYPEID", "CMDMAP__LocationType"),
    ("CMD_WAYPOINTTYPEID", "CMDMAP__WayPointType"),
    ("CMD_POTENTIALTASKTYPEID", "CMDMAP__PotentialTaskType"),
    ("CMD_ASSIGNEDTASKTYPEID", "CMDMAP__AssignedTaskType"),
];

/// The part of the world that the map shows.
#[derive(Clone, Copy)]
struct Field {
    /// Left, bottom, right and top.
    edges: [f32; 4],
    low: f32,
    high: f32,
}
/// The camera looks straight down, with north at the top.
#[derive(Clone, Copy)]
pub(in super::super) struct Sight {
    eye: Vector,
    /// Half of what it sees from left to right, one metre below.
    pub wide: f32,
    rect: Rect,
}
impl Sight {
    pub(in super::super) fn eye(&self) -> Transform {
        Transform {
            position: self.eye,
            rotation: matrix::transpose([[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]]),
        }
    }
    /// Pixels for a metre at this height.
    pub fn scale(&self, z: f32) -> f32 {
        let below = (self.eye[2] - z).max(1.);
        self.rect.size[0] as f32 / 2. / (self.wide * below)
    }
    fn center(&self) -> [f32; 2] {
        std::array::from_fn(|i| self.rect.at[i] as f32 + self.rect.size[i] as f32 / 2.)
    }
    pub fn width(&self) -> f32 {
        self.rect.size[0].max(1) as f32
    }
    pub fn place(&self, at: Vector) -> [f32; 2] {
        let ([x, y], scale) = (self.center(), self.scale(at[2]));
        [
            x + (at[0] - self.eye[0]) * scale,
            y - (at[1] - self.eye[1]) * scale,
        ]
    }
    /// What a pixel shows at this height.
    fn point(&self, pixel: [f32; 2], z: f32) -> Vector {
        let ([x, y], scale) = (self.center(), self.scale(z));
        [
            self.eye[0] + (pixel[0] - x) / scale,
            self.eye[1] - (pixel[1] - y) / scale,
            z,
        ]
    }
}
struct Press {
    button: u32,
    from: [i32; 2],
    /// The place on the ground that was taken.
    ground: Vector,
    dragged: bool,
}
#[derive(Default)]
pub(in super::super) struct Map {
    mode: usize,
    center: [f32; 2],
    /// Above the ground. None to show everything.
    height: Option<f32>,
    field: Option<Field>,
    follow: Option<u32>,
    last: Option<u32>,
    pub selected: BTreeSet<u32>,
    pub over: Option<u32>,
    /// Types with icons, as numbers of tags.
    shown: HashSet<Rc<str>>,
    ways: [bool; 6],
    clock: u32,
    press: Option<Press>,
    sight: Option<Sight>,
    /// What was drawn last, lowest first.
    icons: Vec<Icon>,
    /// The ground that a sensor covers, and where the sensor was.
    rings: HashMap<u32, (Vector, Vec<Vector>)>,
}
impl Map {
    pub(in super::super) fn sight(&self) -> Option<Sight> {
        self.sight
    }
    pub fn shows(&self, kind: &str) -> bool {
        self.shown.contains(kind)
    }
}

impl Vm<Sim> {
    pub(super) fn map(&mut self, id: u32) -> &mut Map {
        self.host.screen.maps.entry(id).or_default()
    }
    /// The map that the tree beside it belongs to.
    pub(super) fn the_map(&self) -> Option<u32> {
        let id = self.host.find("CommanderMap")?;
        Some(id).filter(|id| self.host.is_a(*id, "GuiCommanderMap"))
    }
    /// The type of a goal as the number of a tag.
    pub(super) fn goal_type(&self, goal: &Goal) -> Rc<str> {
        let name = match goal.kind {
            Kind::Potential => TYPES[2].0,
            Kind::Assigned => TYPES[3].0,
            Kind::Waypoint | Kind::Unused => TYPES[1].0,
        };
        self.global(name)
    }
    pub(super) fn own_team(&self) -> u32 {
        let client = self.host.find(CLIENT);
        let link = client.and_then(|id| self.host.connections.get(&id));
        link.map_or(0, |link| link.sensor_group)
    }

    /// Look at the ground and the buildings again: the mission may be new.
    pub(super) fn wake_map(&mut self, id: u32) {
        let map = self.map(id);
        map.field = None;
        map.rings.clear();
        map.ways = Default::default();
        map.press = None;
    }
    fn field(&mut self, id: u32) -> Field {
        if let Some(field) = self.map(id).field {
            return field;
        }
        let mut areas = self.host.ids();
        let area = areas.find(|id| self.host.is_a(*id, "MissionArea"));
        drop(areas);
        let area = area.map_or([-1024., -1024., 2048., 2048.], |id| {
            self.host.floats::<4>(id, "area")
        });
        let [x, y, w, h] = area;
        let edges = [x, y, x + w, y + h];
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        if let Some(terrain) = self.host.terrain() {
            let heights = self.terrain_heights(terrain);
            let square = self.host.number(terrain, "squareSize").max(1.);
            let from = self.host.position(terrain);
            let range = |i: usize| {
                let at = |n: f32| ((n - from[i]) / square).round() as i32;
                at(edges[i])..=at(edges[i + 2])
            };
            for y in range(1) {
                for x in range(0) {
                    let [x, y] = [x, y].map(|n| n.rem_euclid(256) as usize);
                    let z = from[2] + heights[y * 256 + x];
                    (low, high) = (low.min(z), high.max(z));
                }
            }
        }
        if low > high {
            (low, high) = (0., 0.);
        }
        for building in self.host.space.placed.clone() {
            if self.host.is_a(building, "InteriorInstance") {
                high = high.max(self.world_box(building)[1][2]);
            }
        }
        let offset = self.field_number(id, "cameraOffset");
        let field = Field {
            edges,
            low: low + offset,
            high: high + offset,
        };
        self.map(id).field = Some(field);
        field
    }
    /// Move the camera on and find out where everything is.
    fn step_map(&mut self, id: u32, rect: Rect) -> Sight {
        let field = self.field(id);
        let offset = self.field_number(id, "cameraOffset").max(1.);
        let frame = self.field_number(id, "screenFrameSize");
        let [zoom, travel] =
            ["cameraZoomTime", "cameraMoveTime"].map(|name| self.field_number(id, name).max(100.));
        let clock = self.host.screen.clock;
        let [left, bottom, right, top] = field.edges;
        let map = self.map(id);
        let passed = clock
            .saturating_sub(std::mem::replace(&mut map.clock, clock))
            .min(250) as f32;

        let size = rect.size.map(|n| n.max(1) as f32);
        // The diagonal of the mission fits into that of the view.
        let across = (right - left).hypot(top - bottom) / 2.;
        let within = size[0].hypot(size[1]) / 2. * (1. - frame);
        let most = size[0] / 2. * across / within + field.high;
        if map.height.is_none() {
            map.center = [(left + right) / 2., (bottom + top) / 2.];
        }
        let mut height = map.height.unwrap_or(most);
        let on = |way: usize| f32::from(u8::from(map.ways[way]));
        let way = [on(1) - on(0), on(2) - on(3), on(OUT) - on(IN)];
        let speed = height - field.low + offset;
        height += way[2] * speed * 0.5 * passed / zoom;
        for i in 0..2 {
            map.center[i] += way[i] * speed * 2. * passed / travel;
        }
        if way[..2] != [0., 0.] {
            map.follow = None;
        }
        height = height.clamp(field.low, most.max(field.low));
        map.height = Some(height);

        let follow = map.follow;
        let place = follow.and_then(|number| self.numbered(number));
        let map = self.map(id);
        match place {
            Some([x, y, _]) => map.center = [x, y],
            None => map.follow = None,
        }
        let [x, y] = map.center;
        map.center = [x.clamp(left, right), y.clamp(bottom, top)];
        // Nothing may be above the camera, so close to the ground it sees less
        // instead of going lower.
        let part = (height - field.low + offset) / (field.high - field.low + offset);
        let sight = Sight {
            eye: [map.center[0], map.center[1], height.max(field.high)],
            wide: part.clamp(0.001, 1.),
            rect,
        };
        map.sight = Some(sight);
        sight
    }
    /// Where a target or a goal with this number is.
    fn numbered(&self, number: u32) -> Option<Vector> {
        if let Some(object) = self.host.targets.object(number as i32) {
            return Some(self.host.position(object));
        }
        let goals = self.host.shown_goals().into_iter();
        let mut goals = goals.filter(|(_, goal)| goal.number() == Some(number));
        goals.next().map(|(_, goal)| goal.position)
    }

    /// Select an icon or not, and tell the script.
    pub(super) fn select_icon(&mut self, id: u32, number: u32, select: bool) {
        let map = self.map(id);
        if select {
            map.last = Some(number);
            map.selected.insert(number);
        } else {
            map.selected.remove(&number);
            map.last = map.last.filter(|last| *last != number);
        }
        let goals = self.host.shown_goals().into_iter();
        let mut goals = goals.filter(|(_, goal)| goal.number() == Some(number));
        let [name, kind] = match goals.next() {
            Some((goal, one)) => {
                self.host.hold_goal(goal, select);
                ["-1".into(), self.goal_type(&one)]
            }
            None => self.host.targets.titles(number as usize),
        };
        let args = [
            number.to_string().into(),
            name,
            kind,
            if select { "1" } else { "0" }.into(),
        ];
        self.notify(id, "onSelect", &args);
    }
    pub(super) fn select_none(&mut self, id: u32) {
        for number in self.map(id).selected.clone() {
            self.select_icon(id, number, false);
        }
    }
    /// Follow what was selected last, or show everything.
    pub(super) fn follow_selected(&mut self, id: u32) {
        let map = self.map(id);
        map.follow = map.last.or_else(|| map.selected.first().copied());
        if map.follow.is_none() {
            map.height = None;
        }
    }
    /// The highest icon at a place on the screen.
    fn icon_at(&self, id: u32, [x, y]: [i32; 2]) -> Option<Icon> {
        let map = self.host.screen.maps.get(&id)?;
        let icons = map.icons.iter().filter(|icon| icon.rect().holds([x, y]));
        let away = |icon: &Icon| {
            let [ix, iy] = icon.place;
            (ix - x as f32).hypot(iy - y as f32)
        };
        icons.min_by(|a, b| away(a).total_cmp(&away(b))).cloned()
    }
    /// The ground, a building or water below a pixel.
    fn ground(&mut self, id: u32, at: [i32; 2]) -> Option<Hit> {
        let (sight, field) = (self.map(id).sight?, self.field(id));
        let pixel = at.map(|n| n as f32 + 0.5);
        let end = sight.point(pixel, field.low - 100.);
        let mask = self.types(&["Terrain", "Interior", "Water"]);
        self.cast(sight.eye, end, mask, &[])
    }

    pub(super) fn press_map(&mut self, id: u32, button: u32, many: bool) {
        let at = self.host.screen.mouse.at;
        let ground = self.ground(id, at).map_or([0.; 3], |hit| hit.point);
        let icon = self.icon_at(id, at);
        let map = self.map(id);
        map.press = Some(Press {
            button,
            from: at,
            ground,
            dragged: false,
        });
        let known = icon.is_some_and(|icon| map.selected.contains(&icon.number));
        match map.mode {
            SELECT if button == 0 && !known && !many => self.select_none(id),
            MOVE if button == 0 => map.follow = None,
            ZOOM => map.ways[if button == 0 { IN } else { OUT }] = true,
            _ => {}
        }
    }
    pub(super) fn drag_map(&mut self, id: u32) {
        let at = self.host.screen.mouse.at;
        let map = self.map(id);
        let (Some(press), Some(sight)) = (&mut map.press, map.sight) else {
            return;
        };
        let moved = (0..2).any(|i| (at[i] - press.from[i]).abs() > STILL);
        press.dragged |= moved && map.mode == SELECT && press.button == 0;
        if map.mode == MOVE && press.button == 0 {
            // What was taken stays below the pointer.
            let now = sight.point(at.map(|n| n as f32 + 0.5), press.ground[2]);
            for (i, center) in map.center.iter_mut().enumerate() {
                *center = sight.eye[i] + press.ground[i] - now[i];
            }
        }
    }
    pub(super) fn release_map(&mut self, id: u32, many: bool) {
        let at = self.host.screen.mouse.at;
        let map = self.map(id);
        map.ways[IN] = false;
        map.ways[OUT] = false;
        let Some(press) = map.press.take() else {
            return;
        };
        match (map.mode, press.button) {
            (SELECT, 0) if press.dragged => {
                let frame = between(press.from, at);
                let icons = map.icons.iter();
                let inside = icons.filter(|i| i.player && !i.rect().within(frame).is_empty());
                let numbers: Vec<_> = inside.map(|icon| icon.number).collect();
                for number in numbers {
                    self.select_icon(id, number, true);
                }
            }
            (SELECT, 0) => {
                if let Some(icon) = self.icon_at(id, at) {
                    let known = self.map(id).selected.contains(&icon.number);
                    self.select_icon(id, icon.number, !(known && many));
                }
            }
            (SELECT | MOVE, 1) => self.command_at(id, at),
            _ => {}
        }
    }
    /// Offer the commands for an icon or a place on the ground.
    fn command_at(&mut self, id: u32, at: [i32; 2]) {
        let icon = self.icon_at(id, at);
        if let Some(icon) = icon.clone().filter(|icon| icon.number >= 512) {
            return self.offer(id, icon.object, &icon.kind, ["-1".into(), "-1".into()], at);
        }
        let Some(hit) = self.ground(id, at) else {
            return;
        };
        self.command_target(id, icon.map(|icon| icon.number), hit.point, at);
    }
    /// Scripts get a new target for the command, about an object or a place.
    pub(super) fn command_target(
        &mut self,
        id: u32,
        number: Option<u32>,
        point: Vector,
        at: [i32; 2],
    ) {
        let target = number.map_or(-1, |number| number as i32);
        let Some(goal) = self.add_goal(Kind::Unused, target, point) else {
            return;
        };
        match number {
            Some(number) => {
                let [name, kind] = self.host.targets.titles(number as usize);
                let team = self.host.targets.team(target).to_string();
                self.offer(id, goal, &kind, [name, team.into()], at);
            }
            None => {
                let kind = self.global(TYPES[0].0);
                self.offer(id, goal, &kind, ["-1".into(), "-1".into()], at);
            }
        }
    }
    pub(super) fn offer(
        &mut self,
        id: u32,
        goal: u32,
        kind: &Rc<str>,
        [name, team]: [Rc<str>; 2],
        at: [i32; 2],
    ) {
        let goal = goal.to_string().into();
        let args = [goal, kind.clone(), name, team, print(at).into()];
        self.notify(id, "issueCommand", &args);
    }

    /// The ground that a sensor covers, as corners around it.
    fn ring(&mut self, id: u32, icon: &Icon, radius: f32) -> Vec<Vector> {
        let mut from = icon.at;
        from[2] += 1.;
        if let Some((at, ring)) = self.map(id).rings.get(&icon.number) {
            let moved: f32 = (0..3).map(|i| (at[i] - from[i]).powi(2)).sum();
            if moved < 8. {
                return ring.clone();
            }
        }
        let count = self.field_number(id, "sensorSphereDetailLevel").max(3.) as usize;
        let mask = self.types(&["Terrain", "Interior"]);
        let ring: Vec<_> = (0..count)
            .map(|i| {
                let (sin, cos) = (i as f32 / count as f32 * std::f32::consts::TAU).sin_cos();
                let to = [from[0] + cos * radius, from[1] + sin * radius, from[2]];
                let hit = self.cast(from, to, mask, &[icon.object]);
                hit.map_or(to, |hit| hit.point)
            })
            .collect();
        let rings = &mut self.map(id).rings;
        rings.insert(icon.number, (from, ring.clone()));
        ring
    }
}
fn between(a: [i32; 2], b: [i32; 2]) -> Rect {
    let at = std::array::from_fn(|i| a[i].min(b[i]));
    Rect {
        at,
        size: std::array::from_fn(|i| (a[i].max(b[i]) - at[i]).max(1)),
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (id, rect) = (area.id, area.rect);
    let sight = vm.step_map(id, rect);
    p.scenery(Scenery::Map(id), rect);
    if vm.host.is_on(id, "renderMissionArea") {
        borders(p, vm, id, sight);
    }
    let icons = vm.list_icons(id, sight);
    let over = vm.pointer_in(area).is_some();
    let over = if over {
        let at = vm.host.screen.mouse.at;
        vm.map(id).icons = icons.clone();
        vm.icon_at(id, at).map(|icon| icon.number)
    } else {
        vm.over_tree()
    };
    let map = vm.map(id);
    map.over = over;
    let known: HashSet<u32> = icons.iter().map(|icon| icon.number).collect();
    map.selected.retain(|number| known.contains(number));
    map.last = map.last.filter(|last| known.contains(last));
    // Selected icons are in front, and the one below the pointer first.
    let mut icons = icons;
    let selected = map.selected.clone();
    let height = |icon: &Icon| {
        let chosen = selected.contains(&icon.number);
        (Some(icon.number) == over, chosen, icon.player)
    };
    icons.sort_by_key(height);
    let all = vm.host.is_on(id, "renderSensors");
    for icon in &icons {
        if all || selected.contains(&icon.number) || over == Some(icon.number) {
            if let Some((radius, color)) = vm.sensor_of(icon) {
                let ring = vm.ring(id, icon, radius);
                let ring: Vec<_> = ring.into_iter().map(|at| sight.place(at)).collect();
                let [line, fill] = ["sensorSphereFrameAlpha", "sensorSphereFillAlpha"]
                    .map(|name| vm.field_number(id, name) as u8);
                let [r, g, b, _] = color;
                let around: Vec<_> = ring.iter().chain(ring.first()).copied().collect();
                p.fan(sight.place(icon.at), &around, [r, g, b, fill]);
                let next = ring.iter().cycle().skip(1);
                let lines: Vec<_> = ring.iter().zip(next).map(|(a, b)| [*a, *b]).collect();
                p.lines(&lines, [r, g, b, line]);
            }
        }
    }
    super::icons::paint(p, vm, area, &icons);
    let map = vm.map(id);
    map.icons = icons;
    if let Some(press) = map.press.as_ref().filter(|press| press.dragged) {
        let frame = between(press.from, vm.host.screen.mouse.at);
        p.outline(frame, vm.color(id, "mouseSelectRectColor"));
    }
}
/// Everything outside of the mission is dark, behind a fence.
fn borders(p: &mut Painter, vm: &mut Vm<Sim>, id: u32, sight: Sight) {
    let [fill, line] =
        ["missionAreaFillColor", "missionAreaFrameColor"].map(|name| vm.color(id, name));
    let field = vm.field(id);
    let [left, bottom, right, top] = field.edges;
    let high = field.high - vm.field_number(id, "cameraOffset");
    let ends = [
        [left - DEEP, bottom - DEEP, right + DEEP, bottom],
        [left - DEEP, top, right + DEEP, top + DEEP],
        [left - DEEP, bottom, left, top],
        [right, bottom, right + DEEP, top],
    ];
    for [x, y, w, h] in ends {
        let corners = [[x, y], [w, y], [w, h], [x, h]];
        let corners = corners.map(|[x, y]| sight.place([x, y, high]));
        p.fan(corners[0], &corners[1..], fill);
    }
    let corners = [[left, bottom], [right, bottom], [right, top], [left, top]];
    let mut lines = Vec::new();
    for (i, [x, y]) in corners.into_iter().enumerate() {
        let [nx, ny] = corners[(i + 1) % 4];
        for z in [0., high] {
            lines.push([sight.place([x, y, z]), sight.place([nx, ny, z])]);
        }
        lines.push([sight.place([x, y, 0.]), sight.place([x, y, high])]);
    }
    p.lines(&lines, line);
}

pub(super) const CALLS: &[Row] = &[
    ("GuiCommanderMap", "cameraMove", |vm, a| {
        let way = WAYS.iter().position(|way| way.eq_ignore_ascii_case(&a[1]));
        if let Some(way) = way {
            vm.map(this(a)).ways[way] = truth(&a[2]);
        }
        ().into()
    }),
    ("GuiCommanderMap", "setMouseMode", |vm, a| {
        let mode = MODES
            .iter()
            .position(|mode| mode.eq_ignore_ascii_case(&a[1]));
        let map = vm.map(this(a));
        map.mode = mode.unwrap_or(map.mode);
        map.press = None;
        map.ways = Default::default();
        ().into()
    }),
    ("GuiCommanderMap", "getMouseMode", |vm, a| {
        MODES[vm.map(this(a)).mode].into()
    }),
    ("GuiCommanderMap", "resetCamera", |vm, a| {
        let map = vm.map(this(a));
        (map.height, map.follow) = (None, None);
        ().into()
    }),
    ("GuiCommanderMap", "followLastSelected", |vm, a| {
        vm.follow_selected(this(a));
        ().into()
    }),
    ("GuiCommanderMap", "selectControlObject", |vm, a| {
        let control = vm.host.find(CLIENT).and_then(|id| vm.host.control(id));
        let target = control.and_then(|id| vm.host.targets.number(id));
        vm.select_none(this(a));
        if let Some(target) = target {
            vm.select_icon(this(a), target as u32, true);
        }
        ().into()
    }),
    ("GuiCommanderMap", "selectClientTarget", |vm, a| {
        let goal = vm.host.goals.get(&to_int(&a[1])).and_then(Goal::number);
        if let Some(number) = goal {
            vm.select_none(this(a));
            vm.select_icon(this(a), number, truth(&a[2]));
        }
        goal.is_some().into()
    }),
    ("GuiCommanderMap", "setTargetTypeVisible", |vm, a| {
        vm.show_type(this(a), &a[1], truth(&a[2]));
        ().into()
    }),
];
impl Vm<Sim> {
    pub(super) fn show_type(&mut self, id: u32, kind: &Rc<str>, show: bool) {
        let map = self.map(id);
        match show {
            true => map.shown.insert(kind.clone()),
            false => map.shown.remove(kind),
        };
    }
}

#[test]
fn pixels_and_places_match() {
    let sight = Sight {
        eye: [100., -50., 300.],
        wide: 0.5,
        rect: Rect::new(10, 20, 400, 300),
    };
    // The middle of the view is right below the camera.
    assert_eq!(sight.place([100., -50., 0.]), [210., 170.]);
    let [x, y] = sight.place([130., -20., 100.]);
    assert!(x > 210. && y < 170., "east is right and north is up");
    let back = sight.point([x, y], 100.);
    assert!((back[0] - 130.).abs() < 0.01 && (back[1] + 20.).abs() < 0.01);
}
