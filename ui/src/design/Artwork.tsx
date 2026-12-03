// A song's cover (ADR 0028), or a generated tile in the hue of its key's place on the circle of
// fifths, showing its key (ADR 0041). The same song always gets the same tile.

import { useState } from "react";
import { withToken } from "../api/token.ts";
import s from "./artwork.module.css";
import {
  DEFAULT_KEY_NOTATION,
  type KeyNotation,
  keyText,
  letterCode,
  openKey,
  parseKeyCode,
} from "./keys.ts";

/** The tile's hue for a key code: 30° a step round the circle of fifths; null without a key. */
export function keyHue(code: string | null | undefined): number | null {
  const p = parseKeyCode(code);
  // C major and A minor sit at 210°, as the tiles always have.
  return p ? ((p.fifths + 7) % 12) * 30 : null;
}

/** The tile's text: the code in `notation`, or the short name when names are chosen. */
function tileText(k: ArtworkProps["musicKey"], notation: KeyNotation): string | null {
  const p = parseKeyCode(k?.key_code);
  if (notation === "names") return k?.key ?? null;
  if (!p) return null;
  return notation === "letter" ? letterCode(p) : openKey(p);
}

export interface ArtworkProps {
  /** Track id (hex); the cover is `/v1/tracks/{id}/art`. */
  id: string;
  /** The song's key (its name and Open Key code, as the library lists them), for the tile. */
  musicKey?: { key: string | null; key_code: string | null } | null | undefined;
  /** How the tile shows the key. */
  notation?: KeyNotation;
  /** Whether a cover may exist (the track detail's `art`); false shows the tile at once. */
  art?: boolean;
  /** Side length, CSS. */
  size?: string;
  /** Base URL of the engine; empty for the page's own origin. */
  base?: string;
}

export function Artwork({
  id,
  musicKey = null,
  notation = DEFAULT_KEY_NOTATION,
  art = true,
  size = "64px",
  base = "",
}: ArtworkProps) {
  const [failed, setFailed] = useState<string | null>(null);
  const hue = keyHue(musicKey?.key_code);
  const minor = parseKeyCode(musicKey?.key_code)?.minor ?? false;
  const text = tileText(musicKey, notation);
  const tile = (
    <div
      className={s.tile}
      style={{
        width: size,
        height: size,
        background:
          hue === null
            ? "var(--color-surface-raised)"
            : `linear-gradient(135deg, hsl(${hue} 55% ${minor ? 30 : 40}%), hsl(${(hue + 30) % 360} 45% ${minor ? 18 : 26}%))`,
      }}
      data-testid="art-tile"
      role="img"
      aria-label={text ? `No cover; key ${keyText(musicKey, notation, "long")}` : "No cover"}
    >
      {/* No key known: a plain tile, no stray dash (owner request, ADR 0031). */}
      {text && <span className={s.code}>{text}</span>}
    </div>
  );
  if (!art || failed === id) return tile;
  return (
    <img
      className={s.image}
      src={withToken(`${base}/v1/tracks/${id}/art`)}
      alt=""
      width={undefined}
      style={{ width: size, height: size }}
      onError={() => setFailed(id)}
    />
  );
}
