// Does one job in a worker, or with the real page, and sends the answer to
// tests/browser.mjs.
const asked = new URLSearchParams(location.search);
const job = asked.get("job");
// A person opened this page, and nobody closes the browser after a job.
const byHand = asked.has("hand");
const state = (text) => (document.getElementById("state").textContent = text.slice(0, 200));
const report = async (text) => {
  state(text);
  await fetch("/result", { method: "POST", body: text });
  // After the last job this browser must not take those of another one.
  if (byHand && job !== "clean") await goOn();
};
// The server may be gone for a while between two tests.
async function goOn() {
  for (;;) {
    const page = await fetch("/next").then((answer) => answer.text(), () => "");
    if (page) return location.replace(page);
    await wait(500);
  }
}

const wait = (milliseconds) => new Promise((later) => setTimeout(later, milliseconds));
// Wait until something is true, or give up.
async function until(what, holds, seconds = 30) {
  for (const end = performance.now() + seconds * 1000; performance.now() < end; await wait(20)) {
    const value = await holds();
    if (value) return value;
  }
  throw new Error(`waited in vain for ${what}`);
}

// The real page. `shows` waits for one of its parts, and `said` has everything
// that the page said by then.
async function openPage(address = "index.html") {
  const frame = document.createElement("iframe");
  frame.style = "width: 960px; height: 600px";
  frame.src = address;
  document.body.append(frame);
  await new Promise((loaded) => (frame.onload = loaded));
  const said = [];
  const part = (id) => frame.contentDocument.getElementById(id);
  const shows = async (id) => {
    await until(id, () => part(id) && !part(id).hidden);
    said.push(part("state").textContent);
  };
  return { frame, part, said, shows };
}

// Give the page an installer as a player would, then remove the game. The
// answer is everything that the page said.
async function usePage() {
  const { frame, part, said, shows } = await openPage();
  const choose = async (blob) => {
    const files = new DataTransfer();
    files.items.add(new File([blob], "tribes2gsi.exe"));
    const input = frame.contentDocument.querySelector("input");
    input.files = files.files;
    input.dispatchEvent(new Event("change"));
    await shows("progress");
  };
  await shows("choose");
  await choose(new Blob(["not an installer"]));
  await shows("choose");
  await choose(await (await fetch("/installer")).blob());
  await shows("play");
  said.push(part("progress").value);
  part("forget").click();
  await shows("choose");
  return JSON.stringify(said);
}

// Start the game. The result is the length of the licence, if the page shows it.
async function begin(part) {
  part("play").click();
  await until("the licence or more", () => !part("accept").hidden || part("state").textContent !== "Loading…" || document.querySelector("iframe").contentDocument.querySelector("canvas"));
  if (part("accept").hidden) return 0;
  part("accept").click();
  return part("licence").textContent.length;
}

// What the page says when it can't show the game.
async function refusal() {
  const { part, shows } = await openPage();
  await shows("play");
  const licence = await begin(part);
  await until("a refusal", () => part("state").textContent !== "Loading…");
  return JSON.stringify({ licence, said: part("state").textContent });
}

