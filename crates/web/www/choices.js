// What the player can switch on before the game starts. The browser remembers it.

export class Choices {
  // The address can switch something on as well: index.html?speed
  constructor(fields, address) {
    this.boxes = Object.fromEntries([...fields.querySelectorAll("input")].map((box) => [box.name, box]));
    for (const [name, box] of Object.entries(this.boxes)) {
      box.checked = address.has(name) || localStorage.getItem(name) === "yes";
      box.onchange = () => localStorage.setItem(name, box.checked ? "yes" : "no");
    }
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
