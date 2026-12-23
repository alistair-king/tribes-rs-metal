//! Local keyboard radio for the desktop player and recording viewer.
use super::hud::panel::pair;
use super::score::panel::{field_tiles, Style, HEIGHT, WIDTH};
use super::{
    chat, lex, Definitions, Fields, Native, Program,
    Val::{self, *},
};
use crate::{settings::equipment::gui_fields, Inventory};
use std::collections::BTreeMap;
const HUD: u32 = 1;
const ROOT: u32 = 2;
const CLIENT: u32 = 3;
const DIALOG: u32 = 4;

#[derive(Default)]
struct Host {
    tags: chat::Queue,
    next: u32,
    items: BTreeMap<u32, BTreeMap<String, Val>>,
    rows: Vec<BTreeMap<String, Val>>,
    keys: BTreeMap<u32, Vec<u8>>,
    command: Option<Val>,
    clip: Option<String>,
    caption: Option<Vec<Val>>,
}
impl Native for Host {
    fn lookup(&self, k: &str) -> Result<Val, String> {
        if matches!(k, "keyboard" | "escape" | "audioclosest3d") {
            return Ok(Text(k.into()));
        }
        if k == "chatmenuhuddlg" {
            return Ok(Object(DIALOG));
        }
        if k.starts_with("$chattable[") {
            Ok(Empty)
        } else {
            Err(format!("unknown voice global {k}"))
        }
    }
    fn field(&self, o: &Val, k: &str) -> Result<Val, String> {
        match (o, k) {
            (Object(CLIENT), "player" | "target" | "team") => Ok(Num(1.)),
            (Object(CLIENT), "name") => Ok(Text("Player".into())),
            (Object(id), _) => self
                .items
                .get(id)
                .and_then(|m| m.get(k))
                .cloned()
                .ok_or_else(|| format!("unknown voice field {id}.{k}")),
            _ => Err(format!("unknown voice field {o:?}.{k}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        self.next += 1;
        let fields = fields
            .into_iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v))
            .collect();
        match class.text()?.to_ascii_lowercase().as_str() {
            "actionmap" => {}
            "cannedchatitem" => {
                self.items.insert(self.next, fields);
            }
            "guitextctrl" => self.rows.push(fields),
            _ => return Err(format!("unknown voice object {class:?}")),
        }
        Ok(Object(self.next))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(map), "bindcmd", [_, Text(key), _, _]) => {
                if let [letter] = key.as_bytes() {
                    self.keys
                        .entry(map)
                        .or_default()
                        .push(letter.to_ascii_uppercase());
                }
            }
            (None, "restwords", [Text(v)]) => {
                return Ok(Text(v.split_once(' ').map_or("", |p| p.1).into()))
            }
            (None, "isobject", [v]) => return Ok(Num(matches!(v, Object(_)) as u8 as f32)),
            (None, "addtaggedstring", [Text(tag)]) if tag.starts_with("Chat") => {
                return Ok(self.tags.intern(tag))
            }
            (None, "gettaggedstring", [Text(tag)]) => return self.tags.resolve(tag),
            (None, "addtaggedstring", [v]) => return Ok(v.clone()),
            (None, "commandtoserver", [Text(cmd), Text(tag), _])
                if cmd.eq_ignore_ascii_case("CannedChat") =>
            {
                self.command = Some(self.tags.intern(tag))
            }
            (
                None,
                "cannedchatmessageteam" | "cannedchatmessageall",
                [.., template, player, Text(msg), keys],
            ) => {
                self.caption = Some(vec![
                    Num(CLIENT as f32),
                    template.clone(),
                    player.clone(),
                    Text(msg.clone()),
                    keys.clone(),
                    Text("Male1".into()),
                    Num(1.),
                ]);
                self.clip = msg.split_once("~w").map(|p| p.1.into());
            }
            // Local preview only. No network or AI task is issued by this host.
            (None, "playtargetaudio", [_, Text(clip), ..]) => self.clip = Some(clip.clone()),
            (
                None,
                "cannedchatitems.add"
                | "chatmenulist.add"
                | "canvas.popdialog"
                | "chatmenuhuddlg.setvisible"
                | "processchatitemcallbacks"
                | "servercmdplayanim"
                | "createvoiceservertask",
                _,
            )
            | (Some(_), "push" | "pop", _)
            | (Some(HUD), "add" | "remove", _) => {}
            _ => return Err(format!("unbound voice call {id:?} {name} {args:?}")),
        }
        Ok(Empty)
    }
}

