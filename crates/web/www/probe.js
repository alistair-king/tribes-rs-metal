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
  await begin(part);
  await until("a picture", () => page.querySelector("canvas.ready"));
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
  await wait(1000);
  before = await place();
  await wait(500);
  result.stood = far(before, await place());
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

  // The browser frees the mouse on Escape and says nothing about the key.
  lock(null);
  result.menu = await until("the menu", async () => (await ask("return Canvas.getContent().getName();")) === "LobbyGui");
  await wait(300);
  result.freed = part("invitation").hidden;
  await ask('$pref::fromTheTest = "kept"; export("$pref::*", "prefs/ClientPrefs.cs", false);');
  // Time for the page to put the file away.
  await wait(3000);
  await ask("quit();");
  await until("a new page", () => frame.contentDocument !== page && part("play") && !part("play").hidden);
  return JSON.stringify(result);
}

const pages = { page: usePage, refusal, play };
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
