// Starts and stops `dj serve` for end-to-end tests: a silent virtual device, four synthetic
// fixtures, a temporary DJ_HOME and no models, so it never touches the operator's data.

import { type ChildProcess, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

const repo = resolve(import.meta.dirname, "..", "..");
const DJ = process.env.DJ_BIN ?? join(repo, "target", "release", "dj");
const FIXTURES = process.env.DJ_FIXTURES ?? join(repo, "fixtures", "out");
const TRACKS = ["house_124_am", "house_48k_124", "drift_linear_122_126", "hiphop_85"];

// Each workspace holds a copy of the fixtures (about 170 MB): remove them when the worker
// ends, or a day of runs fills the disk.
const roots: string[] = [];
process.once("exit", () => {
  for (const root of roots) rmSync(root, { recursive: true, force: true });
});

/** A music folder and a state home, shared by the runs of one test (so --resume works). */
export function workspace(): { music: string; home: string } {
  const root = mkdtempSync(join(tmpdir(), "dj-e2e-"));
  roots.push(root);
  const music = join(root, "music");
  const home = join(root, "home");
  mkdirSync(music);
  mkdirSync(join(home, "no-models"), { recursive: true });
  for (const t of TRACKS) {
    const src = join(FIXTURES, `${t}.wav`);
    if (!existsSync(src)) {
      throw new Error(
        `${src} is missing; render fixtures: cargo run --release -p dj-fixtures -- fixtures/out`,
      );
    }
    copyFileSync(src, join(music, `${t}.wav`));
  }
  return { music, home };
}

export interface Engine {
  /** The API's origin, `http://127.0.0.1:PORT`. */
  url: string;
  /** The API token the engine was started with (RL-05). */
  token: string;
  /**
   * The console's address with the token, as `scripts/console` opens it: `rest` is a hash
   * route such as `#/library` (the page moves the token out of the address bar).
   */
  console(rest?: string): string;
  process: ChildProcess;
  /** Ends the engine: SIGINT for a clean stop, SIGKILL for a crash. */
  stop(signal?: NodeJS.Signals): Promise<void>;
}

export async function startEngine(opts: {
  /** Omit to start with no music (the console then offers to choose a folder). */
  music?: string;
  home: string;
  port: number;
  ui?: string;
  resume?: boolean;
  env?: Record<string, string>;
  /** The API token to start with; a new random one when omitted (RL-05). */
  token?: string;
}): Promise<Engine> {
  if (!existsSync(DJ))
    throw new Error(`${DJ} is missing; build it: cargo build --release -p dj-cli`);
  // The set starts once all four tracks are analysed, as the tests that list the library or
  // name a track at once assume (the default starts on two, PF-03).
  const config = join(opts.home, "whole-folder.toml");
  writeFileSync(config, `[library]\nstart_after_tracks = ${TRACKS.length}\n`);
  const args = [
    "serve",
    ...(opts.music ? [opts.music] : []),
    "--config",
    config,
    "--mock",
    "--models",
    join(opts.home, "no-models"),
    "--listen",
    `127.0.0.1:${opts.port}`,
  ];
  if (opts.ui) args.push("--ui", opts.ui);
  if (opts.resume) args.push("--resume");
  else if (opts.music) args.push("--first", "house_124_am");
  // The engine runs with its API token on, as the app does (RL-05).
  const token = opts.token ?? randomBytes(32).toString("hex");
  const child = spawn(DJ, args, {
    env: { ...process.env, DJ_HOME: opts.home, DJ_API_TOKEN: token, ...opts.env },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let stderr = "";
  child.stderr?.on("data", (d) => {
    stderr += String(d);
  });
  const lines = createInterface({ input: child.stdout as NodeJS.ReadableStream });
  const url = await new Promise<string>((ok, fail) => {
    const timer = setTimeout(
      () => fail(new Error(`dj serve did not start in 120 s:\n${stderr}`)),
      120_000,
    );
    child.once("exit", (code) => {
      clearTimeout(timer);
      fail(new Error(`dj serve exited with ${code}:\n${stderr}`));
    });
    lines.on("line", (line) => {
      const m = line.match(/^API on (http:\/\/[^/]+)\/v1\//);
      if (m?.[1]) {
        clearTimeout(timer);
        ok(m[1]);
      }
    });
  });
  // Keep draining output so the engine never blocks on a full pipe.
  lines.on("line", () => {});
  // With a folder, the API answers at once and the set starts after analysis.
  if (opts.music) await waitReady(url, token);
  return {
    url,
    token,
    console: (rest = "") => `${url}/?token=${token}${rest}`,
    process: child,
    stop: (signal = "SIGINT") =>
      new Promise<void>((done) => {
        if (child.exitCode !== null || child.signalCode !== null) return done();
        child.once("exit", () => done());
        child.kill(signal);
      }),
  };
}

/** Waits until the folder is analysed and its set is playing. */
export async function waitReady(url: string, token: string, timeoutMs = 120_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const st = await (
      await fetch(`${url}/v1/status`, { headers: { Authorization: `Bearer ${token}` } })
    ).json();
    if (st.library.state === "ready" && st.playing) return;
    if (st.library.state === "failed") throw new Error(`the folder failed: ${st.library.message}`);
    if (Date.now() > deadline) throw new Error("the set did not start in time");
    await new Promise((r) => setTimeout(r, 200));
  }
}

/** The engine's Prometheus metrics as numbers. */
export async function metrics(url: string): Promise<Record<string, number>> {
  const text = await (await fetch(`${url}/v1/metrics`)).text();
  const out: Record<string, number> = {};
  for (const line of text.split("\n")) {
    const m = line.match(/^(dj_\w+) ([\d.eE+-]+)$/);
    if (m?.[1] && m[2]) out[m[1]] = Number(m[2]);
  }
  return out;
}
