// Does one job in a worker, or with the real page, and sends the answer to
// tests/browser.mjs.
const report = (text) => {
  document.getElementById("state").textContent = text.slice(0, 200);
  fetch("/result", { method: "POST", body: text });
};

// Colours and size of the canvas that shows a mission, or what went wrong.
async function look(page) {
  const state = page.getElementById("state");
  page.getElementById("look").click();
  while (state.textContent === "Loading…") await new Promise((later) => setTimeout(later, 20));
  page.defaultView.frameElement.style = "width: 700px; height: 450px";
  const canvas = page.querySelector("canvas");
  if (!canvas) return state.textContent;
  const wanted = () => [canvas.clientWidth, canvas.clientHeight].map((n) => Math.round(n * devicePixelRatio));
  let colours = 0;
  // The picture arrives some time after the size.
  for (let tries = 0; tries < 100; tries++) {
    await new Promise((later) => setTimeout(later, 50));
    if (canvas.width !== wanted()[0] || canvas.height !== wanted()[1]) continue;
    const flat = new OffscreenCanvas(canvas.width, canvas.height).getContext("2d");
    flat.drawImage(canvas, 0, 0);
    colours = new Set(new Uint32Array(flat.getImageData(0, 0, canvas.width, canvas.height).data.buffer)).size;
    if (colours > 1000) break;
  }
  const speed = page.getElementById("speed");
  while (!speed.textContent.startsWith(canvas.width)) await new Promise((later) => setTimeout(later, 50));
  return { colours, size: [canvas.width, canvas.height], wanted: wanted(), speed: speed.textContent };
}

// The real page. `until` waits for one of its parts, and `said` has everything
// that the page said by then.
async function openPage() {
  const frame = document.createElement("iframe");
  frame.src = "index.html";
  document.body.append(frame);
  await new Promise((loaded) => (frame.onload = loaded));
  const page = frame.contentDocument;
  const said = [];
  const until = async (id) => {
    while (page.getElementById(id).hidden) await new Promise((later) => setTimeout(later, 20));
    said.push(page.getElementById("state").textContent);
  };
  return { page, said, until };
}

// Give the page an installer as a player would, then remove the game. The
// answer is everything that the page said.
async function usePage() {
  const { page, said, until } = await openPage();
  const choose = async (blob) => {
    const files = new DataTransfer();
    files.items.add(new File([blob], "tribes2gsi.exe"));
    const input = page.querySelector("input");
    input.files = files.files;
    input.dispatchEvent(new Event("change"));
    await until("progress");
  };
  await until("choose");
  await choose(new Blob(["not an installer"]));
  await until("choose");
  await choose(await (await fetch("/installer")).blob());
  await until("forget");
  said.push(page.getElementById("progress").value);
  said.push(await look(page));
  page.getElementById("forget").click();
  await until("choose");
  return JSON.stringify(said);
}

// What the page says when it can't show a mission.
async function refusal() {
  const { page, until } = await openPage();
  await until("look");
  return JSON.stringify(await look(page));
}

const pages = { page: usePage, refusal };
const job = new URLSearchParams(location.search).get("job");
if (pages[job]) {
  pages[job]().then(report, (e) => report(`error ${e} ${e.stack}`));
} else {
  const worker = new Worker("probe-worker.js", { type: "module" });
  worker.onerror = (event) => report(`error ${event.message}`);
  worker.onmessage = (event) => report(event.data);
  worker.postMessage(location.search);
}
