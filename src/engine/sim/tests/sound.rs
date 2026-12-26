//! What can be heard, checked by the lists that go to the speakers.
use super::play::{join, press, ticks, ME};
use crate::engine::{
    draw,
    sim::{scene::Scene, sound::ears::Ears, Sim},
    speaker::{Echo, Speaker},
    vm::Vm,
};

/// Handles of the voices that play a clip with this in its file name.
fn playing(vm: &Vm<Sim>, name: &str) -> usize {
    vm.playing()
        .iter()
        .filter(|file| file.contains(name))
        .count()
}

#[test]
#[ignore = "requires the local installer"]
fn scripts_play_sounds() {
    let (mut vm, _user) = join("sounds");
    let run = |vm: &mut Vm<Sim>, text: &str| vm.eval_text(text).to_string();
    run(&mut vm, "alxStopAll(); alxListenerf(AL_GAIN_LINEAR, 1);");
    let length = run(&mut vm, "return alxGetWaveLen(\"fx/misc/shieldh1.wav\");");
    assert!(length.parse::<u32>().unwrap() > 500, "{length}");
    assert_eq!(run(&mut vm, "return alxGetWaveLen(\"no/such.wav\");"), "0");
    let handle = run(&mut vm, "return $h = alxPlay(sButtonDown, 0, 0, 0);");
    assert_ne!(handle, "0");
    run(&mut vm, "alxStop($h);");
    assert_eq!(playing(&vm, "button"), 0);
    // A source waits for its start.
    run(
        &mut vm,
        "$h = alxCreateSource(AudioGui, \"fx/misc/shieldh1.wav\");",
    );
    let (mut ears, mut to) = (Ears::default(), Speaker::default());
    ears.listen(&mut vm, None, &mut to);
    assert_eq!(to.voices.len(), 0);
    run(&mut vm, "alxPlay($h); alxSetChannelVolume(2, 0.5);");
    ears.listen(&mut vm, None, &mut to);
    assert_eq!((to.voices.len(), to.new_clips.len()), (1, 1));
    let loud = to.voices[0].gain;
    run(&mut vm, "alxListenerf(AL_GAIN_LINEAR, 0.5);");
    ears.listen(&mut vm, None, &mut to);
    assert!((to.voices[0].gain - loud / 2.).abs() < 1e-4);
    // It ends by itself.
    ticks(&mut vm, length.parse::<u32>().unwrap() / 32 + 2);
    assert_eq!(playing(&vm, "shieldh1"), 0, "{:?}", vm.playing());
}

