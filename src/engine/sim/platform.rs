//! Calls about the machine, the build and online services that no longer
//! exist. Most have nothing to do here, but scripts expect an answer.
use super::{
    methods::{add_rows, Row},
    Sim,
};
use crate::engine::vm::Vm;

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
    for line in GLOBALS.lines().filter(|line| !line.starts_with('#')) {
        let (name, value) = line.split_once('\t').expect("a name and a value");
        vm.set_global(name, value);
    }
}
const GLOBALS: &str = include_str!("globals.tsv");

const CALLS: &[Row] = &[
    ("", "isDemo", |_, _| false.into()),
    ("", "isKoreanBuild", |_, _| false.into()),
    ("", "isT2UKBuild", |_, _| false.into()),
    // The login service has closed, so every login succeeds.
    ("", "WONServerLogin", |_, _| ().into()),
    ("", "WONLoginResult", |_, _| "OK\tLocal".into()),
    ("", "WONDisableFutureCalls", |_, _| ().into()),
    // So has the master server that listed games.
    ("", "startHeartbeat", |_, _| ().into()),
    ("", "stopHeartbeat", |_, _| ().into()),
    // Nothing can connect yet.
    ("", "setNetPort", |_, _| true.into()),
    ("", "allowConnections", |_, _| ().into()),
    ("", "disableCyclingConnections", |_, _| ().into()),
    ("", "setPureServer", |_, _| true.into()),
    ("", "WONGetAuthInfo", |_, _| "".into()),
    ("", "getIRCServerList", |_, _| "".into()),
    // There are no recordings, joysticks, force feedback or voice chat.
    ("", "isPlayingDemo", |_, _| false.into()),
    ("", "isJoystickDetected", |_, _| false.into()),
    ("", "enableJoystick", |_, _| false.into()),
    ("", "disableJoystick", |_, _| ().into()),
    ("", "getJoystickAxes", |_, _| "".into()),
    ("", "enableImmersion", |_, _| ().into()),
    ("GameConnection", "listenEnabled", |_, _| false.into()),
    ("GameConnection", "setVoiceChannels", |_, _| ().into()),
    ("GameConnection", "setVoiceDecodingMask", |_, _| ().into()),
    ("GameConnection", "setVoiceEncodingLevel", |_, _| ().into()),
    // The window decides about keys and mouse, and textures are always whole.
    ("", "activateDirectInput", |_, _| ().into()),
    ("", "deactivateDirectInput", |_, _| ().into()),
    ("", "lockMouse", |_, _| ().into()),
    ("", "videoSetGammaCorrection", |_, _| ().into()),
    ("", "setOpenGLAnisotropy", |_, _| ().into()),
    ("", "setOpenGLMipReduction", |_, _| ().into()),
    ("", "setOpenGLSkyMipReduction", |_, _| ().into()),
    ("", "setOpenGLInteriorMipReduction", |_, _| ().into()),
    ("", "setOpenGLTextureCompressionHint", |_, _| ().into()),
    ("", "setShadowDetailLevel", |_, _| ().into()),
    // Windows features, logging and caches this engine does not have.
    ("", "cls", |_, _| ().into()),
    ("", "enableWinConsole", |_, _| ().into()),
    ("", "setLogMode", |_, _| ().into()),
    ("", "setEchoFileLoads", |_, _| ().into()),
    ("", "purgeResources", |_, _| ().into()),
    ("", "clearTextureHolds", |_, _| ().into()),
];