// Play like a person, as far as a page can pretend to be one.
async function play() {
  const result = {};
  const { frame, part, shows } = await openPage("index.html?speed&options=-mission Katabatic CTF");
  const page = frame.contentDocument;
  const view = frame.contentWindow;
  // Only a real click may lock the mouse, so this only looks as if.
  let locked = null;
  const lock = (to) => {
    locked = to;
    page.dispatchEvent(new Event("pointerlockchange"));
  };
  Object.defineProperty(page, "pointerLockElement", { get: () => locked });
  page.hasFocus = () => true;
  page.exitPointerLock = () => lock(null);
  let refuses = true;
  view.HTMLCanvasElement.prototype.requestPointerLock = async function () {
    if (refuses) throw new Error("no click");
    lock(this);
  };
  // The same for the whole screen.
  let whole = null;
  const fill = (to) => {
    whole = to;
    page.dispatchEvent(new Event("fullscreenchange"));
  };
  Object.defineProperty(page, "fullscreenElement", { get: () => whole });
  page.documentElement.requestFullscreen = async () => fill(page.documentElement);
  const { worker, sound } = view.game;
  const ask = (script) =>
    new Promise((answer) => {
      const listen = ({ data }) => {
        if (data.answer === undefined) return;
        worker.removeEventListener("message", listen);
        answer(data.answer);
      };
      worker.addEventListener("message", listen);
      worker.postMessage({ ask: script });
    });
  const key = (type, code, key = "") => view.dispatchEvent(new view.KeyboardEvent(type, { code, key, cancelable: true }));
  const mouse = (type, options = {}) =>
    page.querySelector("canvas").dispatchEvent(new view.MouseEvent(type, { bubbles: true, cancelable: true, clientX: 480, clientY: 300, ...options }));
  const click = () => (mouse("mousedown"), mouse("mouseup"));

  await shows("play");
  if (byHand) {
    state("Please click anywhere above the game, so that it may make a noise.");
    await new Promise((clicked) => document.addEventListener("click", clicked, { once: true }));
  }
  const box = part("choices").querySelector("[name=fullscreen]");
  result.remembered = box.checked;
  if (!box.checked) box.click();
  await begin(part);
  await until("a picture", () => page.querySelector("canvas.ready"));
  result.filled = Boolean(whole);
  result.setting = await ask("return $pref::fromTheTest;");
  result.title = part("title").naturalWidth;

  await until("the invitation", () => !part("invitation").hidden);
  refuses = false;
  mouse("mousedown");
  await until("the lock", () => locked);
  result.invited = !part("invitation").hidden;
  // The first click puts the player into the game.
  await wait(3000);
  click();
  await until("the match", async () => (await ask("return $MatchStarted && isObject(LocalClientConnection.player);")) === "1");
  await wait(500);
  const player = "LocalClientConnection.player";
  const place = async () => (await ask(`return ${player}.getTransform();`)).split(" ").map(Number);
  const far = (a, b) => Math.hypot(...[0, 1, 2].map((i) => a[i] - b[i]));

  let before = await place();
  key("keydown", "KeyE", "e");
  await wait(1500);
  key("keyup", "KeyE", "e");
  result.walked = far(before, await place());
  // The way may have led over an edge. Whoever lands without a key held stops.
  await until("the player to stand", async () => {
    before = await place();
    await wait(500);
    return (result.stood = far(before, await place())) < 0.01;
  }, 10);
  for (let i = 0; i < 20; i++) mouse("mousemove", { movementX: 10, movementY: 0 });
  await wait(200);
  result.turned = Math.abs((await place())[6] - before[6]);
  // Jump, and listen for the steps and the jets as well.
  const { audio, output } = sound();
  const ear = new view.AnalyserNode(audio);
  output.connect(ear);
  const samples = new Float32Array(ear.fftSize);
  let loudest = 0;
  before = await place();
  key("keydown", "Space", " ");
  mouse("mousedown", { button: 2 });
  let highest = 0;
  for (let i = 0; i < 60; i++) {
    await wait(20);
    ear.getFloatTimeDomainData(samples);
    loudest = Math.max(loudest, ...samples.map(Math.abs));
    if (i % 10 === 9) highest = Math.max(highest, (await place())[2] - before[2]);
  }
  key("keyup", "Space", " ");
  mouse("mouseup", { button: 2 });
  Object.assign(result, { flew: highest, loudest, clips: sound().clips.size, audio: audio.state });
  result.speed = part("speed").textContent;

  // Some browsers free the mouse on Escape, leave the whole screen as well, and
  // say nothing about the key. The game must hear of it once.
  lock(null);
  fill(null);
  result.menu = await until("the menu", async () => (await ask("return Canvas.getContent().getName();")) === "LobbyGui");
  await wait(300);
  result.freed = part("invitation").hidden;
  const shown = () => ask("return Canvas.getContent().getName();");
  result.once = (await shown()) === "LobbyGui";
  // Back to the game. The click brings the mouse and the whole screen back.
  refuses = true;
  key("keydown", "Escape", "Escape");
  key("keyup", "Escape", "Escape");
  await until("the game", async () => (await shown()) === "PlayGui" && !part("invitation").hidden);
  refuses = false;
  mouse("mousedown");
  await until("both", () => locked && whole);
  // The same without an invitation, as after a click in the menu.
  await wait(300);
  lock(null);
  fill(null);
  await until("the menu again", async () => (await shown()) === "LobbyGui");
  await wait(300);
  key("keydown", "Escape", "Escape");
  key("keyup", "Escape", "Escape");
  result.back = await until("both again", () => Boolean(locked && whole));
  // No script saves this now. It has to survive both ways to leave.
  await ask(`$pref::fromTheTest = "${asked.get("setting")}";`);
  if (asked.get("leave") === "close") {
    view.dispatchEvent(new Event("beforeunload", { cancelable: true }));
    // As long as a quick person needs for the question of the browser.
    await wait(300);
    frame.remove();
    return JSON.stringify(result);
  }
  await ask("quit();");
  await until("a new page", () => frame.contentDocument !== page && part("play") && !part("play").hidden);
  return JSON.stringify(result);
}

