//! A look at a mission from a fixed place, the same on a Mac and in a browser.
use crate::probe::Probe;
use std::{io, path::Path};
use tribes_engine::{
    boot,
    sim::{scene::Scene, Sim},
    vm::Vm,
};
use tribes_frame::Feed;

/// Every mission has places for those who only watch.
const CAMERA: &str = r#"
    $camera = LocalClientConnection.camera;
    $camera.setFlyMode();
    $camera.setTransform(nameToID("MissionGroup/ObserverDropPoints").getObject(0).getTransform());
    LocalClientConnection.setControlObject($camera);
"#;

pub struct Sight {
    vm: Vm<Sim>,
    scene: Scene,
}
impl Sight {
    /// `user` has to be new.
    pub fn new(game: &Path, user: &Path, mission: &str) -> io::Result<Self> {
        let mut vm = Probe::start(game, user, mission, "0")?.vm;
        vm.eval_text(CAMERA);
        boot::run(&mut vm, boot::TICK);
        let scene = Scene::default();
        Ok(Self { vm, scene })
    }
    /// The mission stands still. Only what moves by itself, as clouds do, goes on.
    pub fn feed(&mut self, [width, height]: [u32; 2], seconds: f32) -> &mut Feed {
        let size = [width as f32, height as f32];
        let scene = &mut self.scene;
        scene.draw_after(&mut self.vm, 1., size, seconds, seconds);
        &mut self.scene.feed
    }
    /// The next feed has all pictures again, for a new renderer.
    pub fn reload(&mut self) {
        self.scene.reload();
    }
}
