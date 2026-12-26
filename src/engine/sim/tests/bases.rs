//! Power, stations, sensors and force fields of stock missions.
use super::{
    folder,
    play::{host_mode, press, ticks, wait_for_match, ME},
    *,
};

pub(super) fn join(name: &str, mission: &str) -> (Vm<Sim>, Folder) {
    join_mode(name, mission, "CTF")
}
pub(super) fn join_mode(name: &str, mission: &str, mode: &str) -> (Vm<Sim>, Folder) {
    let user = folder(name);
    let mut vm = host_mode(&user, mission, mode, &[]);
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    boot::run(&mut vm, 1000);
    vm.eval_text(&format!(
        "$me = {ME}; $client = LocalClientConnection;
         function every(%group, %class) {{
            for (%i = 0; %i < %group.getCount(); %i++) {{
               %o = %group.getObject(%i);
               if (%o.getClassName() $= SimGroup) every(%o, %class);
               else if (%o.getClassName() $= %class) {{ $all[$count] = %o; $count++; }}
            }}
         }}
         function list(%class) {{ $count = 0; every(MissionGroup, %class); }}
         function first(%kind, %team) {{
            for (%i = 0; %i < $count; %i++)
               if ($all[%i].getDatablock().getName() $= %kind && $all[%i].team == %team)
                  return $all[%i];
         }}
         list(StaticShape);"
    ));
    (vm, user)
}

pub(super) fn is_true(vm: &mut Vm<Sim>, code: &str) -> bool {
    &*vm.eval_text(&format!("return ({code}) ? 1 : 0;")) == "1"
}

#[test]
#[ignore = "requires the local installer"]
fn a_base_loses_and_regains_power() {
    let (mut vm, _user) = join("power", "Katabatic");
    vm.eval_text(
        "$station = first(StationInventory, 1); $main = first(GeneratorLarge, 1);
         function gens(%state, %level) {
            for (%i = 0; %i < $count; %i++)
               if ($all[%i].getDatablock().getName() $= GeneratorLarge && $all[%i].team == 1) {
                  $all[%i].setDamageLevel(%level); $all[%i].setDamageState(%state);
               }
         }",
    );
    assert!(is_true(&mut vm, "$station.isPowered()"));
    // Two generators feed this base, so one is not enough.
    vm.eval_text("$main.setDamageLevel(10); $main.setDamageState(Destroyed);");
    assert!(is_true(&mut vm, "$station.isPowered()"));
    vm.eval_text("gens(Destroyed, 10);");
    ticks(&mut vm, 10);
    assert!(!is_true(&mut vm, "$station.isPowered()"));
    // A station without power lets nobody in.
    vm.eval_text("$me.setTransform($station.trigger.getTransform());");
    ticks(&mut vm, 10);
    assert!(!is_true(&mut vm, "$station.triggeredBy == $me"));
    vm.eval_text("$me.setTransform(\"0 0 300\"); gens(Enabled, 0);");
    ticks(&mut vm, 20);
    assert!(is_true(&mut vm, "$station.isPowered()"));
}

#[test]
#[ignore = "requires the local installer"]
fn an_inventory_station_repairs_and_resupplies() {
    let (mut vm, _user) = join("station", "Katabatic");
    vm.eval_text(
        "$station = first(StationInventory, 1);
         $me.setInventory(DiscAmmo, 1); $me.setDamageLevel(0.3);
         $me.setTransform($station.trigger.getTransform());",
    );
    ticks(&mut vm, 5);
    assert!(is_true(&mut vm, "$station.triggeredBy == $me"));
    assert!(is_true(&mut vm, "$me.getMountedImage($WeaponSlot) == 0"));
    ticks(&mut vm, 100);
    assert!(is_true(&mut vm, "$me.getInventory(DiscAmmo) > 1"));
    assert!(is_true(&mut vm, "$me.getDamageLevel() < 0.1"));
    vm.eval_text("$me.setTransform(\"0 0 300\");");
    ticks(&mut vm, 20);
    assert!(is_true(&mut vm, "$station.triggeredBy $= \"\""));
    assert!(is_true(&mut vm, "$me.getMountedImage($WeaponSlot) != 0"));
    assert!(is_true(&mut vm, "$me.getRepairRate() < 0.001"));
}

#[test]
#[ignore = "requires the local installer"]
fn base_fields_and_sensors_follow_the_power() {
    let (mut vm, _user) = join("fields", "Katabatic");
    vm.eval_text(
        "function has(%id) {
            for (%i = 0; %i < $count; %i++) if ($all[%i] == %id) return true;
            return false;
         }
         $sensor = first(SensorLargePulse, 2);
         list(ForceFieldBare); $field = $all[1];
         function through() {
            // This one lies flat.
            %c = getBoxCenter($field.getWorldBox());
            %hit = containerRayCast(vectorAdd(%c, \"0 0 3\"), vectorSub(%c, \"0 0 3\"),
                                    $TypeMasks::ForceFieldObjectType);
            return firstWord(%hit) != $field;
         }",
    );
    assert!(!is_true(&mut vm, "through()"));
    // A sensor sees whoever comes near in the open.
    vm.eval_text(
        "$me.setTransform(vectorAdd($sensor.getPosition(), \"0 40 60\"));
         function seen() { return isTargetVisible($me.getTarget(), 2); }",
    );
    ticks(&mut vm, 40);
    assert!(is_true(&mut vm, "seen()"));
    vm.eval_text(
        "$sensor.getGroup().updatePowerCount(-1);
         if ($field.getGroup() != $sensor.getGroup()) $field.getGroup().updatePowerCount(-1);",
    );
    ticks(&mut vm, 60);
    assert!(is_true(&mut vm, "through()"));
    vm.eval_text("$me.setTransform(vectorAdd($sensor.getPosition(), \"0 40 60\"));");
    ticks(&mut vm, 60);
    assert!(!is_true(&mut vm, "seen()"));
}
