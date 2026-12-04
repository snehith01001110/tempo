// Records the engine's status stream while it runs a scripted sequence of commands, for the
// UI's tests and mock mode (UI-14). Run through scripts/record-ui-fixtures, which builds the
// engine and prepares a small music folder.
//
//   node scripts/record-status.mjs --dj <path to dj> --music <dir> --out <dir>
//
// Writes:
//   set.jsonl     one line per kept status ({"t_ms", "status"}), command ({"t_ms",
//                 "command", "ack"}) or rating ({"t_ms", "feedback", "ack"}), in order
//   library.json  GET /v1/library
//   visuals.json  each track's detail and waveform (base64), and the transition details seen
//                 (for the host UI's scenes and mock-ups)
//
// Statuses are thinned: one is kept when anything but the clock, position or metrics changed,
// and otherwise every 500 ms, so the file stays small and still shows every state.

import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

function arg(name) {
  const i = process.argv.indexOf(name);
  if (i < 0 || !process.argv[i + 1]) throw new Error(`missing ${name}`);
  return process.argv[i + 1];
}

const dj = arg("--dj");
const music = arg("--music");
const out = arg("--out");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** What decides whether a status is worth keeping between the regular samples. */
function shape(s) {
  return JSON.stringify({
    ...s,
    now_s: 0,
    heard_s: 0,
    metrics: null,
    playing: s.playing && {
      ...s.playing,
      position_s: s.playing.position_s === null,
      rate: s.playing.rate === null ? null : Math.round(s.playing.rate * 100),
    },
  });
}

// The engine runs with its API token on, as the app does (RL-05); this script chooses it.
const token = randomBytes(32).toString("hex");
const authFetch = (url, init = {}) =>
  fetch(url, { ...init, headers: { ...init.headers, Authorization: `Bearer ${token}` } });

