//! The grenade and mortar shells use legacy DTS 18. Only the first
//! detail, one skin and the ambient rotation channel are needed here.
use super::{invalid, io, materials, rotate, Inventory, Stream};
use crate::settings::Settings;

pub struct GrenadeModel {
    pub vertices: Vec<[f32; 8]>,
    pub rotation: Vec<[f32; 4]>,
    pub duration: f32,
    pub pixels: Vec<u8>,
}

impl Inventory {
    pub fn grenade_model(&self, settings: &Settings) -> io::Result<GrenadeModel> {
        let trail = settings
            .trail
            .as_deref()
            .ok_or_else(|| invalid("missing grenade trail"))?;
        if settings
            .seeker
            .as_ref()
            .is_some_and(|s| s.trails.iter().any(|t| t.texture != trail.texture))
        {
            return Err(invalid("incompatible missile particle texture"));
        }
        let mut model = self.shell_model(trail)?;
        let bursts = settings
            .submerged_grenade
            .as_ref()
            .ok_or_else(|| invalid("missing grenade explosion"))?;
        if bursts[0].particles.texture != trail.texture {
            return Err(invalid("unexpected grenade dust texture"));
        }
        let land = settings
            .land_grenade
            .as_ref()
            .ok_or_else(|| invalid("missing land grenade effects"))?;
        if land.bursts[0].particles.texture != trail.texture
            || land.debris.trail.texture != trail.texture
            || land.bursts[1].particles.texture != bursts[1].particles.texture
        {
            return Err(invalid("unexpected land grenade textures"));
        }
        for burst in &bursts[1..] {
            self.append_shell_texture(&mut model, &burst.particles.texture)?;
        }
        self.append_shell_texture(&mut model, &land.bursts[2].particles.texture)?;
        // Share the particleTest layer with bullet smoke. Sparks and decals
        // follow the grenade layers in projectile reference order.
        let bullet = settings
            .bullet_impact
            .as_ref()
            .ok_or_else(|| invalid("missing bullet impact"))?;
        if bullet.smoke.particles.texture != trail.texture {
            return Err(invalid("unexpected bullet smoke texture"));
        }
        self.append_shell_texture(&mut model, &bullet.sparks.particles.texture)?;
        for decal in &bullet.decals {
            self.append_shell_texture(&mut model, &decal.texture)?;
        }
        if let Some(r) = &settings.seeker {
            self.append_shell_texture(&mut model, &r.flare.trail.texture)?;
        }
        if let Some(item) = &settings.grenade {
            for burst in &item.bursts {
                self.append_shell_texture(&mut model, &burst.particles.texture)?;
            }
        }
        let mut smoke = settings
            .vehicles
            .values()
            .map(|v| &v.smoke.particles.texture);
        if let Some(texture) = smoke.next() {
            if smoke.any(|t| t != texture) {
                return Err(invalid("incompatible vehicle smoke textures"));
            }
            self.append_shell_texture(&mut model, texture)?;
        }
        if let Some(fx) = &settings.shrike_burst {
            self.append_shell_texture(&mut model, &fx.particles.texture)?;
        }
        Ok(model)
    }
    pub fn mortar_model(&self, settings: &Settings) -> io::Result<GrenadeModel> {
        let trail = settings
            .mortar_trail
            .as_deref()
            .ok_or_else(|| invalid("missing mortar trail"))?;
        let mut model = self.shell_model(trail)?;
        let bursts = settings
            .mortar_bursts
            .as_ref()
            .ok_or_else(|| invalid("missing mortar impact particles"))?;
        if bursts[0].particles.texture != trail.texture {
            return Err(invalid("unexpected mortar smoke texture"));
        }
        if bursts[1].particles.texture != bursts[3].particles.texture {
            return Err(invalid("unexpected underwater spark texture"));
        }
        let entries = settings
            .water_entry
            .as_ref()
            .ok_or_else(|| invalid("missing mortar splash"))?;
        // Share the same texture layers across weapon-specific emitters.
        let entry = &entries[crate::combat::Weapon::Mortar as usize];
        let player = settings
            .player_water
            .as_deref()
            .ok_or_else(|| invalid("missing player splash"))?;
        if player.wake[0].particles.texture != entry.droplets.particles.texture
            || settings
                .trail
                .as_ref()
                .is_none_or(|t| t.texture != player.wake[1].particles.texture)
            || player.wake[2].particles.texture != bursts[2].particles.texture
        {
            return Err(invalid("incompatible player wake textures"));
        }
        for (i, config) in entries.iter().chain([&player.entry]).enumerate() {
            // The rifle spray shares particleTest with the grenade trail.
            let spray = if i == crate::combat::Weapon::Rifle as usize {
                &settings
                    .trail
                    .as_ref()
                    .ok_or_else(|| invalid("missing grenade trail"))?
                    .texture
            } else {
                &entry.droplets.particles.texture
            };
            if config.texture != entry.texture
                || &config.droplets.particles.texture != spray
                || config
                    .bubbles
                    .as_ref()
                    .is_some_and(|b| b.texture != bursts[2].particles.texture)
                || config.mist.as_ref().is_some_and(|m| {
                    settings
                        .trail
                        .as_ref()
                        .is_none_or(|t| t.texture != m.particles.texture)
                })
            {
                return Err(invalid("incompatible splash textures"));
            }
        }
        for texture in settings.wave_textures.iter().chain([
            &bursts[1].particles.texture,
            &bursts[2].particles.texture,
            &entry.droplets.particles.texture,
            &entry.texture,
        ]) {
            self.append_shell_texture(&mut model, texture)?;
        }
        Ok(model)
    }
    fn append_shell_texture(&self, model: &mut GrenadeModel, texture: &str) -> io::Result<()> {
        let start = model.pixels.len();
        model.pixels.resize(start + 256 * 256 * 4, 0);
        self.decode_texture(
            &format!("textures/{texture}.png"),
            &mut model.pixels[start..],
        )
    }
    fn shell_model(&self, effect: &crate::settings::Trail) -> io::Result<GrenadeModel> {
        let bytes = self.asset(&format!("shapes/{}", effect.model))?;
        let mut model = decode(bytes)?;
        let (skins, _) = materials(bytes, 18)?;
        if skins.len() != 1 {
            return Err(invalid("unexpected grenade materials"));
        }
        self.append_shell_texture(&mut model, &skins[0])?;
        self.append_shell_texture(&mut model, &effect.texture)?;
        Ok(model)
    }
}

