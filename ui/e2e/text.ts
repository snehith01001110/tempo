// Text on the page as boxes, and the faults among them: two pieces of text over each other, or
// text running out of the window (SH-04; shared by the show's and the sheets' checks).
import type { Page } from "@playwright/test";

export interface TextBox {
  text: string;
  /** Which text node (boxes of one node never count against each other). */
  node: number;
  /** Words that travel with the terrain (they may be partly outside the window). */
  travels: boolean;
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * Every visible piece of text on the page, as the boxes its glyphs take. With `onTop`, only
 * text nothing is drawn over (a sheet's scrim covers the show's words: they are not counted).
 */
export async function textBoxes(page: Page, onTop = false): Promise<TextBox[]> {
  return page.evaluate((onTop) => {
    const out: TextBox[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let node = 0;
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const text = n.textContent?.trim() ?? "";
      const el = n.parentElement;
      if (!text || !el || el.closest(".visually-hidden")) continue;
      let opacity = 1;
      let hidden = false;
      for (let e: Element | null = el; e; e = e.parentElement) {
        const cs = getComputedStyle(e);
        if (cs.display === "none" || cs.visibility === "hidden") hidden = true;
        opacity *= Number(cs.opacity);
      }
      if (hidden || opacity < 0.05) continue;
      const travels = el.closest("[aria-hidden='true']") !== null;
      // What an ancestor clips (an ellipsis, a scrolling panel) is not drawn.
      let clip = { x0: -1e9, y0: -1e9, x1: 1e9, y1: 1e9 };
      for (let e: Element | null = el; e; e = e.parentElement) {
        if (getComputedStyle(e).overflow === "visible") continue;
        const b = e.getBoundingClientRect();
        clip = {
          x0: Math.max(clip.x0, b.left),
          y0: Math.max(clip.y0, b.top),
          x1: Math.min(clip.x1, b.right),
          y1: Math.min(clip.y1, b.bottom),
        };
      }
      const range = document.createRange();
      range.selectNodeContents(n);
      if (onTop) {
        const b = range.getBoundingClientRect();
        const top = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
        if (!top || !(el.contains(top) || top.contains(el))) continue;
      }
      node += 1;
      for (const raw of range.getClientRects()) {
        const x0 = Math.max(raw.left, clip.x0);
        const y0 = Math.max(raw.top, clip.y0);
        const r = {
          x: x0,
          y: y0,
          width: Math.min(raw.right, clip.x1) - x0,
          height: Math.min(raw.bottom, clip.y1) - y0,
        };
        if (r.width < 1 || r.height < 1) continue;
        out.push({
          text: text.slice(0, 40),
          node,
          travels,
          x: r.x,
          y: r.y,
          w: r.width,
          h: r.height,
        });
      }
    }
    return out;
  }, onTop);
}

/**
 * Text cut short inside `scope` (a CSS selector): an element that ends in an ellipsis or is
 * clamped to some lines, and whose text does not fit (owner request: the names in the Next
 * panel must be readable).
 */
export async function truncated(page: Page, scope: string): Promise<string[]> {
  return page.evaluate((scope) => {
    const out: string[] = [];
    for (const root of document.querySelectorAll(scope)) {
      for (const el of root.querySelectorAll<HTMLElement>("*")) {
        const cs = getComputedStyle(el);
        const clamps = cs.webkitLineClamp !== "none" && cs.webkitLineClamp !== "";
        if (cs.textOverflow !== "ellipsis" && !clamps) continue;
        const text = el.textContent?.trim() ?? "";
        if (!text) continue;
        if (el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1)
          out.push(`cut short: "${text.slice(0, 40)}"`);
      }
    }
    return out;
  }, scope);
}

/** Pairs of text that overlap by more than a pixel each way, and text outside the window. */
export function faults(boxes: TextBox[], width: number, height: number): string[] {
  const out: string[] = [];
  const tol = 1.5;
  for (let i = 0; i < boxes.length; i++) {
    const a = boxes[i];
    if (!a) continue;
    // Partly outside the window: clipped text. (Wholly outside is meant: a skip link waiting
    // for focus.)
    const inside = a.x + a.w > 0 && a.y + a.h > 0 && a.x < width && a.y < height;
    if (
      !a.travels &&
      inside &&
      (a.x < -tol || a.y < -tol || a.x + a.w > width + tol || a.y + a.h > height + tol)
    )
      out.push(`outside the window: "${a.text}"`);
    for (let j = i + 1; j < boxes.length; j++) {
      const b = boxes[j];
      if (!b || a.node === b.node) continue;
      const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
      const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
      if (ox > tol && oy > tol) out.push(`"${a.text}" over "${b.text}"`);
    }
  }
  return out;
}
