// What the player can switch on before the game starts. The browser remembers it.

export class Choices {
  // The address can switch something on as well: index.html?speed
  constructor(fields, address) {
    // How large the display of the first game is, by its number.
    this.hud = fields.querySelector("select");
    this.hud.onchange = () => localStorage.setItem("hud", this.hud.value);
    this.boxes = Object.fromEntries([...fields.querySelectorAll("input")].map((box) => [box.name, box]));
    for (const [name, box] of Object.entries(this.boxes)) {
      box.checked = address.has(name) || localStorage.getItem(name) === "yes";
      box.onchange = () => localStorage.setItem(name, box.checked ? "yes" : "no");
    }
  }
  showHuds(names) {
    this.hud.replaceChildren(...names.map((name, i) => new Option(name, i)));
    this.hud.value = localStorage.getItem("hud") ?? 0;
    if (this.hud.selectedIndex < 0) this.hud.value = 0;
  }
  has(name) {
    return this.boxes[name].checked;
  }
}

// Only works shortly after a click.
export async function fillScreen() {
  if (document.fullscreenElement) return;
  try {
    // Escape is a key of the game. Firefox and Safari leave it to the page with
    // `keyboardLock`, and Chrome with `lock`. Holding it still leads out.
    await document.documentElement.requestFullscreen({ navigationUI: "hide", keyboardLock: "browser" });
    await navigator.keyboard?.lock?.(["Escape"]);
  } catch (e) {
    console.warn(`Full screen: ${e.message}`);
  }
}
