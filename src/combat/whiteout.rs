//! Engine operations used by detonateFlashGrenade. Stage all eye changes until return.
use super::{Combat, World, UP, V};
use crate::{
    collision::{type_mask, PLAYER_MASK},
    script::runtime::{as_vector, vector_text, Fields, Native, Val},
    settings::HandGrenade,
};
const ITEM: u32 = 1;
const DATA: u32 = 2;
const PLAYER: u32 = 3;
const CLIENT: u32 = 4;
const FIRST: u32 = 10;
const CLIENTS: u32 = 0x2000;
struct Viewer {
    target: Option<usize>,
    center: V,
    eye: V,
    aim: V,
    value: f32,
}
struct Scene<'a> {
    world: &'a World,
    origin: V,
    viewers: Vec<Viewer>,
    next: usize,
    search: Option<(V, f32, u32)>,
    distance: Option<f32>,
    destroyed: bool,
    delay: Option<u32>,
    team_damage: bool,
}
impl Scene<'_> {
    fn viewer(&mut self, id: u32) -> Result<&mut Viewer, String> {
        self.viewers
            .get_mut(id.wrapping_sub(FIRST) as usize)
            .ok_or_else(|| format!("invalid flash receiver {id}"))
    }
}
impl Native for Scene<'_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "destroyed" => Ok(Val::Text(name.into())),
            "$teamdamage" => Ok(Val::Num(u8::from(self.team_damage) as f32)),
            _ => type_mask(name)
                .map(|m| Val::Num(m as f32))
                .ok_or_else(|| format!("unknown flash symbol {name}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            // The friendly whiteout notice has no HUD route yet.
            (None, "messageclient", [..]) => Ok(Empty),
            (None, "gettaggedstring", [tag]) => Ok(tag.clone()),
            (Some(ITEM), "getdatablock", []) => Ok(Object(DATA)),
            (Some(ITEM), "gettransform", []) => Ok(vector_text(self.origin)),
            (Some(ITEM), "setdamagestate", [Text(s)]) if s.eq_ignore_ascii_case("destroyed") => {
                self.destroyed = true;
                Ok(Empty)
            }
            (Some(ITEM), "schedule", [Num(ms), Text(method)])
                if method.eq_ignore_ascii_case("delete") && ms.is_finite() && *ms >= 0. =>
            {
                self.delay = Some(*ms as u32);
                Ok(Empty)
            }
            (None, "initcontainerradiussearch", [p, Num(r), Num(mask)]) if *r >= 0. => {
                self.search = Some((as_vector(p)?, *r, *mask as u32));
                self.next = 0;
                self.distance = None;
                Ok(Empty)
            }
            (None, "containersearchnext", []) => {
                let (p, r, mask) = self.search.ok_or("missing flash search")?;
                self.distance = None;
                while let Some(v) = self.viewers.get(self.next) {
                    let id = FIRST + self.next as u32;
                    self.next += 1;
                    let d = (v.center - p).length();
                    if mask & PLAYER_MASK != 0 && d <= r {
                        self.distance = Some(d);
                        return Ok(Object(id));
                    }
                }
                Ok(Num(0.))
            }
            (None, "containersearchcurrdist", []) => {
                Ok(Num(self.distance.ok_or("no current flash receiver")?))
            }
            (Some(i), "geteyetransform", []) => Ok(vector_text(self.viewer(i)?.eye)),
            (Some(i), "geteyevector", []) => Ok(vector_text(self.viewer(i)?.aim)),
            (None, "containerraycast", [a, b, Num(mask), Object(i)]) => {
                self.viewer(*i)?;
                let start = as_vector(a)?;
                Ok(
                    match self
                        .world
                        .cast_masked(start, as_vector(b)? - start, 0, *mask as u32)
                    {
                        Some((p, n, _)) => Ray(100, p, n),
                        None => Num(0.),
                    },
                )
            }
            (Some(i), "getwhiteout", []) => Ok(Num(self.viewer(i)?.value)),
            (Some(i), "setwhiteout", [Num(n)]) if n.is_finite() && *n >= 0. => {
                self.viewer(i)?.value = *n;
                Ok(Empty)
            }
            _ => Err(format!("unsupported flash call {id:?}.{name} {args:?}")),
        }
    }
}
impl Combat {
    pub(crate) fn flash_blast(
        &mut self,
        world: &World,
        eye: V,
        aim: V,
        origin: V,
        cfg: &HandGrenade,
    ) -> Result<(bool, u32), String> {
        let mut viewers = Vec::new();
        if self.status.health > 0. {
            let half = self.player_size().2 * 0.5;
            viewers.push(Viewer {
                target: None,
                eye,
                aim,
                center: eye + UP * (half - self.eye_height()),
                value: self.grenades.whiteout,
            });
        }
        for (i, center, half) in self.range.live_boxes() {
            viewers.push(Viewer {
                target: Some(i),
                center,
                eye: center + UP * (crate::movement::EYE - half.2),
                aim: self.range.eye_direction(i),
                value: self.range.whiteout[i],
            });
        }
        let mut scene = Scene {
            world,
            origin,
            viewers,
            next: 0,
            search: None,
            distance: None,
            destroyed: false,
            delay: None,
            team_damage: self.settings.damage.armour.team_damage,
        };
        let mut fields = Fields::default();
        fields.put(ITEM, "sourceobject", Val::Object(PLAYER));
        fields.put(PLAYER, "client", Val::Object(CLIENT));
        for (id, viewer) in (0..).zip(&scene.viewers) {
            let client = viewer.target.map_or(CLIENT, |_| CLIENTS + id);
            let team = self.range.team(viewer.target);
            fields.put(FIRST + id, "client", Val::Object(client));
            fields.put(client, "team", Val::Num(f32::from(team)));
        }
        fields.put(CLIENT, "team", Val::Num(f32::from(self.range.team(None))));
        fields.put(CLIENT, "name", Val::Empty);
        fields.put(DATA, "maxwhiteout", Val::Num(cfg.max_whiteout));
        cfg.detonate_flash
            .run(&mut scene, &mut fields, &[Val::Object(ITEM)])?;
        let delay = scene.delay.ok_or("missing flash cleanup")?;
        for v in scene.viewers {
            if let Some(i) = v.target {
                self.range.whiteout[i] = v.value;
            } else {
                self.grenades.whiteout = v.value;
            }
        }
        Ok((scene.destroyed, delay))
    }
}

#[test]
fn flash_search_skips_distant_eyes_and_tracks_independent_exposures() {
    use Val::*;
    let w = World::empty();
    let mut scene = Scene {
        world: &w,
        origin: V::default(),
        viewers: [2., 20., 4.]
            .map(|d| Viewer {
                target: None,
                center: UP * d,
                eye: UP * (d + 1.),
                aim: UP,
                value: 0.,
            })
            .into(),
        next: 0,
        search: None,
        distance: None,
        destroyed: false,
        delay: None,
        team_damage: false,
    };
    let program = crate::script::runtime::Program::test(
        r#"(){
InitContainerRadiusSearch("0 0 0",5,$TypeMasks::PlayerObjectType);
while ((%p=containerSearchNext())!=0)
%p.setWhiteOut(%p.getWhiteOut()+containerSearchCurrDist());
}"#,
    );
    program
        .run(&mut scene, &mut Fields::default(), &[])
        .unwrap();
    assert_eq!(
        scene.viewers.iter().map(|v| v.value).collect::<Vec<_>>(),
        [2., 0., 4.]
    );
    assert!(scene.call(Some(FIRST), "setwhiteout", &[Num(-1.)]).is_err());
}
