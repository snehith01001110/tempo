// Writes ui/third-party-notices.txt: every npm package that can end up in the console's bundle
// (the production packages of package-lock.json), with its licence text (M10, RL-03). The Rust
// side folds it into THIRD-PARTY-NOTICES (crates/dj-cli/tests/notices.rs).
//
// Usage: node scripts/notices.mjs           (npm run notices)   rewrite the file
//        node scripts/notices.mjs --check   (npm run notices:check) fail if it is stale

import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/**
 * Development packages whose own code the build puts into the bundle: name → [reason, the
 * heading where the licence file stops being about that code (or null)].
 */
export const INJECTED = {
  vite: [
    "its module-preload helper is compiled into the bundle",
    /^# Licenses of bundled dependencies/m,
  ],
};

/** Packages in the bundle, sorted by name: [{ path, name, version, license, reason, cut }]. */
export function shippedPackages(lock) {
  const nameOf = (path) => path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
  return Object.entries(lock.packages ?? {})
    .filter(
      ([path, meta]) =>
        path !== "" &&
        !meta.link &&
        (!meta.dev || (path === `node_modules/${nameOf(path)}` && nameOf(path) in INJECTED)),
    )
    .map(([path, meta]) => ({
      path,
      name: path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length),
      version: meta.version,
      license: meta.license,
      reason: INJECTED[nameOf(path)]?.[0] ?? null,
      cut: INJECTED[nameOf(path)]?.[1] ?? null,
    }))
    .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
}

/** The notices text for these packages, reading licence files from `root`/<path>. */
export function notices(packages, root) {
  const parts = [`npm packages in the console's bundle (${packages.length})`, ""];
  for (const p of packages) {
    const dir = join(root, p.path);
    const files = existsSync(dir)
      ? readdirSync(dir)
          .filter((f) => /^(licen[cs]e|copying|notice)/i.test(f))
          .sort()
      : [];
    if (files.length === 0) {
      throw new Error(`${p.name}@${p.version}: no licence file in ${dir} (run npm ci)`);
    }
    parts.push(`${p.name} ${p.version}`, `  Licence: ${p.license}`);
    if (p.reason) parts.push(`  Why: a development tool; ${p.reason}`);
    parts.push("");
    for (const f of files) {
      let text = readFileSync(join(dir, f), "utf8");
      if (p.cut) text = text.split(p.cut)[0];
      text = text.trimEnd();
      parts.push(`  ---- ${f} ----`, "", ...text.split("\n").map((l) => (l ? `  ${l}` : "")), "");
    }
  }
  return `${parts.join("\n").trimEnd()}\n`;
}

function main() {
  const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
  const lock = JSON.parse(readFileSync(join(ui, "package-lock.json"), "utf8"));
  const text = notices(shippedPackages(lock), ui);
  const out = join(ui, "third-party-notices.txt");
  if (process.argv.includes("--check")) {
    const committed = existsSync(out) ? readFileSync(out, "utf8") : "";
    if (committed !== text) {
      process.stderr.write(
        "ui/third-party-notices.txt is stale: run `npm run notices`, then " +
          "`DJ_UPDATE_GOLDEN=1 cargo test -p dj-cli --test notices` at the root.\n",
      );
      process.exit(1);
    }
    process.stdout.write("notices ok\n");
    return;
  }
  writeFileSync(out, text);
  process.stdout.write(`wrote ${out}\n`);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  main();
}
