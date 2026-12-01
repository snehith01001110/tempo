// A strict check of a value against a definition in schemas/api.schema.json: every property
// the schema defines must be present and nothing else may be. Plain JSON Schema validation
// is not enough for recordings: optional fields may be missing and unknown ones are allowed
// unless forbidden, so a recording made before a field was added (or after one was removed)
// would still pass.

type Schema = Record<string, unknown>;

export function strictErrors(value: unknown, schema: Schema, root: Schema, path = "$"): string[] {
  if (typeof schema.$ref === "string") {
    const name = schema.$ref.replace("#/$defs/", "");
    const def = (root.$defs as Record<string, Schema>)[name];
    if (!def) return [`${path}: unknown definition ${name}`];
    return strictErrors(value, def, root, path);
  }
  if ("const" in schema) {
    return value === schema.const ? [] : [`${path}: expected ${JSON.stringify(schema.const)}`];
  }
  const union = (schema.anyOf ?? schema.oneOf) as Schema[] | undefined;
  if (union && schema.properties) {
    // Shared fields plus one of several variants (a struct flattening a tagged enum).
    const merged = union.map((variant) => ({
      type: "object",
      properties: { ...(schema.properties as Schema), ...((variant.properties ?? {}) as Schema) },
    }));
    return strictErrors(value, { oneOf: merged }, root, path);
  }
  if (union) {
    const results = union.map((s) => strictErrors(value, s, root, path));
    return results.some((r) => r.length === 0)
      ? []
      : [`${path}: matches no alternative (${results.map((r) => r[0]).join("; ")})`];
  }
  const types = (Array.isArray(schema.type) ? schema.type : [schema.type]) as string[];
  const actual =
    value === null
      ? "null"
      : Array.isArray(value)
        ? "array"
        : typeof value === "number"
          ? Number.isInteger(value)
            ? "integer"
            : "number"
          : typeof value;
  const ok = types.some((t) => t === actual || (t === "number" && actual === "integer"));
  if (!ok) return [`${path}: expected ${types.join(" or ")}, got ${actual}`];
  if (actual === "array") {
    return (value as unknown[]).flatMap((v, i) =>
      strictErrors(v, (schema.items ?? {}) as Schema, root, `${path}[${i}]`),
    );
  }
  if (actual === "object" && schema.properties) {
    const props = schema.properties as Record<string, Schema>;
    const obj = value as Record<string, unknown>;
    const errors: string[] = [];
    for (const key of Object.keys(props)) {
      if (!(key in obj)) errors.push(`${path}.${key}: missing (the recording predates it)`);
      else errors.push(...strictErrors(obj[key], props[key] ?? {}, root, `${path}.${key}`));
    }
    for (const key of Object.keys(obj)) {
      if (!(key in props)) errors.push(`${path}.${key}: not in the schema (removed or renamed?)`);
    }
    return errors;
  }
  return [];
}

/** Errors of `value` against the definition `name`. */
export function checkAgainst(value: unknown, name: string, root: Schema): string[] {
  return strictErrors(value, { $ref: `#/$defs/${name}` }, root);
}
