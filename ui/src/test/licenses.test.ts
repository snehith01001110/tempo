// @ts-expect-error: a plain ES module without types (a Node script)
import { allowedFromDenyToml, check, satisfies } from "../../scripts/licenses.mjs";

const allowed = new Set(["MIT", "Apache-2.0", "MPL-2.0"]);

test("reads the allow list from deny.toml", () => {
  const toml = `[graph]\nx = 1\n[licenses]\nallow = [\n  "MIT",\n  "Apache-2.0", # why\n]\n[bans]\nallow = ["nope"]\n`;
  expect([...allowedFromDenyToml(toml)]).toEqual(["MIT", "Apache-2.0"]);
});

test("reads SPDX expressions", () => {
  expect(satisfies("MIT", allowed)).toBe(true);
  expect(satisfies("GPL-3.0-only", allowed)).toBe(false);
  expect(satisfies("MIT OR GPL-3.0-only", allowed)).toBe(true);
  expect(satisfies("MIT AND GPL-3.0-only", allowed)).toBe(false);
  expect(satisfies("(MIT OR GPL-2.0) AND Apache-2.0", allowed)).toBe(true);
  expect(satisfies("GPL-2.0 WITH Classpath-exception-2.0", allowed)).toBe(false);
});

test("a GPL package fails, in the bundle or not", () => {
  const lock = {
    packages: {
      "": {},
      "node_modules/ok": { version: "1.0.0", license: "MIT" },
      "node_modules/gpl": { version: "2.0.0", license: "GPL-3.0-only" },
      "node_modules/x/node_modules/gpl-dev": {
        version: "1.0.0",
        license: "GPL-3.0-only",
        dev: true,
      },
      "node_modules/none": { version: "1.0.0" },
    },
  };
  expect(check(lock, allowed, {})).toEqual([
    "gpl@2.0.0: GPL-3.0-only is not allowed (can ship in the bundle)",
    "gpl-dev@1.0.0: GPL-3.0-only is not allowed (development only)",
    "none@1.0.0: no licence declared",
  ]);
});

test("a named exception covers that dev package only", () => {
  const lock = {
    packages: {
      "node_modules/tslib": { version: "2.0.0", license: "0BSD", dev: true },
      "node_modules/other": { version: "1.0.0", license: "0BSD", dev: true },
      "node_modules/lru-cache": { version: "1.0.0", license: "BlueOak-1.0.0" },
    },
  };
  const exceptions = { tslib: ["0BSD", "r"], "lru-cache": ["BlueOak-1.0.0", "r"] };
  expect(check(lock, allowed, exceptions)).toEqual([
    "other@1.0.0: 0BSD is not allowed (development only)",
    "lru-cache@1.0.0: BlueOak-1.0.0 is not allowed (can ship in the bundle)",
  ]);
});