struct Page {
    pixels: Vec<u8>,
    rect: [usize; 4],
    options: BTreeMap<u8, Choice>,
}
enum Choice {
    Menu(u32),
    Command(usize),
}
pub struct VoiceMenu {
    pub open_key: u8,
    pages: BTreeMap<u32, Page>,
    issue: Program,
    server: Program,
    host: Host,
    fields: Fields,
    clips: std::sync::Arc<BTreeMap<String, crate::audio::MessageClip>>,
}
pub enum Response<'a> {
    Menu(u32, [usize; 4], &'a [u8]),
    Play(&'a [u8]),
    Close,
}
impl VoiceMenu {
    fn command(&mut self, id: u32, index: usize) -> Result<&[u8], String> {
        self.host.command = None;
        self.host.clip = None;
        self.host.caption = None;
        self.fields.global("$CurrentChatMenu", Object(id));
        self.issue.run(
            &mut self.host,
            &mut self.fields,
            &[Object(id), Num(index as f32)],
        )?;
        let command = self.host.command.take().ok_or("missing voice command")?;
        self.server.run(
            &mut self.host,
            &mut self.fields,
            &[Object(CLIENT), command, Num(0.)],
        )?;
        let clip = self.host.clip.take().ok_or("missing voice clip")?;
        let path = format!("voice/male1/{}.wav", clip.to_ascii_lowercase());
        self.clips
            .get(&path)
            .and_then(|c| c.samples())
            .ok_or_else(|| format!("missing {path}"))
    }
    pub(crate) fn take_caption(&mut self) -> Option<Vec<Val>> {
        self.host.caption.take()
    }
    pub fn press(&mut self, current: u32, key: u8) -> Response<'_> {
        let key = key.to_ascii_uppercase();
        let id = if current == 0 && key == self.open_key.to_ascii_uppercase() {
            ROOT
        } else {
            match self.pages.get(&current).and_then(|p| p.options.get(&key)) {
                Some(Choice::Menu(id)) => *id,
                Some(Choice::Command(index)) => {
                    return match self.command(current, *index) {
                        Ok(clip) => Response::Play(clip),
                        Err(e) => {
                            eprintln!("Voice command: {e}");
                            Response::Close
                        }
                    }
                }
                None => return Response::Close,
            }
        };
        let p = &self.pages[&id];
        Response::Menu(id, p.rect, &p.pixels)
    }
    pub fn read(inv: &Inventory) -> Result<Self, String> {
        let files = &inv.resources;
        let source = |p: &str| {
            files
                .get(p)
                .map(|b| String::from_utf8_lossy(b))
                .ok_or_else(|| format!("missing {p}"))
        };
        let defaults = source("scripts/controldefaults.cs")?;
        let open_key =
            crate::script::controls::keyboard_binding(&lex(&defaults)?, "activateChatMenuHud")?;
        let mut defs = Definitions::default();
        let items = "scripts/cannedchatitems.cs";
        defs.selected_callbacks(&source(items)?, &["installChatItem"])?;
        chat::register(&mut defs, &files[items])?;
        defs.selected_callbacks(
            &source("scripts/chatmenuhud.cs")?,
            &[
                "startChatMenu",
                "endChatMenu",
                "addChat",
                "setChatMenu",
                "cancelChatMenu",
                "issueChatCmd",
                "serverCmdCannedChat",
            ],
        )?;
        let bindings = source("scripts/voicebinds.cs")?;
        let mut body = vec!["(", ")", "{"];
        body.extend(lex(&bindings)?);
        body.push("}");
        defs.register("buildVoiceMenu", &body);
        let mut host = Host {
            next: DIALOG,
            ..Default::default()
        };
        let mut f = Fields::default();
        f.global("$RootChatMenu", Object(ROOT));
        f.global("$CurrentChatMenu", Object(ROOT));
        f.global("$ChatMenuHudLineCount", Num(0.));
        f.put(ROOT, "optionCount", Num(0.));
        for entry in ["initChatIds", "registerChatItems", "buildVoiceMenu"] {
            Program::objects(&defs, entry, &[])?.run_with_budget(&mut host, &mut f, &[], 40000)?;
        }
        let show = Program::objects(
            &defs,
            "setChatMenu",
            &[("chatMenuHud", HUD, "ShellFieldCtrl")],
        )?;
        let issue = Program::objects(&defs, "issueChatCmd", &[])?;
        let server = Program::objects(&defs, "serverCmdCannedChat", &[])?;
        let gui = source("gui/huddlgs.gui")?;
        let gui = lex(&gui)?;
        let profiles = source("gui/guiprofiles.cs")?;
        let profiles = lex(&profiles)?;
        let [x, y] = pair(gui_fields(&gui, "ShellFieldCtrl", "ChatMenuHud")?(
            "position",
        )?)?;
        let mut styles = BTreeMap::new();
        let mut pages = BTreeMap::new();
        // Cache only the static HUD pages. Commands execute when selected.
        let mut todo = vec![(ROOT, "Root".to_owned())];
        while let Some((id, title)) = todo.pop() {
            host.rows.clear();
            show.run(&mut host, &mut f, &[Text(title), Object(id)])?;
            let [w, h] = pair(&f.get(HUD, "extent").ok_or("missing voice extent")?.text()?)?;
            let mut pixels = vec![0; WIDTH * HEIGHT * 4];
            field_tiles(
                files,
                &gui,
                &profiles,
                "ChatMenuHud",
                [0, 0, w, h],
                &mut pixels,
            )?;
            let mut options = BTreeMap::new();
            let keys = host.keys.get(&id).ok_or("missing voice bindings")?;
            if keys.len() + 1 != host.rows.len() {
                return Err("voice binding count mismatch".into());
            }
            for (index, row) in host.rows.iter().enumerate() {
                let profile = row["profile"].text()?;
                if !styles.contains_key(&profile) {
                    styles.insert(profile.clone(), Style::read(files, &profiles, &profile)?);
                }
                let [left, top] = pair(&row["position"].text()?)?;
                let [width, height] = pair(&row["extent"].text()?)?;
                let line = row["text"].text()?;
                styles[&profile].draw(
                    &mut pixels,
                    [left, top, width, height],
                    line.trim_start_matches(r"\c2"),
                )?;
                if index == 0 {
                    continue;
                }

                let choice = match f.get(id, &format!("command[{}]", index - 1)) {
                    Some(Object(child)) => {
                        let (_, title) = line
                            .trim()
                            .split_once(": ")
                            .ok_or("missing voice heading")?;
                        todo.push((*child, title.into()));
                        Choice::Menu(*child)
                    }
                    Some(Text(_)) => Choice::Command(index - 1),
                    v => return Err(format!("invalid voice binding {v:?}")),
                };
                if options.insert(keys[index - 1], choice).is_some() {
                    return Err(format!("duplicate binding {}", keys[index - 1] as char));
                }
            }
            let pixels = pixels
                .as_chunks::<{ WIDTH * 4 }>()
                .0
                .iter()
                .take(h)
                .flat_map(|row| row[..w * 4].iter().copied())
                .collect();
            pages.insert(
                id,
                Page {
                    rect: [x, y, w, h],
                    pixels,
                    options,
                },
            );
        }
        host.rows.clear();
        Ok(Self {
            open_key,
            issue,
            server,
            host,
            fields: f,
            pages,
            clips: inv.message_audio.clone(),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the local installer"]
    fn voice_commands() {
        let inv = Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut menu = VoiceMenu::read(&inv).unwrap();
        assert_eq!(menu.open_key, b'v');
        let mut todo = vec![(0, b'V')];
        let mut count = 0;
        while let Some((id, key)) = todo.pop() {
            match menu.press(id, key) {
                Response::Menu(page, [x, y, w, h], pixels) => {
                    assert_eq!([x, y, w], [8, 209, 170]);
                    assert_eq!(pixels.len(), 4 * w * h);
                    assert!(pixels.iter().any(|v| *v != 0));
                    todo.extend(menu.pages[&page].options.keys().map(|k| (page, *k)));
                }
                Response::Play(bytes) => {
                    assert!(bytes.starts_with(b"RIFF"));
                    count += 1;
                }
                Response::Close => panic!("missing voice {id} {}", key as char),
            }
        }
        assert_eq!((menu.pages.len(), count), (22, 148));
        for (keys, clip) in [
            ("vvy", "vqk.yes"),
            ("vbc", "bas.clear"),
            ("vgad", "gbl.woohoo"),
        ] {
            let mut current = 0;
            for key in keys.bytes() {
                match menu.press(current, key) {
                    Response::Menu(id, ..) => current = id,
                    Response::Play(bytes) => {
                        assert_eq!(
                            bytes,
                            inv.message_audio[&format!("voice/male1/{clip}.wav")]
                                .samples()
                                .unwrap()
                        );
                        current = 0;
                    }
                    _ => panic!("missing {keys}"),
                }
            }
            assert_eq!(current, 0);
        }
        assert!(matches!(menu.press(ROOT, 27), Response::Close));
        assert!(matches!(menu.press(ROOT, b'!'), Response::Close));
    }
}
