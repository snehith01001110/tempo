// Generates src/api/types.gen.ts from ../schemas/api.schema.json (ADR 0018).
//
//   node scripts/gen-api.mjs           write the file
//   node scripts/gen-api.mjs --check   fail if the committed file is not what it would write
//
// Handles exactly the JSON Schema that schemars produces for the API: $ref, anyOf/oneOf,
// const, nullable type arrays, arrays and objects, and an object with properties plus a
// oneOf (a struct that flattens a tagged enum, like ApiCommand). Anything else is an error,
// so a new construct in the schema is noticed rather than silently typed as `unknown`.

import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const IGNORED = new Set([
  "description",
  "format",
  "pattern",
  "minimum",
  "maximum",
  "default",
  "title",
  "$schema",
]);

/** A JSDoc comment for `text`, indented by `indent`. */
function doc(text, indent) {
  if (!text) return "";
  const lines = text.split("\n");
  if (lines.length === 1) return `${indent}/** ${lines[0]} */\n`;
  return `${indent}/**\n${lines.map((l) => `${indent} *${l ? ` ${l}` : ""}`).join("\n")}\n${indent} */\n`;
}

function refName(ref) {
  const prefix = "#/$defs/";
  if (!ref.startsWith(prefix)) throw new Error(`unsupported $ref ${ref}`);
  return ref.slice(prefix.length);
}

function checkKeys(schema, allowed, where) {
  for (const key of Object.keys(schema)) {
    if (!allowed.has(key) && !IGNORED.has(key)) {
      throw new Error(`${where}: unsupported schema keyword "${key}"`);
    }
  }
}

/** The TypeScript type of a schema, indented for nesting at `indent`. */
export function typeOf(schema, indent, where) {
  if (schema.$ref) {
    checkKeys(schema, new Set(["$ref"]), where);
    return refName(schema.$ref);
  }
  if ("const" in schema) {
    checkKeys(schema, new Set(["const", "type"]), where);
    return JSON.stringify(schema.const);
  }
  const union = schema.anyOf ?? schema.oneOf;
  if (union && !schema.properties) {
    checkKeys(schema, new Set(["anyOf", "oneOf", "type"]), where);
    return union.map((s, i) => typeOf(s, indent, `${where}|${i}`)).join(" | ");
  }
  const types = Array.isArray(schema.type) ? schema.type : [schema.type];
  const parts = types.map((t) => {
    switch (t) {
      case "string":
        return "string";
      case "number":
      case "integer":
        return "number";
      case "boolean":
        return "boolean";
      case "null":
        return "null";
      case "array": {
        const item = typeOf(schema.items ?? {}, indent, `${where}[]`);
        // A fixed length (a Rust array such as [f64; 2]) is a tuple.
        if (schema.minItems !== undefined && schema.minItems === schema.maxItems) {
          return `[${Array(schema.minItems).fill(item).join(", ")}]`;
        }
        return item.includes(" ") ? `Array<${item}>` : `${item}[]`;
      }
      case "object":
        return objectOf(schema, indent, where);
      default:
        throw new Error(`${where}: unsupported type ${JSON.stringify(t)}`);
    }
  });
  checkKeys(
    schema,
    new Set([
      "type",
      "items",
      "properties",
      "required",
      "additionalProperties",
      "minItems",
      "maxItems",
    ]),
    where,
  );
  return parts.join(" | ");
}

/** An object type literal; properties not listed as required are optional. */
function objectOf(schema, indent, where, extra = {}) {
  const properties = { ...(schema.properties ?? {}), ...(extra.properties ?? {}) };
  const required = new Set([...(schema.required ?? []), ...(extra.required ?? [])]);
  const inner = `${indent}  `;
  const fields = Object.entries(properties).map(([name, prop]) => {
    const optional = required.has(name) ? "" : "?";
    const key = /^[A-Za-z_$][\w$]*$/.test(name) ? name : JSON.stringify(name);
    return `${doc(prop.description, inner)}${inner}${key}${optional}: ${typeOf(prop, inner, `${where}.${name}`)};`;
  });
  if (fields.length === 0) return "Record<string, never>";
  return `{\n${fields.join("\n")}\n${indent}}`;
}

/** The declaration of one definition. */
export function declaration(name, schema) {
  const head = `${doc(schema.description, "")}export type ${name} =`;
  if (schema.oneOf && schema.properties) {
    // A struct flattening a tagged enum: one object type per variant, with the shared fields.
    checkKeys(schema, new Set(["oneOf", "properties", "required", "type"]), name);
    const variants = schema.oneOf.map((variant, i) => {
      checkKeys(variant, new Set(["properties", "required", "type"]), `${name}|${i}`);
      const body = objectOf(schema, "  ", `${name}|${i}`, variant);
      return `${doc(variant.description, "  ")}  | ${body}`;
    });
    return `${head}\n${variants.join("\n")};\n`;
  }
  return `${head} ${typeOf(schema, "", name)};\n`;
}

/** The whole generated file. */
export function generate(schema) {
  const defs = schema.$defs ?? {};
  const names = Object.keys(defs).sort();
  const body = names.map((n) => declaration(n, defs[n])).join("\n");
  return `// Generated by scripts/gen-api.mjs from schemas/api.schema.json. Do not edit.
// Regenerate with \`npm run gen:api\` after changing the API types in crates/dj-server.

${body}`;
}

function main() {
  const here = dirname(fileURLToPath(import.meta.url));
  const schemaPath = join(here, "..", "..", "schemas", "api.schema.json");
  const outPath = join(here, "..", "src", "api", "types.gen.ts");
  const text = generate(JSON.parse(readFileSync(schemaPath, "utf8")));
  if (process.argv.includes("--check")) {
    let current = "";
    try {
      current = readFileSync(outPath, "utf8");
    } catch {
      // Missing counts as stale.
    }
    if (current !== text) {
      process.stderr.write(
        "src/api/types.gen.ts is out of date with schemas/api.schema.json; run `npm run gen:api`\n",
      );
      process.exit(1);
    }
    process.stdout.write("types.gen.ts is current\n");
    return;
  }
  writeFileSync(outPath, text);
  process.stdout.write("wrote src/api/types.gen.ts\n");
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  main();
}