async function main() {
  const home = mkdtempSync(join(tmpdir(), "dj-record-"));
  mkdirSync(join(home, "no-models"));
  // Apple's activity analysis is off, so the recording is the same on every Mac (on macOS 27
  // it would hear the synthetic songs' vocals as none rather than unknown).
  const config = join(home, "dj.toml");
  writeFileSync(config, "[analysis.stems]\nsystem_activity = false\n");
  const child = spawn(
    dj,
    [
      "serve",
      music,
      "--mock",
      "--first",
      "house_124_am",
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
  // The API answers before the folder is analysed; the scenario starts once the set plays.
  for (let i = 0; ; i++) {
    const st = await (await authFetch(`${base}/v1/status`)).json();
    if (st.library.state === "ready" && st.playing) break;
    if (st.library.state === "failed") throw new Error(`the folder failed: ${st.library.message}`);
    if (i > 600) throw new Error("the set did not start in 2 minutes");
    await sleep(200);
  }
  const records = [];
  const started = performance.now();
  const t = () => Math.round(performance.now() - started);
  let lastShape = "";
  let lastKept = -Infinity;
  const ws = new WebSocket(`${base.replace("http", "ws")}/v1/events?token=${token}`);
  ws.onmessage = (ev) => {
    const status = JSON.parse(ev.data);
    const now = t();
    const sh = shape(status);
    if (sh !== lastShape || now - lastKept >= 500) {
      records.push({ t_ms: now, status });
      lastShape = sh;
      lastKept = now;
    }
  };
  await new Promise((resolve, reject) => {
    ws.onopen = resolve;
    ws.onerror = reject;
  });

  let n = 0;
  async function command(kind) {
    n += 1;
    const command = {
      caller: "recorder",
      request_id: `rec-${n}`,
      idempotency_key: `rec-key-${n}`,
      ...kind,
    };
    const res = await authFetch(`${base}/v1/commands`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(command),
    });
    if (!res.ok) throw new Error(`${JSON.stringify(kind)}: HTTP ${res.status} ${await res.text()}`);
    records.push({ t_ms: t(), command, ack: await res.json() });
  }

  let latest = null;
  /** Waits for a running transition other than `previous`; returns its id. */
  async function nextTransition(previous) {
    for (let i = 0; i < 600; i++) {
      const id = latest?.transition?.id;
      if (id && id !== previous) return id;
      await sleep(100);
    }
    throw new Error("no transition started");
  }
  async function rate(feedback) {
    const res = await authFetch(`${base}/v1/feedback`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        request_id: `rate-${records.length}`,
        caller: "recorder",
        ...feedback,
      }),
    });
    if (!res.ok) throw new Error(`rating: HTTP ${res.status} ${await res.text()}`);
    records.push({ t_ms: t(), feedback, ack: await res.json() });
  }
  const onStatus = ws.onmessage;
  ws.onmessage = (ev) => {
    latest = JSON.parse(ev.data);
    onStatus(ev);
  };

  // Transition details as planned (with the shortlist and every technique), as running, and
  // as settled by an audition (TX-04, SH-10).
  const transitions = { planned: {}, running: {}, auditioned: {} };
  async function keepTransition(id, when) {
    const res = await authFetch(`${base}/v1/transitions/${encodeURIComponent(id)}`);
    if (res.ok) transitions[when][id] = await res.json();
  }
  await sleep(3000); // playing
  // The DJ's own plan for the next transition, before any request or skip changes it.
  if (latest?.upcoming?.[0]) await keepTransition(latest.upcoming[0].id, "planned");
  await command({ kind: "play_soon", track: "hiphop_85", within: 2 });
  await command({ kind: "play_next", track: "drift" });
  await command({ kind: "play_next", track: "no-such-track" }); // refused
  await sleep(2000); // requests pending
  await command({ kind: "skip" }); // the DJ chooses a good moment within a minute
  await sleep(2000); // a pending skip
  await command({ kind: "skip" }); // pressed again: sooner, within two bars
  const first = await nextTransition(null);
  await sleep(1500);
  await keepTransition(first, "running");
  // Rated down with reasons while it runs.
  await rate({ transition: first, verdict: "down", reasons: ["off_beat", "level_dipped"] });
  await sleep(25_000); // through the transition into the next track
  await command({ kind: "skip" });
  await command({ kind: "skip" });
  const second = await nextTransition(first);
  await sleep(1500);
  await rate({ transition: second, verdict: "up", reasons: ["smooth"] });
  await sleep(20_000); // through it, and the rated card after it ends
  // The next transition once its audition has settled it (a few seconds on these songs).
  for (let k = 0; k < 100 && Object.keys(transitions.auditioned).length === 0; k++) {
    const id = latest?.upcoming?.[0]?.id;
    if (id) {
      const res = await authFetch(`${base}/v1/transitions/${encodeURIComponent(id)}`);
      const d = res.ok ? await res.json() : null;
      if (d?.audition) transitions.auditioned[id] = d;
    }
    if (Object.keys(transitions.auditioned).length === 0) await sleep(200);
  }
  if (Object.keys(transitions.auditioned).length === 0)
    throw new Error("no transition was auditioned within 20 s");

  const library = await (await authFetch(`${base}/v1/library`)).json();
  const tracks = {};
  for (const t of library.tracks) {
    const detail = await (await authFetch(`${base}/v1/tracks/${t.id}`)).json();
    const wf = await authFetch(`${base}/v1/tracks/${t.id}/waveform`);
    const waveform = wf.ok ? Buffer.from(await wf.arrayBuffer()).toString("base64") : null;
    tracks[t.id] = { detail, waveform };
  }
  ws.close();
  child.kill("SIGINT");
  await new Promise((r) => child.once("exit", r));
  rmSync(home, { recursive: true, force: true });

  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, "set.jsonl"), `${records.map((r) => JSON.stringify(r)).join("\n")}\n`);
  writeFileSync(join(out, "library.json"), `${JSON.stringify(library, null, 2)}\n`);
  writeFileSync(join(out, "visuals.json"), `${JSON.stringify({ tracks, transitions })}\n`);
  const statuses = records.filter((r) => r.status).length;
  process.stdout.write(`recorded ${statuses} statuses and ${n} commands into ${out}\n`);
}

main().catch((err) => {
  process.stderr.write(`${err.stack ?? err}\n`);
  process.exit(1);
});
