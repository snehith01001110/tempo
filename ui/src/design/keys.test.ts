import {
  allowLetterCodes,
  currentKeyNotation,
  keyName,
  keyOrder,
  keyText,
  letterCode,
  offeredKeyNotations,
  openKey,
  parseKeyCode,
  resetKeyNotation,
  setKeyNotation,
} from "./keys.ts";

afterEach(resetKeyNotation);

test("Open Key and number-and-letter codes name the same places", () => {
  // (Open Key, number and letter): C major, A minor, G major, E minor, F major, D♭ major.
  const pairs = [
    ["1d", "8B"],
    ["1m", "8A"],
    ["2d", "9B"],
    ["2m", "9A"],
    ["12d", "7B"],
    ["8d", "3B"],
  ] as const;
  for (const [open, letter] of pairs) {
    const p = parseKeyCode(open);
    expect(p).not.toBeNull();
    if (!p) continue;
    expect(openKey(p)).toBe(open);
    expect(letterCode(p)).toBe(letter);
    expect(parseKeyCode(letter)).toEqual(p);
  }
  for (const bad of ["", "0m", "13d", "8C", "m", null, undefined]) {
    expect(parseKeyCode(bad)).toBeNull();
  }
});

test("names in words", () => {
  expect(keyName("Am")).toBe("A minor");
  expect(keyName("F#")).toBe("F♯ major");
  expect(keyName("Ebm")).toBe("E♭ minor");
  expect(keyName(null)).toBeNull();
});

test("each notation, short and long", () => {
  const am = { key: "Am", key_code: "1m" };
  expect(keyText(am, "names_and_open_key")).toBe("Am · 1m");
  expect(keyText(am, "names_and_open_key", "long")).toBe("A minor · 1m");
  expect(keyText(am, "names")).toBe("Am");
  expect(keyText(am, "names", "long")).toBe("A minor");
  expect(keyText(am, "open_key", "long")).toBe("1m");
  expect(keyText(am, "letter")).toBe("8A");
  expect(keyText({ key: null, key_code: null }, "names_and_open_key")).toBe("—");
  expect(keyText(null, "open_key")).toBe("—");
});

test("keys sort round the circle of fifths", () => {
  const codes = ["2d", "1d", "1m", "12m"];
  expect([...codes].sort((a, b) => (keyOrder(a) ?? 99) - (keyOrder(b) ?? 99))).toEqual([
    "1m",
    "1d",
    "2d",
    "12m",
  ]);
  expect(keyOrder(null)).toBeNull();
});

test("number-and-letter codes only where the build allows them", () => {
  expect(currentKeyNotation()).toBe("names_and_open_key");
  expect(offeredKeyNotations().map((n) => n.value)).not.toContain("letter");
  setKeyNotation("letter");
  // Chosen in a build that allowed them, then opened against one that does not.
  expect(currentKeyNotation()).toBe("names_and_open_key");
  allowLetterCodes(true);
  expect(offeredKeyNotations().map((n) => n.value)).toContain("letter");
  expect(currentKeyNotation()).toBe("letter");
  setKeyNotation("open_key");
  expect(localStorage.getItem("dj.keys.notation")).toBe("open_key");
});
