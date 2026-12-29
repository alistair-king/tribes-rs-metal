// What the tests of both games do on the real page, as far as a page can pretend
// to be a person.
export const wait = (milliseconds) => new Promise((later) => setTimeout(later, milliseconds));
// Wait until something is true, or give up. A game that has stopped answers no
// more.
export async function until(what, holds, seconds = 30) {
  for (const end = performance.now() + seconds * 1000; performance.now() < end; await wait(20)) {
    const value = await Promise.race([holds(), wait(end - performance.now())]);
    if (value) return value;
  }
  const said = document.querySelector("iframe")?.contentDocument?.getElementById("state")?.textContent;
  throw new Error(`waited in vain for ${what}, and the page says: ${said} ${mistakes.join(" ")}`);
}

// Why games have stopped.
const mistakes = [];

// The real page. `shows` waits for one of its parts, and `said` has everything
// that the page said by then.
export async function openPage(address = "index.html") {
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

// Run a script in the game, as its console does.
export const asking = (worker) => (script) =>
  new Promise((answer) => {
    worker.addEventListener("message", function listen({ data }) {
      if (data.answer === undefined) return;
      worker.removeEventListener("message", listen);
      answer(data.answer);
    });
    worker.postMessage({ ask: script });
  });

// Keys and the mouse. Only a real click may lock the mouse or fill the screen,
// so this only looks as if.
export function hands(frame) {
  const page = frame.contentDocument;
  const view = frame.contentWindow;
  const hand = { page, view, locked: null, whole: null, refuses: true };
  hand.lock = (to) => {
    hand.locked = to;
    page.dispatchEvent(new Event("pointerlockchange"));
  };
  Object.defineProperty(page, "pointerLockElement", { get: () => hand.locked });
  page.hasFocus = () => true;
  page.exitPointerLock = () => hand.lock(null);
  view.HTMLCanvasElement.prototype.requestPointerLock = async function () {
    if (hand.refuses) throw new Error("no click");
    hand.lock(this);
  };
  hand.fill = (to) => {
    hand.whole = to;
    page.dispatchEvent(new Event("fullscreenchange"));
  };
  Object.defineProperty(page, "fullscreenElement", { get: () => hand.whole });
  page.documentElement.requestFullscreen = async () => hand.fill(page.documentElement);
  view.game.worker().addEventListener("message", ({ data }) => data.stopped && mistakes.push(data.stopped));
  hand.ask = (script) => asking(view.game.worker())(script);
  hand.key = (type, code, key = "") => view.dispatchEvent(new view.KeyboardEvent(type, { code, key, cancelable: true }));
  hand.mouse = (type, options = {}) =>
    page.querySelector("canvas").dispatchEvent(new view.MouseEvent(type, { bubbles: true, cancelable: true, clientX: 480, clientY: 300, ...options }));
  hand.click = (at = {}) => (hand.mouse("mousedown", at), hand.mouse("mouseup", at));
  return hand;
}
