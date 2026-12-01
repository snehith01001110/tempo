import { readFileSync } from "node:fs";
import { join } from "node:path";
// @ts-expect-error: a plain ES module without types (a Node script)
import { declaration, generate } from "../../scripts/gen-api.mjs";

const schemaPath = join(__dirname, "..", "..", "..", "schemas", "api.schema.json");

test("the committed types are what the generator writes", () => {
  const schema = JSON.parse(readFileSync(schemaPath, "utf8"));
  const committed = readFileSync(join(__dirname, "..", "api", "types.gen.ts"), "utf8");
  expect(generate(schema)).toBe(committed);
});

test("optional and nullable are different things", () => {
  const out = declaration("T", {
    type: "object",
    properties: { a: { type: ["string", "null"] }, b: { type: "integer" } },
    required: ["a"],
  });
  expect(out).toContain("a: string | null;");
  expect(out).toContain("b?: number;");
});

test("an unknown schema construct is an error, not unknown", () => {
  expect(() => declaration("T", { type: "object", patternProperties: {} })).toThrow(
    /patternProperties/,
  );
  expect(() => declaration("T", { $ref: "other.json#/x" })).toThrow(/\$ref/);
});
