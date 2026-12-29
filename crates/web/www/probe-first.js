// Use the real page with the first game, like a player: tests/first.mjs.
import { hands, openPage, until, wait } from "./probe-hands.js";

// As the scripts of the time wrote it.
const SKI = `function Ski::start() { $Ski::on = true; Ski::jump(); }
function Ski::stop() { $Ski::on = false; }
function Ski::jump()
{
   if(!$Ski::on)
      return;
   postAction(2048, IDACTION_MOVEUP, 1);
   $Ski::count++;
   schedule("Ski::jump();", 0.05);
}
editActionMap("playMap.sae");
bindCommand(keyboard0, make, "space", TO, "Ski::start();");
bindCommand(keyboard0, break, "space", TO, "Ski::stop();");
`;

// A browser that is stopped at once forgets the last choice.
const address = (more = "") => `index.html?${more}${localStorage.getItem("game") ? "" : "&game=first"}`;

const steps = {
  // Bring the game while the page shows the other one.
  async bring() {
    const { frame, part, shows } = await openPage();
    const said = [];
    const put = async (blob, name) => {
      const files = new DataTransfer();
      files.items.add(new File([blob], name));
      const input = part("choose").querySelector("input");
      input.files = files.files;
      input.dispatchEvent(new Event("change"));
      await shows("progress");
    };
    const title = () => frame.contentDocument.title;
    await shows("choose");
    said.push(title());
    await put(new Blob(["no ZIP file"]), "wrong.zip");
    await shows("choose");
    said.push(title(), part("state").textContent);
    await put(await (await fetch("/installer")).blob(), "tribes_fullgame.zip");
    await until("the game", () => !part("play").hidden || !part("choose").hidden);
    said.push(part("state").textContent, `${part("progress").value}`);
    // The other game isn't there, and this one stays.
    const turn = (name) => part("games").querySelector(`[value=${name}]`).click();
    turn("second");
    await shows("choose");
    said.push(title());
    turn("first");
    await shows("play");
    said.push(title(), `${part("mods").hidden}`, `${part("hud").hidden}`);
    const background = frame.contentDocument.body.style.background;
    return { said, dressed: background.includes("blob:") };
  },

  // A new player goes through the menu into a match.
  async play(asked) {
    const result = {};
    const setting = asked.get("setting");
    const { frame, part, shows } = await openPage(address("speed"));
    const hand = hands(frame);
    const { page, view, ask, key, mouse, click } = hand;
    const press = async (code, name, milliseconds = 100) => {
      key("keydown", code, name);
      await wait(milliseconds);
      key("keyup", code, name);
    };
    // Places are those of a page of 960 by 600.
    const at = async (x, y) => {
      mouse("mousemove", { clientX: x, clientY: y });
      await wait(100);
      click({ clientX: x, clientY: y });
      await wait(300);
    };
    const has = (name) => ask(`isObject(${name});`).then((is) => is === "True");
    await shows("play");
    const hud = part("hud").querySelector("select");
    result.hud = [hud.options.length, hud.value];
    hud.value = "2";
    hud.dispatchEvent(new Event("change"));
    part("play").click();
    await until("a picture", () => page.querySelector("canvas.ready"));
    await until("the menu", () => has("MainMenuGui"));
    result.setting = await ask("strcat($pref::fromTheTest);");
    result.asksForLicence = !part("accept").hidden;
    if (!setting || setting === "one") {
      await at(398, 256);
      for (const letter of "Tester") key("keydown", `Key${letter.toUpperCase()}`, letter), key("keyup", `Key${letter.toUpperCase()}`, letter);
      await wait(200);
      await at(432, 388);
      result.name = await ask("strcat($PCFG::Name0);");
      await until("the setup", () => has("PlayerSetupGui"));
    }
    await ask('GuiLoadContentCtrl(MainWindow, "gui\\\\CreateServer.gui");');
    await wait(500);
    await at(840, 551);
    await until("the match", () => has("playGui"), 60);
    await until("the invitation", () => !part("invitation").hidden);
    hand.refuses = false;
    click();
    await until("the lock", () => hand.locked);
    // The next click ends the view of a spectator, and then the match begins.
    await wait(500);
    mouse("mousedown");
    await wait(100);
    mouse("mouseup");
    const player = "Client::getOwnedObject(Client::getFirst())";
    const place = async () => (await ask(`GameBase::getPosition(${player});`)).split(" ").map(Number);
    const far = (a, b) => Math.hypot(...[0, 1, 2].map((i) => a[i] - b[i]));
    await until("a body", async () => (await ask(`Player::isDead(${player});`)) !== "" && (await place()).length === 3);
    let before;
    // All wait until the match begins.
    await until("the first step", async () => {
      before = await place();
      await press("KeyW", "w", 500);
      return (result.walked = far(before, await place())) > 1;
    });
    await wait(1500);
    const turned = async () => Number((await ask(`GameBase::getRotation(${player});`)).split(" ")[2]);
    const looked = await turned();
    for (let i = 0; i < 20; i++) mouse("mousemove", { movementX: 10, movementY: 0 });
    await wait(200);
    result.turned = Math.abs((await turned()) - looked);

    const { audio, output } = view.game.sound();
    const ear = new view.AnalyserNode(audio);
    output.connect(ear);
    const samples = new Float32Array(ear.fftSize);
    let [loudest, highest] = [0, 0];
    before = await place();
    mouse("mousedown", { button: 2 });
    mouse("mousedown");
    for (let i = 0; i < 60; i++) {
      await wait(20);
      ear.getFloatTimeDomainData(samples);
      loudest = Math.max(loudest, ...samples.map(Math.abs));
      if (i % 10 === 9) highest = Math.max(highest, (await place())[2] - before[2]);
    }
    mouse("mouseup");
    mouse("mouseup", { button: 2 });
    Object.assign(result, { flew: highest, loudest, clips: view.game.sound().clips.size });
    result.hudPref = await ask("strcat($pref::HudSize);");
    await wait(1200);
    result.speed = part("speed").textContent;

    // The browser keeps the Escape that frees the mouse.
    hand.lock(null);
    result.lobby = await until("the lobby", () => has("LobbyGui"));
    await wait(300);
    result.freed = part("invitation").hidden;
    await ask(`$pref::fromTheTest = "${setting}";`);
    if (asked.get("leave") === "close") {
      view.dispatchEvent(new Event("beforeunload", { cancelable: true }));
      await wait(300);
      frame.remove();
      return result;
    }
    await ask("quit();");
    await until("a new page", () => frame.contentDocument !== page && part("play") && !part("play").hidden);
    result.title = frame.contentDocument.title;
    return result;
  },

  // Scripts, a recording, a map and the settings.
  async shelf(asked) {
    const result = {};
    const { frame, part, shows } = await openPage(address());
    const view = () => frame.contentWindow;
    const news = () => until("news", () => !part("shelf").hidden && part("news").textContent);
    const add = async (...files) => {
      view().game.shelf().choose(files);
      await until("the old news to go", () => !part("news").textContent);
      return news();
    };
    const rows = () => [...part("things").querySelectorAll(".thing")];
    const names = () => rows().map((row) => row.querySelector("p").firstChild.textContent);
    const press = (name, label) => {
      const row = rows().find((row) => row.querySelector("p").firstChild.textContent === name);
      [...row.querySelectorAll("button")].find((button) => button.textContent === label).click();
    };
    const inFolder = (text, path) => {
      const file = new File([text], path.split("/").pop());
      Object.defineProperty(file, "webkitRelativePath", { value: path });
      return file;
    };
    const visit = async (start, look) => {
      const hand = hands(frame);
      start();
      await until("a picture", () => hand.page.querySelector("canvas.ready"));
      const seen = await look(hand);
      await hand.ask("quit();");
      await until("a new page", () => frame.contentDocument !== hand.page && part("shelf") && !part("shelf").hidden);
      return seen;
    };
    await shows("shelf");
    result.scripts = await add(inFolder(SKI, "Ski/ski.cs"), new File(['exec("Ski\\\\ski.cs");'], "autoexec.cs"));
    result.recording = await add(new File([await (await fetch("/bring/one.rec")).blob()], "one.rec"));
    result.refused = await add(new File(["no"], "two.rec"), new File(["no"], "notes.txt"));
    result.maps = await add(new File([await (await fetch("/bring/map.zip")).blob()], "map.zip"));
    result.names = names();
    result.skis = await visit(
      () => part("play").click(),
      async ({ ask }) => {
        await until("the menu", async () => (await ask("isObject(MainMenuGui);")) === "True");
        await ask("Ski::start();");
        const skis = await until("jumps", async () => Number(await ask("strcat($Ski::count);")) > 3);
        await ask("Ski::stop();");
        result.map = await ask('File::findFirst("missions\\\\TestHill.dsc");');
        return skis;
      },
    );
    result.watched = await visit(
      () => press("one", "Watch"),
      async ({ ask }) => {
        await until("the recording", async () => (await ask("isObject(playGui);")) === "True");
        // It goes on, and is really that one.
        await wait(2000);
        return (await ask("isObject(playGui);")) + (await ask("strcat($PlayingDemo);"));
      },
    );

    let taken;
    view().HTMLAnchorElement.prototype.click = function () {
      taken = { name: this.download, blob: fetch(this.href).then((answer) => answer.blob()) };
    };
    part("settings").click();
    await until("the settings", () => taken);
    result.file = taken.name;
    const config = async () => {
      let folder = await navigator.storage.getDirectory();
      for (const name of ["first", "user", "base", "config"]) folder = await folder.getDirectoryHandle(name);
      return folder;
    };
    const read = async () => (await (await (await config()).getFileHandle("ClientPrefs.cs")).getFile()).text();
    const before = await read();
    await (await config()).removeEntry("ClientPrefs.cs");
    result.settings = await add(new File([await taken.blob], taken.name));
    result.same = before.length > 100 && before === (await read());

    view().confirm = () => true;
    while (rows().length) {
      const count = rows().length;
      press(names()[0], "Remove");
      await until("one less", () => rows().length === count - 1);
    }
    result.kept = (await read()) === before;
    return result;
  },
};
export const first = async (asked) => JSON.stringify(await steps[asked.get("step")](asked));
