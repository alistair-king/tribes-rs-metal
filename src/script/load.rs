//! Load the offline subset in script order. No access to the filesystem,
//! native functions, packages or game modes from TorqueScript.
use super::{block, evaluate, lex, Survey, Value};
use std::collections::BTreeMap;

const SERVER: &str = "scripts/server.cs";
const FILES: [&str; 50] = [
    SERVER,
    "scripts/damagetypes.cs",
    "scripts/player.cs",
    "scripts/weapons.cs",
    "scripts/weapons/chaingun.cs",
    "scripts/weapons/disc.cs",
    "scripts/weapons/grenadelauncher.cs",
    "scripts/projectiles.cs",
    "scripts/light_male.cs",
    "scripts/medium_male.cs",
    "scripts/heavy_male.cs",
    "scripts/weapons/mortar.cs",
    "scripts/weapons/blaster.cs",
    "scripts/serveraudio.cs",
    "scripts/environmentals.cs",
    "scripts/weather.cs",
    "scripts/power.cs",
    "scripts/staticshape.cs",
    "scripts/pack.cs",
    "scripts/packs/repairpack.cs",
    "scripts/station.cs",
    "scripts/packs/energypack.cs",
    "scripts/packs/ammopack.cs",
    "scripts/packs/cloakingpack.cs",
    "scripts/packs/shieldpack.cs",
    "scripts/packs/satchelcharge.cs",
    "scripts/packs/sensorjammerpack.cs",
    "scripts/deployables.cs",
    "scripts/item.cs",
    "scripts/weapons/plasma.cs",
    "scripts/weapons/sniperrifle.cs",
    "scripts/weapons/elfgun.cs",
    "scripts/weapons/shocklance.cs",
    "scripts/weapons/targetinglaser.cs",
    "scripts/weapons/missilelauncher.cs",
    "scripts/weapons/flaregrenade.cs",
    "scripts/weapons/grenade.cs",
    "scripts/weapons/concussiongrenade.cs",
    "scripts/weapons/flashgrenade.cs",
    "scripts/weapons/cameragrenade.cs",
    "scripts/weapons/mine.cs",
    "scripts/vehicles/vehicle.cs",
    "scripts/vehicles/vehicle_spec_fx.cs",
    "scripts/vehicles/vehicle_shrike.cs",
    "scripts/vehicles/vehicle_havoc.cs",
    "scripts/vehicles/vehicle_mpb.cs",
    "scripts/vehicles/vehicle_wildcat.cs",
    "scripts/vehicles/vehicle_tank.cs",
    "scripts/vehicles/vehicle_bomber.cs",
    "scripts/vehicles/servervehiclehud.cs",
];

#[derive(Default)]
pub struct Definitions {
    pub survey: Survey,
    pub globals: BTreeMap<String, Value>,
    pub order: Vec<String>,
    pub(super) ambiguous: std::collections::BTreeSet<String>,
    pub(crate) functions: BTreeMap<String, Vec<String>>,
    pub(super) packages: super::packages::Packages,
    message_calls: Vec<String>,
}

pub(super) fn body_end(t: &[&str]) -> Result<usize, String> {
    let mut depth = 0;
    for (i, &s) in t.iter().enumerate() {
        match s {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => {}
        }
    }
    Err("unterminated script body".into())
}

