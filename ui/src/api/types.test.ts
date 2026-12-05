// Type-level checks on the generated API types: `tsc --noEmit` (npm run check) fails if the
// schema or the generator changes their shape. The runtime assertions are trivially true.
import type { ApiCommand, StatusView, TemplateKind, TransitionView } from "./types.gen.ts";

test("a command narrows on kind", () => {
  const summarize = (c: ApiCommand): string => {
    switch (c.kind) {
      case "play_next":
        return c.track;
      case "play_soon":
        return `${c.track} within ${c.within ?? "default"}`;
      case "skip":
        // @ts-expect-error: a skip names no track
        return c.track;
      case "status":
        return "status";
      case "take":
        return `take ${c.track}`;
      case "veto":
        return `veto ${c.track ?? "the next song"}`;
      case "technique":
        return c.template;
      case "style":
        return `style ${c.value}`;
    }
  };
  expect(summarize({ caller: "t", request_id: "r", kind: "skip" })).toBe(undefined);
  expect(
    summarize({ caller: "t", request_id: "r", kind: "play_soon", track: "x", within: 2 }),
  ).toBe("x within 2");
});

test("a template is a union of string literals, so a label map must be exhaustive", () => {
  expectTypeOf<TransitionView["template"]>().toEqualTypeOf<TemplateKind>();
  expectTypeOf<"blend_bass_swap">().toExtend<TemplateKind>();
  expectTypeOf<string>().not.toExtend<TemplateKind>();
  // @ts-expect-error: not a template
  const wrong: TemplateKind = "BlendBassSwap";
  expect(wrong).toBe("BlendBassSwap");
});

test("every status field is present; absent values are null", () => {
  expectTypeOf<StatusView["playing"]>().toEqualTypeOf<
    import("./types.gen.ts").PlayingView | null
  >();
  expectTypeOf<NonNullable<StatusView["playing"]>["position_s"]>().toEqualTypeOf<number | null>();
  expectTypeOf<StatusView["session_id"]>().toEqualTypeOf<string>();
});
