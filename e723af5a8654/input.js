// Keys and the mouse. `tell` passes the name of a method of `Player` and what
// it needs to the worker.

// As in crates/frame/src/platform.rs.
const held = (event) => (event.shiftKey ? 2 : 0) | (event.ctrlKey ? 4 : 0) | (event.altKey ? 8 : 0);
// Left, right and middle, where browsers count left, middle and right.
const BUTTONS = [0, 2, 1];

export class Input {
  // `invite` shows or hides a request to click, and `back` is for when the player
  // returns to the game.
  constructor(canvas, tell, invite, back) {
    [this.canvas, this.tell, this.invite, this.back] = [canvas, tell, invite, back];
    this.wanted = false;
    this.leaves = false;
    // When the page heard of the key, and when it had to guess.
    this.escaped = this.guessed = -Infinity;
    window.addEventListener("keydown", (event) => this.keyDown(event));
    window.addEventListener("keyup", (event) => tell("key", event.code, false, held(event)));
    window.addEventListener("blur", () => tell("release"));
    // The pointer may be above the invitation instead of the canvas.
    document.addEventListener("mousemove", (event) => this.move(event));
    document.addEventListener("mousedown", (event) => this.button(event, true));
    document.addEventListener("mouseup", (event) => this.button(event, false));
    document.addEventListener("contextmenu", (event) => event.preventDefault());
    document.addEventListener("wheel", (event) => this.wheel(event), { passive: false });
    document.addEventListener("pointerlockchange", () => this.lockChanged());
    document.addEventListener("fullscreenchange", () => document.fullscreenElement || this.escape());
    // Ctrl+W and the like are also keys of the game.
    window.addEventListener("beforeunload", (event) => this.leaves || event.preventDefault());
  }
  isLocked() {
    return document.pointerLockElement === this.canvas;
  }
  // The game wants the mouse to turn the view, or no longer does.
  async capture(wanted) {
    this.wanted = wanted;
    if (!wanted) {
      this.invite(false);
      if (this.isLocked()) document.exitPointerLock();
      return;
    }
    // Without a click shortly before, a browser may refuse. Firefox doesn't in
    // the full screen.
    try {
      await this.canvas.requestPointerLock();
    } catch {
      // `lockChanged` doesn't come then.
    }
    this.invite(this.wanted && !this.isLocked());
    if (this.isLocked()) this.back();
  }
  lockChanged() {
    const locked = this.isLocked();
    this.invite(this.wanted && !locked);
    if (locked && !this.wanted) document.exitPointerLock();
    // The browser keeps the Escape that frees the mouse. The game needs it too.
    if (!locked && this.wanted) this.escape();
  }
  // The browser took the key to free the mouse or to leave the whole screen. It
  // may do both at once, or tell about the key as well.
  escape() {
    const now = performance.now();
    if (!document.hasFocus() || now - Math.max(this.escaped, this.guessed) < 200) return;
    this.guessed = now;
    this.tell("key", "Escape", true, 0);
    this.tell("key", "Escape", false, 0);
  }
  keyDown(event) {
    // Those with Command belong to the browser, which also hides when other
    // keys go up while it is held.
    if (event.metaKey) return this.tell("release");
    event.preventDefault();
    if (event.code === "Escape") {
      this.escaped = performance.now();
      if (this.escaped - this.guessed < 200) return;
    }
    if (!event.repeat) this.tell("key", event.code, true, held(event));
    // Names of keys are longer than one character.
    if ([...event.key].length === 1) this.tell("text", event.key.codePointAt(0));
  }
  move(event) {
    if (this.isLocked()) return this.tell("turn", event.movementX, event.movementY);
    const { left, top, width, height } = this.canvas.getBoundingClientRect();
    this.tell("point", (event.clientX - left) / width, (event.clientY - top) / height);
  }
  button(event, down) {
    event.preventDefault();
    window.focus();
    // This click only gives the mouse back.
    if (down && this.wanted && !this.isLocked()) return this.capture(true);
    if (!this.isLocked()) this.move(event);
    const button = BUTTONS[event.button] ?? event.button;
    this.tell("button", button, down, held(event));
  }
  wheel(event) {
    event.preventDefault();
    if (event.deltaY) this.tell("wheel", -event.deltaY);
  }
}
