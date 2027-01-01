// The player's own recordings, maps and mods on the start page.

const MEGABYTE = 1e6;
export const size = (bytes) =>
  bytes < MEGABYTE / 10 ? `${Math.ceil(bytes / 1000)} KB` : `${(bytes / MEGABYTE).toFixed(bytes < 1e7 ? 1 : 0)} MB`;

const TITLES = { recording: "Recordings", maps: "Maps", mod: "Mods", script: "Scripts" };
const WARNINGS = {
  recording: "The recording is only in this browser, unless you have a copy.",
  maps: "Recordings that need its maps can't be watched without it.",
  mod: "Its settings go too. Recordings made with it stay.",
  script: "The page keeps no copy.",
};

function element(name, text, more = {}) {
  return Object.assign(document.createElement(name), { textContent: text, ...more });
}

export class Shelf {
  // `send` tells the worker, and `watch` starts a recording.
  constructor(part, send, watch) {
    [this.part, this.send, this.watch] = [part, send, watch];
    this.mod = part("mods").querySelector("select");
    this.mod.onchange = () => localStorage.setItem("mod", this.mod.value);
    for (const input of part("shelf").querySelectorAll("input")) {
      input.onchange = () => {
        const files = [...input.files];
        // The same file may come again.
        input.value = "";
        this.choose(files);
      };
    }
    part("settings").onclick = () => send({ settings: true });
  }
  show(things) {
    const chosen = localStorage.getItem("mod") ?? "";
    const mods = things.filter((thing) => thing.sort === "mod").map(({ name }) => element("option", name, { value: name }));
    this.mod.replaceChildren(element("option", "None", { value: "" }), ...mods);
    this.mod.value = chosen;
    // It may have been removed.
    if (this.mod.selectedIndex < 0) this.mod.value = "";

    const list = this.part("things");
    list.replaceChildren();
    for (const [sort, title] of Object.entries(TITLES)) {
      const some = things.filter((thing) => thing.sort === sort && thing.own);
      if (some.length) list.append(element("h2", title), ...some.map((thing) => this.row(thing)));
    }
  }
  row({ sort, name, path, size: bytes, about, works }) {
    const row = element("div", "", { className: "thing" });
    const text = element("p", name);
    text.append(element("small", [about, size(bytes)].filter(Boolean).join(", ")));
    row.append(text);
    const button = (label, onclick, more) => {
      const made = element("button", label, { onclick, ...more });
      made.setAttribute("aria-label", `${label} ${name}`);
      row.append(made);
    };
    if (sort === "recording") {
      button("Watch", () => this.watch(path), { disabled: !works });
      button("Save", () => this.send({ take: path }), { className: "dark" });
    }
    const remove = () => confirm(`Remove ${name}? ${WARNINGS[sort]}`) && this.send({ remove: path });
    button("Remove", remove, { className: "dark" });
    return row;
  }

  // Each file is a parcel, and so is each folder with everything in it.
  choose(files) {
    const parcels = new Map();
    for (const file of files) {
      const path = file.webkitRelativePath || file.name;
      const name = path.split("/")[0];
      if (!parcels.has(name)) parcels.set(name, { name, files: [] });
      parcels.get(name).files.push({ path, file });
    }
    if (parcels.size) this.send({ parcels: [...parcels.values()] });
  }
  async drop(transfer) {
    // The list is empty as soon as this function waits.
    const entries = [...transfer.items].map((item) => item.webkitGetAsEntry?.()).filter(Boolean);
    const parcels = entries.map(async (entry) => ({ name: entry.name, files: await inside(entry, entry.name) }));
    if (parcels.length) this.send({ parcels: await Promise.all(parcels) });
  }
}

async function inside(entry, path) {
  if (entry.isFile) return [{ path, file: await new Promise((...both) => entry.file(...both)) }];
  const reader = entry.createReader();
  const files = [];
  // It gives a part of the folder each time.
  for (let some; (some = await new Promise((...both) => reader.readEntries(...both))).length; ) {
    for (const one of some) files.push(...(await inside(one, `${path}/${one.name}`)));
  }
  return files;
}