impl Definitions {
    // Additional offline modules supply callbacks without running their
    // top-level commands or activating package overrides.
    pub(crate) fn callbacks(&mut self, source: &str) -> Result<(), String> {
        self.selected_callbacks(source, &[])
    }
    // Compile selected top-level HUD table assignments.
    // Keep the script's own array subscripts and values for the interpreter.
    pub(crate) fn hud_table(
        &mut self,
        source: &str,
        table: &str,
        entry: &str,
    ) -> Result<(), String> {
        let data = format!("${table}HudData");
        let count = format!("${table}HudCount");
        self.table_assignments(source, entry, |key| {
            key.eq_ignore_ascii_case(&data) || key.eq_ignore_ascii_case(&count)
        })
    }
    pub(crate) fn table_assignments(
        &mut self,
        source: &str,
        entry: &str,
        selected: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let tokens = lex(source)?;
        let mut t = &tokens[..];
        let mut body = vec!["(", ")", "{"];
        while !t.is_empty() {
            if t[0] == "{" {
                t = &t[body_end(t)? + 1..];
            } else if selected(t[0]) {
                let end = t
                    .iter()
                    .position(|v| *v == ";")
                    .ok_or("unterminated table entry")?;
                body.extend_from_slice(&t[..=end]);
                t = &t[end + 1..];
            } else {
                t = &t[1..];
            }
        }
        body.push("}");
        self.register(entry, &body);
        Ok(())
    }
    pub(super) fn death_messages(
        &mut self,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        for (path, name, prefix) in [
            ("scripts/damagetypes.cs", "damageNames", "$damagetype"),
            ("scripts/deathmessages.cs", "deathLines", "$deathmessage"),
            ("scripts/player.cs", "deathSounds", "$deathcry"),
        ] {
            self.table_assignments(
                &String::from_utf8_lossy(files.get(path).ok_or(path)?),
                name,
                |k| k.to_ascii_lowercase().starts_with(prefix),
            )?;
        }
        self.selected_callbacks(
            &String::from_utf8_lossy(
                files
                    .get("scripts/defaultgame.cs")
                    .ok_or("missing DefaultGame")?,
            ),
            &["DefaultGame::displayDeathMessages"],
        )
    }
    pub(super) fn init_death_messages(
        &self,
        fields: &mut super::runtime::Fields,
    ) -> Result<(), String> {
        for name in ["damageNames", "deathLines", "deathSounds"] {
            super::runtime::Program::load(self, name)?.run(&mut (), fields, &[])?;
        }
        Ok(())
    }
    pub(crate) fn selected_callbacks(
        &mut self,
        source: &str,
        names: &[&str],
    ) -> Result<(), String> {
        let tokens = lex(source)?;
        let mut t = &tokens[..];
        while !t.is_empty() {
            if t[0].eq_ignore_ascii_case("function") && t.len() > 3 && t[2] == "(" {
                let brace = t
                    .iter()
                    .position(|&s| s == "{")
                    .ok_or("missing callback body")?;
                let after = brace + body_end(&t[brace..])? + 1;
                if names.is_empty() || names.iter().any(|name| name.eq_ignore_ascii_case(t[1])) {
                    self.register(t[1], &t[2..after]);
                }
                t = &t[after..];
            } else if t[0] == "{" {
                t = &t[body_end(t)? + 1..];
            } else if t.len() >= 7
                && t[0].eq_ignore_ascii_case("addMessageCallback")
                && t[1] == "("
                && t[3] == ","
                && t[5..7] == [")", ";"]
                && names.iter().any(|name| name.eq_ignore_ascii_case(t[4]))
            {
                // Only register handlers selected for this offline module.
                self.message_calls
                    .extend(t[..7].iter().map(|s| s.to_string()));
                t = &t[7..];
            } else {
                t = &t[1..];
            }
        }
        Ok(())
    }
    // Keep the client message module isolated so unrelated simulation hosts
    // can still bind messageClient at their own local transport boundary.
    pub(crate) fn messages(files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let mut defs = Self::default();
        defs.visit("scripts/message.cs", files)?;
        // Run the binding preference branch before the menu loads its items.
        if let Some(menu) = files.get("scripts/chatmenuhud.cs") {
            let source = String::from_utf8_lossy(menu);
            let tokens = lex(&source)?;
            let end = tokens
                .iter()
                .position(|s| s.eq_ignore_ascii_case("exec"))
                .ok_or("missing chat item include")?;
            let mut body = vec!["(", ")", "{"];
            body.extend_from_slice(&tokens[..end]);
            body.push("}");
            defs.register("voiceBindingPreferences", &body);
        }
        let client = files
            .get("scripts/client.cs")
            .ok_or("missing client.cs")?
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        defs.selected_callbacks(
            &client,
            &[
                "clientDeploySensorRed",
                "clientDeploySensorGrn",
                "clientDeploySensorOff",
                "clientPackIconOff",
                // addMessageHudLine runs on delivery to the persistent client log.
                "clientCmdRemoveReticle",
            ],
        )?;
        let hud = files
            .get("scripts/hud.cs")
            .ok_or("missing hud.cs")?
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        defs.selected_callbacks(&hud, &["closeHud"])?;
        Ok(defs)
    }
    pub(crate) fn register_messages(
        &self,
        host: &mut dyn super::runtime::Native,
        fields: &mut super::runtime::Fields,
    ) -> Result<(), String> {
        let mut body = vec!["(", ")", "{"];
        body.extend(self.message_calls.iter().map(String::as_str));
        body.push("}");
        super::runtime::Program::link(
            self,
            "message registrations".into(),
            super::function::Function::parse(&body)?,
        )?
        .run(host, fields, &[])?;
        Ok(())
    }
    pub(super) fn register(&mut self, name: &str, body: &[&str]) {
        let name = name.to_ascii_lowercase();
        let tokens = body.iter().map(|s| s.to_string()).collect();
        if self.functions.insert(name.clone(), tokens).is_some() {
            self.functions.get_mut(&name).unwrap().clear();
            self.ambiguous.insert(name);
        }
    }
    pub(crate) fn selected(path: &str) -> bool {
        FILES.contains(&path)
            || matches!(
                path,
                "scripts/inventory.cs"
                    | "scripts/gamebase.cs"
                    | "scripts/defaultgame.cs"
                    | "scripts/ai.cs"
                    | "scripts/dmgame.cs"
                    | "scripts/weapturretcode.cs"
                    | "scripts/turret.cs"
                    | "scripts/turrets/sentryturret.cs"
                    | "scripts/turrets/aabarrellarge.cs"
                    | "scripts/turrets/plasmabarrellarge.cs"
                    | "scripts/turrets/missilebarrellarge.cs"
                    | "scripts/turrets/elfbarrellarge.cs"
                    | "scripts/turrets/outdoordeployablebarrel.cs"
                    | "scripts/turrets/indoordeployablebarrel.cs"
                    | "scripts/commandermap.cs"
                    | "scripts/servercommandermap.cs"
                    | "scripts/camera.cs"
                    | "scripts/serverdefaults.cs"
                    | "scripts/controldefaults.cs"
                    | "scripts/client.cs"
                    | "scripts/clientaudio.cs"
                    | "scripts/message.cs"
            )
    }
    // Only top-level named audio objects are needed for the local client.
    pub(super) fn client_audio(&mut self, bytes: &[u8]) -> Result<(), String> {
        let source = bytes.iter().copied().map(char::from).collect::<String>();
        let tokens = lex(&source)?;
        let mut t = &tokens[..];
        while let Some(end) = t.iter().position(|s| matches!(*s, ";" | "{")) {
            if t[end] == ";" {
                t = &t[end + 1..];
                continue;
            }
            if let [new, class, "(", name, ")"] = &t[..end] {
                let selected = match class.to_ascii_lowercase().as_str() {
                    "audiodescription" => {
                        name.eq_ignore_ascii_case("AudioLockTones")
                            || name.eq_ignore_ascii_case("AudioGui")
                            || name.eq_ignore_ascii_case("AudioGuiLoop")
                    }
                    "audioprofile" => [
                        "HudInventoryActivateSound",
                        "HudInventoryDeactivateSound",
                        "HudInventoryHumSound",
                        "sButtonOver",
                        "sButtonDown",
                        "sSearchingTone",
                        "sLockedTone",
                        "sMissileLockWarningTone",
                        "sMissileHomingWarningTone",
                    ]
                    .iter()
                    .any(|n| name.eq_ignore_ascii_case(n)),
                    _ => false,
                };
                if selected && new.eq_ignore_ascii_case("new") {
                    let (key, b, n) = block("scripts/clientaudio.cs", &t[1..], &self.globals)?;
                    self.survey.blocks.entry(key).or_default().push(b);
                    t = &t[n + 1..];
                    continue;
                }
            }
            t = &t[end + body_end(&t[end..])? + 1..];
        }
        Ok(())
    }
    /// loadMissionStage2 copies this preference to $TeamDamage. Unset is off.
    pub(crate) fn team_damage(&self) -> bool {
        matches!(self.globals.get("$host::teamdamageon"), Some(Value::Number(n)) if *n != 0.)
    }
    pub fn load(files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let mut defs = Self::default();
        if let Some(bytes) = files.get("scripts/serverdefaults.cs") {
            let source = bytes.iter().copied().map(char::from).collect::<String>();
            let tokens = lex(&source)?;
            // Import host preferences needed by offline death and mission readiness.
            for w in tokens.windows(4) {
                if (w[0].eq_ignore_ascii_case("$Host::PlayerRespawnTimeout")
                    || w[0].eq_ignore_ascii_case("$Host::warmupTime")
                    || w[0].eq_ignore_ascii_case("$Host::TeamDamageOn"))
                    && w[1] == "="
                    && w[3] == ";"
                {
                    defs.globals
                        .insert(w[0].to_ascii_lowercase(), evaluate(&w[2..3], &defs.globals));
                }
            }
        }
        defs.visit(SERVER, files)?;
        // CreateServer's direct exec statements load the base definitions after
        // server.cs initializes globals. Do not run unrelated server commands.
        let server = &files[SERVER];
        let text: String = server.iter().copied().map(char::from).collect();
        let t = lex(&text)?;
        let start = t
            .windows(2)
            .position(|w| {
                w[0].eq_ignore_ascii_case("function") && w[1].eq_ignore_ascii_case("CreateServer")
            })
            .ok_or("missing CreateServer")?;
        let brace = t[start..]
            .iter()
            .position(|s| *s == "{")
            .ok_or("missing CreateServer body")?
            + start;
        let end = brace + body_end(&t[brace..])?;
        defs.statements(SERVER, &t[brace + 1..end], files, true)?;
        for file in FILES {
            if !defs.order.iter().any(|f| f == file) {
                return Err(format!("missing base exec for {file}"));
            }
        }
        if let Some(bytes) = files.get("scripts/clientaudio.cs") {
            defs.client_audio(bytes)?;
        }
        // Link the offline game and station dependencies. Do not run game-mode setup.
        for (path, names) in [
            ("scripts/inventory.cs", &["ShapeBase::selectWeaponSlot"][..]),
            (
                "scripts/controldefaults.cs",
                &[
                    "useRepairKit",
                    "throwGrenade",
                    "placeMine",
                    "placeBeacon",
                    "useBackPack",
                    "ServerCmdStartUseBackpack",
                    "ServerCmdEndUseBackpack",
                ][..],
            ),
            (
                "scripts/gamebase.cs",
                &[
                    "GameBaseData::onAdd",
                    "GameBaseData::onRemove",
                    "ShapeBaseData::onAdd",
                    "GameBaseData::shouldApplyImpulse",
                ][..],
            ),
            (
                "scripts/client.cs",
                &[
                    "GameConnection::onTrackingTarget",
                    "GameConnection::onTargetLocked",
                    "GameConnection::onLockWarning",
                    "GameConnection::onHomeWarning",
                ][..],
            ),
            (
                "scripts/commandermap.cs",
                &[
                    "CommanderTree::controlObject",
                    "processControlObjectEscape",
                    "clientCmdControlObjectResponse",
                    "clientCmdControlObjectReset",
                ][..],
            ),
            (
                "scripts/servercommandermap.cs",
                &[
                    "serverCmdControlObject",
                    "getControlObjectType",
                    "serverCmdResetControlObject",
                    "resetControlObject",
                ][..],
            ),
            ("scripts/dmgame.cs", &["DMGame::applyConcussion"][..]),
            ("scripts/turret.cs", &["TurretData::onDestroyed"][..]),
            (
                "scripts/ai.cs",
                &["AIGrenadeThrown", "AIVehicleMounted"][..],
            ),
            (
                "scripts/weapturretcode.cs",
                &[
                    "ScoutFlyer::onTrigger",
                    "ScoutFlyer::playerDismounted",
                    "ScoutChaingunImage::onMount",
                    "ScoutChaingunPairImage::onMount",
                    "ScoutChaingunImage::onFire",
                    "ScoutChaingunPairImage::onFire",
                    "ScoutChaingunImage::onTriggerDown",
                    "ScoutChaingunImage::onTriggerUp",
                    "fireNextGun",
                    "FlareGrenade::onUse",
                    "GrenadeThrown::onThrow",
                    "MineDeployed::onThrow",
                    "deployMineCheck",
                    "armDeployedMine",
                    "mineCheckVicinity",
                    "MineDeployed::onCollision",
                    "explodeMine",
                    "MineDeployed::onDestroyed",
                    "MineDeployed::damageObject",
                    "ConcussionGrenadeThrown::onThrow",
                    "FlashGrenadeThrown::onThrow",
                    "TurretDeployedCamera::onAdd",
                    "TurretDeployedCamera::onDestroyed",
                    "CameraGrenadeThrown::onThrow",
                    "CameraGrenadeThrown::onStickyCollision",
                    "CameraGrenadeThrown::checkCameraDeploy",
                    "activateCamera",
                    "detonateFlashGrenade",
                    "GrenadeThrown::onCollision",
                    "detonateGrenade",
                ][..],
            ),
            ("scripts/camera.cs", &["Observer::onTrigger"][..]),
            (
                "scripts/defaultgame.cs",
                &[
                    "DefaultGame::ShapeThrowWeapon",
                    "DefaultGame::WeaponOnUse",
                    "DefaultGame::HandInvOnUse",
                    "DefaultGame::notifyMineDeployed",
                    "DefaultGame::ObserverOnTrigger",
                    "DefaultGame::onClientKilled",
                    "DefaultGame::clearWaitRespawn",
                    "DefaultGame::equip",
                    "DefaultGame::setupClientHuds",
                    "DefaultGame::weaponOnInventory",
                    "DefaultGame::stationOnEnterTrigger",
                    "DefaultGame::allowsProtectedStatics",
                ][..],
            ),
        ] {
            if let Some(bytes) = files.get(path) {
                let text = bytes.iter().copied().map(char::from).collect::<String>();
                if path == "scripts/weapturretcode.cs" {
                    for w in lex(&text)?.windows(4) {
                        if matches!(
                            w[0].to_ascii_lowercase().as_str(),
                            "$cameradeploytime" | "$cameradeploycheckmax" | "$cameraminvelocity"
                        ) && w[1] == "="
                            && w[3] == ";"
                        {
                            defs.globals.insert(
                                w[0].to_ascii_lowercase(),
                                evaluate(&w[2..3], &defs.globals),
                            );
                        }
                    }
                }
                defs.selected_callbacks(&text, names)?;
            }
        }
        if let Some(bytes) = files
            .get("scripts/turret.cs")
            .filter(|_| !defs.survey.blocks.contains_key("turretbaselarge"))
        {
            defs.survey.add("scripts/turret.cs", bytes)?;
        }
        // Native mission turrets also need the image and projectile definitions
        // resolved against the server damage type globals.
        for file in [
            "scripts/turrets/sentryturret.cs",
            "scripts/turrets/aabarrellarge.cs",
            "scripts/turrets/plasmabarrellarge.cs",
            "scripts/turrets/missilebarrellarge.cs",
            "scripts/turrets/elfbarrellarge.cs",
            "scripts/turrets/outdoordeployablebarrel.cs",
            "scripts/turrets/indoordeployablebarrel.cs",
        ] {
            if files.contains_key(file) && !defs.order.iter().any(|f| f == file) {
                defs.visit(file, files)?;
            }
        }
        Ok(defs)
    }
    pub(super) fn visit(
        &mut self,
        path: &str,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        if self.order.iter().any(|s| s == path) {
            return Err(format!("repeated or recursive exec of {path}"));
        }
        self.order.push(path.into());
        let bytes = files.get(path).ok_or_else(|| format!("missing {path}"))?;
        let text: String = bytes.iter().copied().map(char::from).collect();
        let t = lex(&text)?;
        self.statements(path, &t, files, false)
            .map_err(|e| format!("{path}: {e}"))
    }
    fn statements(
        &mut self,
        path: &str,
        mut t: &[&str],
        files: &BTreeMap<String, Vec<u8>>,
        exec_only: bool,
    ) -> Result<(), String> {
        while !t.is_empty() {
            if !exec_only && t[0].eq_ignore_ascii_case("datablock") {
                let (name, b, n) = block(path, &t[1..], &self.globals)?;
                let entries = self.survey.blocks.entry(name).or_default();
                // Grenade and grenade launcher declare the same switch profile.
                // Keep conflicting definitions ambiguous. Only identifiers fold case.
                if !entries.iter().any(|old| {
                    old.class.eq_ignore_ascii_case("AudioProfile")
                        && b.class.eq_ignore_ascii_case(&old.class)
                        && old.parent == b.parent
                        && old.fields.len() == b.fields.len()
                        && old.fields.iter().all(|(k, v)| match (v, b.fields.get(k)) {
                            (Value::Symbol(a), Some(Value::Symbol(b))) => a.eq_ignore_ascii_case(b),
                            (_, other) => Some(v) == other,
                        })
                }) {
                    entries.push(b);
                }
                t = &t[1 + n..];
                continue;
            }
            // Only act on whole statements. Skip functions, packages, conditional
            // bodies and other unsupported statements, including their nested calls.
            let Some(end) = t.iter().position(|s| matches!(*s, ";" | "{")) else {
                break;
            };
            if t[end] == "{" {
                let after = end + body_end(&t[end..])? + 1;
                if !exec_only && t[0].eq_ignore_ascii_case("function") && end >= 3 {
                    self.register(t[1], &t[2..after]);
                }
                t = &t[after..];
                continue;
            }
            match &t[..end] {
                [cmd, "(", _, ",", handler, ")"]
                    if path == "scripts/message.cs"
                        && cmd.eq_ignore_ascii_case("addMessageCallback")
                        && handler.eq_ignore_ascii_case("defaultMessageCallback") =>
                {
                    self.message_calls
                        .extend(t[..=end].iter().map(|s| s.to_string()));
                }
                [cmd, "(", target, ")"]
                    if cmd.eq_ignore_ascii_case("exec") && target.starts_with('"') =>
                {
                    let target = target[1..target.len() - 1].to_ascii_lowercase();
                    if FILES.contains(&target.as_str())
                        || (path == "scripts/tr2game.cs"
                            && matches!(
                                target.as_str(),
                                "scripts/tr2physics.cs" | "scripts/tr2items.cs"
                            ))
                        || (path == "scripts/tr2physics.cs" && super::tr2::armour_module(&target))
                        || (path == "scripts/tr2items.cs" && super::tr2::item_module(&target))
                    {
                        self.visit(&target, files)?;
                    }
                }
                [key, "[", index, "]", "=", expr @ ..]
                    if !exec_only
                        && key.starts_with('$')
                        && index
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
                {
                    let value = evaluate(expr, &self.globals);
                    self.globals
                        .insert(format!("{key}[{index}]").to_ascii_lowercase(), value);
                }
                [key, "=", expr @ ..] if !exec_only && key.starts_with('$') && key.len() > 1 => {
                    let value = evaluate(expr, &self.globals);
                    self.globals.insert(key.to_ascii_lowercase(), value);
                }
                _ => {}
            }
            t = &t[end + 1..];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> BTreeMap<String, Vec<u8>> {
        let mut files: BTreeMap<_, _> = FILES.iter().map(|s| (s.to_string(), Vec::new())).collect();
        files.insert(
            SERVER.into(),
            br#"
            function unused() { exec("scripts/player.cs"); }
            function CreateServer() {
                if (false) {exec("scripts/player.cs");}
                exec("scripts/serverAudio.cs");
                exec("scripts/environmentals.cs");
                exec("scripts/weather.cs");
                exec("scripts/power.cs");
                exec("scripts/staticShape.cs");
                exec("scripts/station.cs");
                exec("scripts/pack.cs");
                exec("scripts/deployables.cs");
                exec("scripts/damageTypes.cs");
                exec("scripts/projectiles.cs");
                exec("scripts/item.cs");
                exec("scripts/player.cs");
                exec("scripts/weapons.cs");
                exec("scripts/vehicles/vehicle_spec_fx.cs");
                exec("scripts/vehicles/serverVehicleHud.cs");
                exec("scripts/vehicles/vehicle_shrike.cs");
                exec("scripts/vehicles/vehicle_havoc.cs");
                exec("scripts/vehicles/vehicle_mpb.cs");
                exec("scripts/vehicles/vehicle_wildcat.cs");
                exec("scripts/vehicles/vehicle_tank.cs");
                exec("scripts/vehicles/vehicle_bomber.cs");
                exec("scripts/vehicles/vehicle.cs");
            }
            $base = -2;
        "#
            .to_vec(),
        );
        files.insert(
            FILES[1].into(),
            br#"
            $type::test = 3;
            $force = ($BASE + 5) * 2;
            datablock Profile(Parent) { scale[$Type::Test] = $force; };
        "#
            .to_vec(),
        );
        files.insert(
            FILES[2].into(),
            br#"
            exec("scripts/light_male.cs");
            exec("scripts/medium_male.cs");
            exec("scripts/heavy_male.cs");
            $force = $force + 1;
            function unused() { $force = 99; }
            datablock Body(Child) : Parent { speed = $force; unknown = $missing + 1; };
        "#
            .to_vec(),
        );
        files.insert(
            FILES[3].into(),
            br#"
            exec("scripts/weapons/Disc.cs");
            exec("scripts/weapons/chaingun.cs");
            exec("scripts/weapons/grenadeLauncher.cs");
            exec("scripts/weapons/mortar.cs");
            exec("scripts/weapons/blaster.cs");
            exec("scripts/weapons/plasma.cs");
            exec("scripts/weapons/sniperRifle.cs");
            exec("scripts/weapons/ELFGun.cs");
            exec("scripts/weapons/missileLauncher.cs");
            exec("scripts/weapons/flareGrenade.cs");
            exec("scripts/weapons/grenade.cs");
            exec("scripts/weapons/concussionGrenade.cs");
 exec("scripts/weapons/flashGrenade.cs");
 exec("scripts/weapons/cameraGrenade.cs");
 exec("scripts/weapons/mine.cs");
            exec("scripts/weapons/targetingLaser.cs");
            exec("scripts/weapons/shocklance.cs");
        "#
            .to_vec(),
        );
        files.insert(
            FILES[18].into(),
            br#"exec("scripts/packs/ammopack.cs"); exec("scripts/packs/cloakingpack.cs");
                exec("scripts/packs/energypack.cs"); exec("scripts/packs/repairpack.cs");
                exec("scripts/packs/shieldpack.cs"); exec("scripts/packs/satchelcharge.cs");
                exec("scripts/packs/sensorjammerpack.cs");"#
                .to_vec(),
        );
        files
    }
    #[test]
    fn hud_table_runs_only_selected_top_level_assignments() {
        use crate::script::runtime::{Fields, Program, Val};
        let mut defs = Definitions::default();
        defs.hud_table(
            r#"
            $WeaponsHudCount=1+2;
            $WeaponsHudData[2,"label"]="initial";
            function unused(){ $WeaponsHudData[2,"label"]="nested"; }
            $OtherHudCount=unsupported();
        "#,
            "Weapons",
            "init",
        )
        .unwrap();
        defs.callbacks(
            r#"function readHud(){ return $WeaponsHudData[$WeaponsHudCount-1,"label"]; }"#,
        )
        .unwrap();
        let mut fields = Fields::default();
        Program::load(&defs, "init")
            .unwrap()
            .run(&mut (), &mut fields, &[])
            .unwrap();
        assert_eq!(
            Program::load(&defs, "readHud")
                .unwrap()
                .run(&mut (), &mut fields, &[])
                .unwrap(),
            Some(Val::Text("initial".into()))
        );
    }

    #[test]
    fn only_selected_top_level_message_callbacks_are_registered() {
        use crate::script::runtime::{Native, Val};
        struct Listener(Vec<String>);
        impl Native for Listener {
            fn lookup(&self, name: &str) -> Result<Val, String> {
                Ok(Val::Text(name.into()))
            }
            fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
                let (None, "addmessagecallback", [Val::Text(msg), Val::Text(handler)]) =
                    (id, name, args)
                else {
                    return Err("unexpected registration".into());
                };
                self.0.push(format!("{msg} {handler}"));
                Ok(Val::Empty)
            }
        }
        let mut defs = Definitions::default();
        defs.selected_callbacks(
            r#"
            addMessageCallback('First',Pulse);
            addMessageCallback('Ignored',Unrelated);
            function later(){addMessageCallback('Nested',Pulse);}
            addMessageCallback('Second',PULSE);
        "#,
            &["pulse"],
        )
        .unwrap();
        let mut listener = Listener(Vec::new());
        defs.register_messages(&mut listener, &mut Default::default())
            .unwrap();
        assert_eq!(listener.0, ["First pulse", "Second pulse"]);
    }
    #[test]
    fn only_top_level_client_tones_are_loaded() {
        let mut defs = Definitions::default();
        defs.client_audio(
            br#"
          function other(){new AudioProfile(sLockedTone){filename="nested.wav";};}
          new AudioProfile(sLockedTone){filename="lock.wav";};
          new AudioProfile(sOther){filename="other.wav";};
        "#,
        )
        .unwrap();
        assert_eq!(defs.survey.blocks.len(), 1);
        assert_eq!(
            defs.survey.field("sLockedTone", "filename").unwrap(),
            &Value::Text("lock.wav".into())
        );
    }
    #[test]
    fn matching_audio_references_fold_case_but_conflicts_stay_ambiguous() {
        let mut files = fixture();
        files.insert(
            FILES[36].into(),
            br#"
          datablock AudioProfile(Switch){description=Close3D; filename="fx/one.wav";};
          datablock AudioProfile(Switch){description=Close3d; filename="fx/one.wav";};
          datablock AudioProfile(Other){description=Close3D; filename="fx/one.wav";};
          datablock AudioProfile(Other){description=Close3D; filename="fx/two.wav";};
        "#
            .to_vec(),
        );
        let d = Definitions::load(&files).unwrap();
        assert_eq!(d.survey.blocks["switch"].len(), 1);
        assert!(d.survey.field("Other", "filename").is_err());
        assert!(d.survey.field("Other", "description").is_ok());
    }
    #[test]
    fn literal_array_indices_load_without_evaluating_variable_names() {
        let mut files = fixture();
        files
            .get_mut(FILES[4])
            .unwrap()
            .extend_from_slice(b"\n$Max[Vehicle_A] = 4; $Max[%dynamic] = 8;");
        let d = Definitions::load(&files).unwrap();
        assert!(matches!(
            d.globals.get("$max[vehicle_a]"),
            Some(Value::Number(4.))
        ));
        assert!(!d.globals.contains_key("$max[%dynamic]"));
    }
    #[test]
    fn ordered_exec_and_globals() {
        let d = Definitions::load(&fixture()).unwrap();
        assert_eq!(
            d.order,
            [
                SERVER, FILES[13], FILES[14], FILES[15], FILES[16], FILES[17], FILES[20],
                FILES[18], FILES[22], FILES[23], FILES[21], FILES[19], FILES[24], FILES[25],
                FILES[26], FILES[27], FILES[1], FILES[7], FILES[28], FILES[2], FILES[8], FILES[9],
                FILES[10], FILES[3], FILES[5], FILES[4], FILES[6], FILES[11], FILES[12], FILES[29],
                FILES[30], FILES[31], FILES[34], FILES[35], FILES[36], FILES[37], FILES[38],
                FILES[39], FILES[40], FILES[33], FILES[32], FILES[42], FILES[49], FILES[43],
                FILES[44], FILES[45], FILES[46], FILES[47], FILES[48], FILES[41]
            ]
        );
        assert_eq!(
            d.survey.field("child", "scale[3]").unwrap(),
            &Value::Number(6.)
        );
        assert_eq!(
            d.survey.field("child", "speed").unwrap(),
            &Value::Number(7.)
        );
        assert!(matches!(
            d.survey.field("child", "unknown"),
            Ok(Value::Unresolved(_))
        ));
    }
    #[test]
    fn missing_or_recursive_exec_fails() {
        let mut files = fixture();
        files.remove(FILES[4]);
        assert!(Definitions::load(&files).err().unwrap().contains("missing"));
        files.insert(FILES[4].into(), br#"exec("scripts/weapons.cs");"#.to_vec());
        assert!(Definitions::load(&files)
            .err()
            .unwrap()
            .contains("recursive"));
    }
}
