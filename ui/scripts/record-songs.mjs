// Records what the show draws a song with once M10's analysis and stems have landed (SH-10):
// the detail (sections with labels, events, the hook, vocal lines from the stems, the key's
// margin, tags), the mix waveform and the stem waveform of the songs named, for the UI's tests,
// the look book and mock mode. Run through scripts/record-ui-fixtures.
//
//   node scripts/record-songs.mjs --dj <path to dj> --music <dir> --stems <dir> --out <file> \
//     --song <name> [--song <name> ...]
//
// `--stems` holds each song's exact stems (`dj-fixtures --stems`), read by the `folder`
// separator. The engine runs twice in one state directory: the first run separates the stems
// behind a playing set; the second starts with them ready, so the vocal lines come from the
// vocal stem (they are taken when a set starts). Apple's activity analysis is off, so the
// recording is the same on every Mac.

import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";

function arg(name) {
  const i = process.argv.indexOf(name);
  if (i < 0 || !process.argv[i + 1]) throw new Error(`missing ${name}`);
  return process.argv[i + 1];
}
const songs = process.argv.flatMap((a, i) => (a === "--song" ? [process.argv[i + 1]] : []));
const dj = arg("--dj");
const music = arg("--music");
const stems = arg("--stems");
const out = arg("--out");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const token = randomBytes(32).toString("hex");
const authFetch = (url) => fetch(url, { headers: { Authorization: `Bearer ${token}` } });

async function serve(home, config) {
  const child = spawn(
    dj,
    [
      "serve",
      music,
      "--mock",
      "--models",
      join(home, "no-models"),
      "--config",
      config,
      "--listen",
      "127.0.0.1:0",
    ],
    {
      env: { ...process.env, DJ_HOME: home, DJ_API_TOKEN: token },
      stdio: ["ignore", "pipe", "inherit"],
    },
  );
  const lines = createInterface({ input: child.stdout });
  const base = await new Promise((resolve, reject) => {
    child.on("exit", (code) => reject(new Error(`dj exited with ${code}`)));
    lines.on("line", (line) => {
      const m = line.match(/^API on (http:\/\/[^/]+)\/v1\//);
      if (m) resolve(m[1]);
    });
  });
  const stop = async () => {
    child.kill("SIGINT");
    await new Promise((r) => child.once("exit", r));
  };
  return { base, stop };
}

async function until(base, what, done) {
  for (let i = 0; i < 900; i++) {
    const st = await (await authFetch(`${base}/v1/status`)).json();
    if (st.library.state === "failed") throw new Error(`the folder failed: ${st.library.message}`);
    if (done(st)) return st;
    await sleep(200);
  }
  throw new Error(`${what}: not in 3 minutes`);
}

async function main() {
  const home = mkdtempSync(join(tmpdir(), "dj-record-songs-"));
  mkdirSync(join(home, "no-models"));
  const config = join(home, "dj.toml");
  writeFileSync(
    config,
    `[library]\nstart_after_tracks = 2\n\n[analysis.stems]\nseparator = "folder"\nfolder = ${JSON.stringify(stems)}\nsystem_activity = false\n`,
  );
  try {
    // First run: the stems are separated behind the set.
    const first = await serve(home, config);
    await until(
      first.base,
      "stems separated",
      (st) => st.library.stems && st.library.stems.ready === st.library.stems.total,
    );
    await first.stop();
    // Second run: the set starts with them ready.
    const second = await serve(home, config);
    await until(second.base, "a set playing", (st) => st.library.state === "ready" && st.playing);
    const library = await (await authFetch(`${second.base}/v1/library`)).json();
    const tracks = {};
    for (const name of songs) {
      const t = library.tracks.find((x) => x.name === name);
      if (!t) throw new Error(`no song ${name}`);
      const detail = await (await authFetch(`${second.base}/v1/tracks/${t.id}`)).json();
      if (!detail.stems || !detail.stem_waveform) throw new Error(`${name}: no stems`);
      // The waveform is made when a song is first loaded: play it if it has not been.
      let wf = await authFetch(`${second.base}/v1/tracks/${t.id}/waveform`);
      for (let i = 0; !wf.ok && i < 3; i++) {
        await fetch(`${second.base}/v1/commands`, {
          method: "POST",
          headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
          body: JSON.stringify({
            caller: "recorder",
            request_id: `songs-${name}-${i}`,
            kind: "play_next",
            track: name,
          }),
        });
        await sleep(20_000);
        wf = await authFetch(`${second.base}/v1/tracks/${t.id}/waveform`);
      }
      if (!wf.ok) throw new Error(`${name}: no waveform`);
      const sw = await authFetch(`${second.base}/v1/tracks/${t.id}/stems/waveform`);
      if (!sw.ok) throw new Error(`${name}: no stem waveform`);
      tracks[t.id] = {
        detail,
        waveform: Buffer.from(await wf.arrayBuffer()).toString("base64"),
        stems: Buffer.from(await sw.arrayBuffer()).toString("base64"),
      };
      const lines = detail.vocals?.lines.length ?? 0;
      process.stdout.write(
        `${name}: ${detail.events.length} events, ${lines} vocal lines (${detail.vocals?.source ?? "unknown"}), hook ${detail.hook ? "yes" : "no"}\n`,
      );
    }
    await second.stop();
    mkdirSync(dirname(out), { recursive: true });
    writeFileSync(out, `${JSON.stringify({ tracks })}\n`);
    process.stdout.write(`recorded ${songs.length} songs into ${out}\n`);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
}

main().catch((err) => {
  process.stderr.write(`${err.stack ?? err}\n`);
  process.exit(1);
});