fn decode(bytes: &[u8]) -> io::Result<GrenadeModel> {
    let mut src = Stream(bytes);
    if src.u32()? & 255 != 18 {
        return Err(invalid("expected DTS 18 grenade"));
    }
    src.skip(11)?;
    // Nodes, object, subshape ranges and transform count for this layout.
    let nodes = src.u32()?;
    if !matches!(nodes, 4 | 5) {
        return Err(invalid("unsupported projectile nodes"));
    }
    let mortar = nodes == 5;
    let count = nodes + if mortar { 42 } else { 21 };
    for v in [nodes - 1, u32::MAX as usize]
        .into_iter()
        .chain((0..nodes - 1).flat_map(|i| [nodes + i, i]))
        .chain([
            1,
            2 * nodes - 1,
            nodes - 1,
            0,
            nodes - 1,
            0,
            0,
            1,
            0,
            1,
            0,
            1,
            0,
            count,
        ])
    {
        if src.u32()? != v {
            return Err(invalid("unsupported projectile hierarchy"));
        }
    }
    let mut keys = Vec::new();
    for _ in 0..count {
        let mut q = [0.; 4];
        for x in &mut q {
            *x = src.u16()? as i16 as f32 / 32767.;
        }
        if !(0.999..1.001).contains(&q.iter().map(|x| x * x).sum::<f32>()) {
            return Err(invalid("invalid grenade key"));
        }
        keys.push((q, src.floats::<3>()?));
    }
    // The mortar has a wobble parent above spin. Both channels have
    // 21 samples and translations within rounding error of the bind pose.
    src.skip(7 + 4 * (nodes - 1))?;
    if src.u32()? != 1 || src.u32()? != 2 * nodes || src.u32()? != 21 {
        return Err(invalid("unexpected projectile sequence"));
    }
    let [duration] = src.floats()?;
    if !(0.01..=60.).contains(&duration) {
        return Err(invalid("invalid projectile duration"));
    }
    let mut rotation = Vec::new();
    for i in 0..21 {
        let mut joint = super::Node {
            name_index: 0,
            parent: 0,
            q: [0., 0., 0., 1.],
            offset: [0.; 3],
        };
        for channel in 0..nodes - 3 {
            let (q, t) = keys[nodes + channel * 21 + i];
            if t.iter()
                .zip(keys[2 + channel].1)
                .any(|(a, b)| (a - b).abs() > 0.00001)
            {
                return Err(invalid("unexpected projectile translation"));
            }
            joint = super::armour::compose(joint, super::Node { q, ..joint })?;
        }
        rotation.push(joint.q);
    }
    src.take(103)?;
    for v in [nodes - 1, 0, 1, 1] {
        if src.u32()? != v {
            return Err(invalid("unexpected projectile detail"));
        }
    }
    let n = src.u32()?;
    if !(3..=4096).contains(&n) {
        return Err(invalid("invalid grenade vertices"));
    }
    let mut pos = Stream(src.take(n * 12)?);
    if src.u32()? != n {
        return Err(invalid("invalid grenade UV count"));
    }
    let mut uv = Stream(src.take(n * 8)?);
    if src.u32()? != n {
        return Err(invalid("invalid grenade normal count"));
    }
    let mut normals = Stream(src.take(n * 12)?);
    let mut points = Vec::with_capacity(n);
    let (q, offset) = keys[nodes - 1];
    for _ in 0..n {
        let point = rotate(q, pos.floats()?);
        let [x, y, z] = std::array::from_fn(|i| point[i] + offset[i]);
        let [a, b, c] = rotate(q, normals.floats()?);
        let [u, v] = uv.floats()?;
        if [x, y, z, u, v, a, b, c].iter().any(|x| x.abs() > 2.) {
            return Err(invalid("invalid grenade vertex"));
        }
        points.push([x, y, z, u, a, b, c, v]);
    }
    let strips = src.u32()?;
    if !(1..=1024).contains(&strips) {
        return Err(invalid("invalid grenade strips"));
    }
    let mut draws = Stream(src.take(strips * 8)?);
    let count = src.u32()?;
    if count > 65535 {
        return Err(invalid("invalid grenade indices"));
    }
    let mut indices = Vec::with_capacity(count);
    for _ in 0..count {
        let index = src.u16()?;
        if index >= n {
            return Err(invalid("grenade index out of bounds"));
        }
        indices.push(index);
    }
    let mut vertices = Vec::new();
    let mut start = 0;
    for _ in 0..strips {
        let first = draws.u16()?;
        let len = draws.u16()?;
        if first != start || len < 3 || first + len > count || draws.u32()? != 0x60000000 {
            return Err(invalid("invalid grenade strip"));
        }
        for (j, t) in indices[first..first + len].windows(3).enumerate() {
            if t[0] != t[1] && t[0] != t[2] && t[1] != t[2] {
                vertices.extend([points[t[j % 2]], points[t[1 - j % 2]], points[t[2]]]);
            }
        }
        start += len;
    }
    if start != count || vertices.is_empty() {
        return Err(invalid("incomplete grenade geometry"));
    }
    Ok(GrenadeModel {
        vertices,
        rotation,
        duration,
        pixels: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local base game installer"]
    fn rejects_truncated_geometry_and_bad_indices() {
        let (inv, settings) = Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let config = settings.trail.unwrap();
        let bytes = inv.asset(&format!("shapes/{}", config.model)).unwrap();
        for n in [0, 140, 719, 847, 1839, 2503, 3487, 3659, 3896] {
            assert!(decode(&bytes[..n]).is_err());
        }
        let mut bad = bytes.to_vec();
        bad[3663..3665].copy_from_slice(&82u16.to_le_bytes());
        assert!(decode(&bad).is_err());
        assert_eq!(config.texture, "particletest");
        assert_eq!(config.sizes, [0.25, 1., 3.]);
        assert!((config.life - 0.7).abs() < 0.0001);
    }
}
