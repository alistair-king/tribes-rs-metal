// Serves target/web to a Firefox without a window, and gets answers from it.
import { spawn } from "node:child_process";
import { createReadStream, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";

const FIREFOX = process.env.FIREFOX ?? "/Applications/Firefox.app/Contents/MacOS/firefox";
const PATIENCE = 60_000;
// Without a window Firefox has no process for graphics, so WebGPU has to run in
// the main one. A normal Firefox doesn't need this.
// The profile remembers settings, so each start has to have all of them.
const settings = (webgpu, inMain) => `
user_pref("dom.webgpu.enabled", ${webgpu});
user_pref("dom.webgpu.allow-in-parent", ${inMain});
user_pref("layers.gpu-process.enabled", ${!inMain});
user_pref("media.volume_scale", "0.0");
user_pref("media.autoplay.default", 0);
user_pref("media.autoplay.blocking_policy", 0);
`;
const GRAPHICS = { yes: settings(true, true), "no card": settings(true, false), "no WebGPU": settings(false, false) };
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };

export function filesIn(folder) {
  return readdirSync(folder, { recursive: true }).flatMap((path) => {
    const about = statSync(join(folder, path));
    return about.isFile() ? [{ path, size: about.size, changed: Math.floor(about.mtimeMs) }] : [];
  });
}

// Half of the pictures took at most so long, and 95 of 100. The canvas is on
// no page, so this leaves out what the browser needs to show it.
export function told({ busy, between, card }) {
  const at = (times, part) => times.toSorted((a, b) => a - b)[Math.floor(times.length * part)].toFixed(1);
  const both = (times) => `${at(times, 0.5)} ms (95%: ${at(times, 0.95)}, longest ${at(times, 0.9999)})`;
  return `busy ${both(busy)}, between pictures ${both(between)}, ${card.toFixed(1)} ms each without a pause`;
}

// `profile` is the folder where Firefox keeps everything. `game` and `installer`
// are what the page may have. The result asks for one job after the other.
export async function start({ profile, game, installer, graphics = "yes" }) {
  writeFileSync(join(profile, "user.js"), GRAPHICS[graphics]);
  const files = game ? filesIn(game) : [];
  const known = new Set(files.map((file) => file.path));
  let asked = 0;
  let result;
  const server = createServer((request, response) => {
    asked++;
    const path = decodeURIComponent(new URL(request.url, "http://localhost").pathname);
    if (request.method === "POST" && path === "/result") {
      let text = "";
      request.setEncoding("utf8").on("data", (part) => (text += part));
      request.on("end", () => (response.end(), result.resolve(text)));
    } else if (path === "/files") {
      response.end(JSON.stringify(files));
    } else if (path === "/installer" && installer) {
      createReadStream(installer).pipe(response);
    } else if (path.startsWith("/game/") && known.has(path.slice(6))) {
      const [, start, end] = request.headers.range.match(/(\d+)-(\d+)/).map(Number);
      response.writeHead(206, { "Content-Length": end - start + 1 });
      createReadStream(join(game, path.slice(6)), { start, end }).pipe(response);
    } else {
      try {
        const body = readFileSync(join("target/web", normalize(path)));
        response.writeHead(200, { "Content-Type": TYPES[extname(path)] ?? "text/plain" }).end(body);
      } catch {
        response.writeHead(404).end();
      }
    }
  });
  // The storage of a browser belongs to one port.
  await new Promise((ready) => server.listen(start.port ?? 0, "127.0.0.1", ready));
  start.port = server.address().port;

  return {
    // Starts Firefox anew each time, so nothing is left in its memory.
    async ask(options) {
      result = Promise.withResolvers();
      asked = 0;
      let said = "";
      const page = `http://127.0.0.1:${start.port}/probe.html?${new URLSearchParams(options)}`;
      const browser = spawn(FIREFOX, ["--headless", "--no-remote", "--profile", profile, page], {
        stdio: ["ignore", "ignore", "pipe"],
      });
      browser.stderr.on("data", (text) => (said += text));
      const late = setTimeout(
        () => result.resolve(`error no answer after ${asked} requests: ${said}`),
        PATIENCE,
      );
      const answer = await result.promise;
      clearTimeout(late);
      browser.kill();
      await new Promise((gone) => (browser.exitCode === null ? browser.once("exit", gone) : gone()));
      if (answer.startsWith("error")) throw new Error(answer);
      return answer;
    },
    stop() {
      server.close();
      server.closeAllConnections();
    },
  };
}
