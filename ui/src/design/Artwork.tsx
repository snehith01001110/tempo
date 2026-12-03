// A song's cover (ADR 0028), or a generated tile in the hue of its key on the Camelot wheel,
// showing the Camelot code. The same song always gets the same tile.

import { useState } from "react";
import s from "./artwork.module.css";

/** The tile's hue for a Camelot code: 30° a step around the wheel; null without a key. */
export function camelotHue(camelot: string | null): number | null {
  const m = camelot?.match(/^(\d{1,2})([AB])$/);
  if (!m) return null;
  const n = Number(m[1]);
  if (n < 1 || n > 12) return null;
  return ((n - 1) * 30) % 360;
}

export interface ArtworkProps {
  /** Track id (hex); the cover is `/v1/tracks/{id}/art`. */
  id: string;
  /** Camelot code, for the tile. */
  camelot: string | null;
  /** Whether a cover may exist (the track detail's `art`); false shows the tile at once. */
  art?: boolean;
  /** Side length, CSS. */
  size?: string;
  /** Base URL of the engine; empty for the page's own origin. */
  base?: string;
}

export function Artwork({ id, camelot, art = true, size = "64px", base = "" }: ArtworkProps) {
  const [failed, setFailed] = useState<string | null>(null);
  const hue = camelotHue(camelot);
  const minor = camelot?.endsWith("A") ?? false;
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
      aria-label={camelot ? `No cover; key ${camelot}` : "No cover"}
    >
      {/* No key known: a plain tile, no stray dash (owner request, ADR 0031). */}
      {camelot && <span className={s.code}>{camelot}</span>}
    </div>
  );
  if (!art || failed === id) return tile;
  return (
    <img
      className={s.image}
      src={`${base}/v1/tracks/${id}/art`}
      alt=""
      width={undefined}
      style={{ width: size, height: size }}
      onError={() => setFailed(id)}
    />
  );
}
