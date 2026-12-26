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
    /// Back to the menu, with nothing left of the recorded or real server.
    pub(in crate::engine::sim) fn end_mirror(&mut self) {
        self.host.stops = false;
        let Some(mirror) = self.host.mirror.take() else {
            // It is in use further up. The tick ends it.
            self.host.stops = self.host.mirrored;
            return;
        };
        for id in mirror.ghosts.into_values() {
            self.delete(id);
        }
        for id in mirror.datablocks.into_values() {
            self.delete(id);
        }
        let online = matches!(mirror.source, super::Source::Online(_));
        if let super::Source::Online(online) = &mirror.source {
            online.peer.leave(&self.host.net, "");
        }
        self.host.outbox.clear();
        self.host.mirrored = false;
        self.delete(mirror.server);
        self.host.targets.clear();
        self.host.space.forget_shapes();
        self.host.space.gravity = space::DEFAULT_GRAVITY;
        if !online {
            self.call("demoPlaybackComplete", &[]);
        }
    }
}

const WATCH: &str = "
    function watchRecording() {
        // Nobody needs a warrior to watch.
        Canvas.popDialog(NewWarriorDlg);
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
            vm.end_mirror();
        }
        ().into()
    }),
    ("", "isPlayingDemo", |vm, _| {
        let source = vm.host.mirror.as_ref().map(|mirror| &mirror.source);
        matches!(source, Some(super::Source::Recording { .. })).into()
    }),
    ("", "getDemoCurrentTime", |vm, _| {
        vm.host
            .mirror
            .as_ref()
            .map_or(0, |mirror| mirror.now)
            .into()
    }),
    ("", "startRecord", |vm, a| {
        vm.start_recording(&a[0]);
        ().into()
    }),
    ("", "stopRecord", |vm, _| {
        vm.stop_recording();
        ().into()
    }),
    ("", "isRecordingDemo", |vm, _| {
        vm.host.recorder.is_some().into()
    }),
];