// Bring files, use them, and take the settings along.
async function shelf() {
  const result = {};
  const { frame, part, shows } = await openPage();
  const view = () => frame.contentWindow;
  const bring = async (name) => new File([await (await fetch(`/bring/${name}`)).blob()], name);
  // The page tells what became of the files.
  const news = () => until("news", () => !part("shelf").hidden && part("news").textContent);
  const add = async (...files) => {
    const chosen = new DataTransfer();
    for (const file of files) chosen.items.add(file);
    const input = part("shelf").querySelector("input");
    input.files = chosen.files;
    input.dispatchEvent(new Event("change"));
    return news();
  };
  const rows = () => [...part("things").querySelectorAll(".thing")].map((row) => row.querySelector("p").textContent);
  const press = (row, label) => {
    const buttons = [...part("things").querySelectorAll(".thing")[row].querySelectorAll("button")];
    buttons.find((button) => button.textContent === label).click();
  };
  const ask = (script) =>
    new Promise((answer) => {
      const { worker } = view().game;
      worker.addEventListener("message", function listen({ data }) {
        if (data.answer === undefined) return;
        worker.removeEventListener("message", listen);
        answer(data.answer);
      });
      worker.postMessage({ ask: script });
    });
  // Start, look at something, and leave again.
  const visit = async (start, look) => {
    const page = frame.contentDocument;
    start();
    await until("the licence or a picture", () => !part("accept").hidden || page.querySelector("canvas.ready"));
    if (!part("accept").hidden) part("accept").click();
    await until("a picture", () => page.querySelector("canvas.ready"));
    const seen = await look();
    ask("quit();");
    await until("a new page", () => frame.contentDocument !== page && part("shelf") && !part("shelf").hidden);
    return seen;
  };

  await shows("shelf");
  result.added = await add(await bring("newmode.zip"), await bring("Pack.vl2"), new File(["no"], "notes.txt"));
  const script = await bring("fast.cs");
  Object.defineProperty(script, "webkitRelativePath", { value: "Fast/scripts/autoexec/fast.cs" });
  view().game.shelf().choose([script]);
  result.folder = await news();
  result.rows = rows();
  const mod = () => part("mods").querySelector("select");
  result.mods = [...mod().options].map((option) => option.value);
  mod().value = "Fast";
  mod().dispatchEvent(new Event("change"));
  result.paths = await visit(() => part("play").click(), () => ask("return getModPaths() SPC $Fast;"));
  result.chosen = mod().value;

  if (asked.has("recording")) {
    result.recording = (await add(await bring("one.rec"))) === "Added the recording one.";
    result.again = (await add(await bring("one.rec"))) === "Added the recording one.";
    result.names = rows().slice(0, 2).map((text) => text.split(/\d+:/)[0]);
    result.watched = await visit(
      () => press(0, "Watch"),
      () => until("the recording", async () => Number(await ask("return isPlayingDemo() * getDemoCurrentTime();")) > 1000),
    );
    for (let i = 0; i < 2; i++) {
      view().confirm = () => true;
      const count = rows().length;
      press(0, "Remove");
      await until("one less", () => rows().length === count - 1);
    }
  }

  // Take the settings, lose them, and bring them back.
  let taken;
  view().HTMLAnchorElement.prototype.click = function () {
    taken = { name: this.download, blob: fetch(this.href).then((answer) => answer.blob()) };
  };
  part("settings").click();
  await until("the settings", () => taken);
  const prefs = async () => {
    let folder = await navigator.storage.getDirectory();
    for (const name of ["user", "base", "prefs"]) folder = await folder.getDirectoryHandle(name);
    return folder;
  };
  const read = async () => (await (await (await prefs()).getFileHandle("clientPrefs.cs")).getFile()).text();
  const before = await read();
  await (await prefs()).removeEntry("clientPrefs.cs");
  result.settings = await add(new File([await taken.blob], taken.name));
  result.same = before.length > 100 && before === (await read());

  view().confirm = () => true;
  while (rows().length) {
    const count = rows().length;
    press(0, "Remove");
    await until("one less", () => rows().length === count - 1);
  }
  result.left = [...mod().options].map((option) => option.value);
  return JSON.stringify(result);
}

const pages = { page: usePage, refusal, play, shelf };
if (!job) {
  state("Waiting for a test…");
  goOn();
} else if (pages[job]) {
  pages[job]().then(report, (e) => report(`error ${e} ${e.stack}`));
} else {
  const worker = new Worker(new URL("probe-worker.js", import.meta.url), { type: "module" });
  worker.onerror = (event) => report(`error ${event.message}`);
  worker.onmessage = (event) => report(event.data);
  worker.postMessage(location.search);
}
