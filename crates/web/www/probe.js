// Does one job in a worker, or with the real page, and sends the answer to
// tests/browser.mjs.
const report = (text) => {
  document.getElementById("state").textContent = text.slice(0, 200);
  fetch("/result", { method: "POST", body: text });
};

// Give the page an installer as a player would, then remove the game. The
// answer is everything that the page said.
async function usePage() {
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
  page.getElementById("forget").click();
  await until("choose");
  return JSON.stringify(said);
}

if (new URLSearchParams(location.search).get("job") === "page") {
  usePage().then(report, (e) => report(`error ${e} ${e.stack}`));
} else {
  const worker = new Worker("probe-worker.js", { type: "module" });
  worker.onerror = (event) => report(`error ${event.message}`);
  worker.onmessage = (event) => report(event.data);
  worker.postMessage(location.search);
}
