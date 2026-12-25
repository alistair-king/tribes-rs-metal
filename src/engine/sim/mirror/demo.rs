//! What the stock Recordings screen asks of the engine. Its scripts do the
//! rest: the list, the HUD as it was at the start, the keys, pause and speed.
use crate::{
    engine::{
        sim::{
            methods::{add_rows, Row},
            space, Sim,
        },
        vm::{Level, Objects, Vm},
    },
    network::recording::{Recording, NEWEST},
};
use std::path::Path;

pub(in crate::engine::sim) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Vm<Sim> {
    /// Open the Recordings screen and start one that may lie anywhere.
    pub fn watch(&mut self, file: &Path) {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        self.files.lend(format!("recordings/{name}.rec"), file);
        self.set_global("Recording", &*name);
        self.eval_text(WATCH);
    }
    /// Back to the menu, with nothing left of the recorded server.
    pub(super) fn end_recording(&mut self) {
        self.host.stops = false;
        let Some(mirror) = self.host.mirror.take() else {
            // It is in use further up. The tick ends it.
            self.host.stops = self.host.mirrored;
            return;
        };
        for id in mirror.ghosts.into_values() {
            self.delete(id);
        }
        self.delete(mirror.server);
        for id in mirror.datablocks.into_values() {
            self.delete(id);
        }
        self.host.mirrored = false;
        self.host.targets.clear();
        self.host.space.forget_shapes();
        self.host.space.gravity = space::DEFAULT_GRAVITY;
        self.call("demoPlaybackComplete", &[]);
    }
}

const WATCH: &str = "
    function watchRecording() {
        Canvas.pushDialog(RecordingsDlg);
        for (%i = 0; %i < RecordingsDlgList.rowCount(); %i++)
            if (getField(RecordingsDlgList.getRowTextById(%i), 0) $= $Recording)
                RecordingsDlgList.setSelectedById(%i);
        StartSelectedDemo();
    }
    watchRecording();";

const CALLS: &[Row] = &[
    ("", "getDemoVersion", |_, _| NEWEST.into()),
    // Its version and its length in milliseconds.
    ("", "getDemoVersionLength", |vm, a| {
        let head = vm.files.read(&a[0]).ok();
        let head = head.and_then(|bytes| Recording::head(&bytes).ok());
        match head {
            Some((version, length)) => format!("{version}\t{length}").into(),
            None => "-1".into(),
        }
    }),
    ("", "playDemo", |vm, a| {
        if vm.host.mirrored || vm.host.find(super::SERVER).is_some() {
            return false.into();
        }
        let bytes = vm.files.read(&a[0]);
        let result = bytes.and_then(|bytes| vm.play_recording(&bytes));
        if let Err(reason) = &result {
            vm.print(Level::Error, format!("{}: {reason}", a[0]));
        }
        result.is_ok().into()
    }),
    ("", "stopDemoPlayback", |vm, _| {
        if vm.host.mirrored {
            vm.end_recording();
        }
        ().into()
    }),
    ("", "isPlayingDemo", |vm, _| vm.host.mirrored.into()),
    ("", "getDemoCurrentTime", |vm, _| {
        vm.host
            .mirror
            .as_ref()
            .map_or(0, |mirror| mirror.now)
            .into()
    }),
    ("", "isRecordingDemo", |_, _| false.into()),
];
