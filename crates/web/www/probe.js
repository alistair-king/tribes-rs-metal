// Runs a match in a worker and sends what it told to tests/probe.mjs.
const worker = new Worker("probe-worker.js", { type: "module" });
const report = (text) => {
  document.getElementById("state").textContent = text.slice(0, 200);
  fetch("/result", { method: "POST", body: text });
};
worker.onerror = (event) => report(`error ${event.message}`);
worker.onmessage = (event) => report(event.data);
worker.postMessage(location.search);