#[test]
#[ignore = "requires the local installer"]
fn sounds_fade_with_distance_and_have_a_side() {
    let (mut vm, _user) = join("fade");
    vm.eval_text("alxStopAll();");
    let player: u32 = vm.eval_text(&format!("return {ME};")).parse().unwrap();
    let eye = vm.eye(player);
    let [x, y, z] = eye.position;
    let right = eye.rotation.map(|row| row[0]);
    let hear = |vm: &mut Vm<Sim>, far: f32| {
        let at = format!("{} {} {}", x + right[0] * far, y + right[1] * far, z);
        vm.eval_text(&format!(
            "alxStopAll();
             if (!isObject(TestSound)) {{
                 new AudioDescription(TestWay) {{ volume = 1; is3D = true; minDistance = 10; maxDistance = 110; type = 3; }};
                 new AudioProfile(TestSound) {{ filename = \"fx/misc/shieldh1.wav\"; description = TestWay; }};
             }}
             alxPlay(TestSound, \"{at}\");"
        ));
        let mut to = Speaker::default();
        Ears::default().listen(vm, Some(eye), &mut to);
        to.voices.first().map(|voice| (voice.gain, voice.pan))
    };
    vm.eval_text("alxSetChannelVolume(3, 1); alxListenerf(AL_GAIN_LINEAR, 1);");
    let (near, side) = hear(&mut vm, 5.).unwrap();
    assert!((near - 1.).abs() < 1e-3 && side > 0.9, "{near} {side}");
    let (middle, side) = hear(&mut vm, -60.).unwrap();
    assert!(
        (middle - 0.5).abs() < 0.02 && side < -0.9,
        "{middle} {side}"
    );
    assert_eq!(hear(&mut vm, 120.), None);
}

#[test]
#[ignore = "requires the local installer"]
fn weapons_steps_and_buildings_are_heard() {
    let (mut vm, _user) = join("noises");
    vm.eval_text("alxStopAll();");
    // A disc hums while it flies and ends with a bang.
    vm.eval_text(&format!(
        "$me = {ME}; $me.setInventory(Disc, 1); $me.setInventory(DiscAmmo, 10); $me.use(Disc);"
    ));
    ticks(&mut vm, 60);
    press(&mut vm, "mouse", "button0");
    let mut heard = [false; 3];
    for _ in 0..200 {
        ticks(&mut vm, 1);
        for (heard, name) in
            heard
                .iter_mut()
                .zip(["spinfusor_fire", "spinfusor_projectile", "spinfusor_impact"])
        {
            *heard |= vm
                .playing()
                .iter()
                .any(|file| file.to_ascii_lowercase().contains(name));
        }
    }
    assert_eq!(heard, [true; 3], "{:?}", vm.playing());
    // Steps on snow or in a building, one foot after the other.
    vm.eval_text("$mvForwardAction = 1;");
    let mut steps = std::collections::BTreeSet::new();
    for _ in 0..90 {
        ticks(&mut vm, 1);
        steps.extend(
            vm.playing()
                .iter()
                .filter(|f| f.contains("armor/"))
                .cloned(),
        );
    }
    assert!(steps.len() >= 2, "{steps:?}");
}

#[test]
#[ignore = "requires the local installer"]
fn the_mixer_plays_a_match() {
    let (mut vm, _user) = join("mixer");
    vm.eval_text("alxPlayMusic(\"base\\\\music\\\\ice.mp3\"); alxPlay(sButtonDown, 0, 0, 0);");
    let mut scene = Scene::default();
    scene.draw(&mut vm, 1., [640., 400.], 0.1);
    let speaker = &scene.feed.speaker;
    assert!(!speaker.voices.is_empty());
    assert!(speaker.music.track.len() > 100_000);
    let wanted = speaker.voices.len() as i32;
    if let Some(playing) = draw::check_sound(&mut scene.feed) {
        assert_eq!(playing, wanted);
    } else {
        eprintln!("no sound device");
    }
    // The next picture sends no file twice.
    scene.draw(&mut vm, 1., [640., 400.], 0.1);
    assert!(scene.feed.speaker.music.track.is_empty());
    assert!(scene.feed.speaker.new_clips.is_empty());
    vm.eval_text("function finishedMusicStream(%stopped) { $ended = %stopped; }");
    vm.end_music();
    assert_eq!(&*vm.global("ended"), "false");
}

/// Every clip of the game can be read, and most of its files are plain.
#[test]
#[ignore = "requires the local installer"]
fn every_profile_has_a_usable_clip() {
    let (mut vm, _user) = join("clips");
    let profiles: Vec<_> = vm
        .host
        .ids()
        .filter(|id| vm.host.is_a(*id, "AudioProfile"))
        .collect();
    let mut missing = Vec::new();
    for id in &profiles {
        let file = vm.host.text(*id, "filename");
        if vm
            .eval_text(&format!("return alxGetWaveLen(\"{file}\");"))
            .as_ref()
            == "0"
        {
            missing.push(file);
        }
    }
    eprintln!("{} profiles, without a clip: {missing:?}", profiles.len());
    assert!(profiles.len() > 300 && missing.len() < profiles.len() / 20);
    assert_eq!(Echo::default().water, 0.);
}
