// Checks every npm package in package-lock.json against the licence policy (ADR 0020).
//
// - The allowed licences are read from ../deny.toml, so Rust crates and npm packages share
//   one list (ADR 0002).
// - Production packages (what can end up in the bundle) must be on that list.
// - Development-only packages may also use a licence named for that package in
//   DEV_EXCEPTIONS below, with the reason.
//
// Usage: node scripts/licenses.mjs   (npm run licenses)

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** Dev-only packages allowed under a licence outside ADR 0002's list: name → [licence, reason]. */
export const DEV_EXCEPTIONS = {
  tslib: [
    "0BSD",
    "Public-domain-equivalent; optional dependency of the WebAssembly fallback of the bundler; never shipped",
  ],
  "lru-cache": [
    "BlueOak-1.0.0",
    "Permissive (no copyleft); used by test tooling only; never shipped",
  ],
};

/** The `allow = [...]` list of the [licenses] section of a deny.toml. */
export function allowedFromDenyToml(text) {
  const section = text.split(/^\[licenses\]\s*$/m)[1]?.split(/^\[/m)[0] ?? "";
  const list = section.match(/^allow\s*=\s*\[([\s\S]*?)\]/m)?.[1];
  if (!list) throw new Error("deny.toml has no [licenses] allow list");
  return new Set([...list.matchAll(/"([^"]+)"/g)].map((m) => m[1]));
}

/** Whether an SPDX expression is satisfied by the allowed set (OR: any side; AND: both). */
export function satisfies(expression, allowed) {
  const tokens = expression.replace(/[()]/g, " $& ").trim().split(/\s+/);
  let i = 0;
  const atom = () => {
    const t = tokens[i++];
    if (t === undefined) throw new Error(`incomplete licence expression: ${expression}`);
    if (t === "(") {
      const v = or();
      if (tokens[i++] !== ")") throw new Error(`unbalanced licence expression: ${expression}`);
      return v;
    }
    if (tokens[i] === "WITH") {
      // An exception changes the terms; it needs a decision, so it is never allowed here.
      i += 2;
      return false;
    }
    return allowed.has(t);
  };
  const and = () => {
    let v = atom();
    while (tokens[i] === "AND") {
      i++;
      v = atom() && v;
    }
    return v;
  };
  const or = () => {
    let v = and();
    while (tokens[i] === "OR") {
      i++;
      v = and() || v;
    }
    return v;
  };
  const result = or();
  if (i !== tokens.length) throw new Error(`cannot read licence expression: ${expression}`);
  return result;
}

/** The licence problems of a lockfile: one message per package that breaks the policy. */
export function check(lock, allowed, exceptions = DEV_EXCEPTIONS) {
  const problems = [];
  for (const [path, meta] of Object.entries(lock.packages ?? {})) {
    if (path === "" || meta.link) continue;
    const name = path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
    const id = `${name}@${meta.version}`;
    const licence = meta.license;
    if (typeof licence !== "string" || licence.trim() === "") {
      problems.push(`${id}: no licence declared`);
      continue;
    }
    if (satisfies(licence, allowed)) continue;
    const exception = exceptions[name];
    if (meta.dev && exception && exception[0] === licence) continue;
    const where = meta.dev ? "development only" : "can ship in the bundle";
    problems.push(`${id}: ${licence} is not allowed (${where})`);
  }
  return problems;
}

function main() {
  const here = dirname(fileURLToPath(import.meta.url));
  const ui = join(here, "..");
  const allowed = allowedFromDenyToml(readFileSync(join(ui, "..", "deny.toml"), "utf8"));
  const lock = JSON.parse(readFileSync(join(ui, "package-lock.json"), "utf8"));
  const problems = check(lock, allowed);
  const count = Object.keys(lock.packages ?? {}).length - 1;
  if (problems.length > 0) {
    process.stderr.write(
      `Licence policy (ADR 0002, ADR 0020) broken:\n  ${problems.join("\n  ")}\n`,
    );
    process.exit(1);
  }
  process.stdout.write(`licences ok: ${count} packages\n`);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  main();
}
