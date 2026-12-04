// The WebGL2 renderer of the show (SH-03), written by hand (no library, ADR 0031): the plain
// and horizon band in one full-screen pass, every ridge as a fill and a line of soft-edged
// quads in one indexed draw (far to near, so nearer fills hide farther lines), then a bloom
// pass (bright parts, blurred at a fraction of the size) added back, and the pulse on top,
// unbloomed, inside its box. Same order and colours as the Canvas 2D renderer.

import {
  archPath,
  BAR_FLOOR,
  type DrawOptions,
  GATE,
  horizonAlpha,
  NOW_LINE,
  nowAlpha,
  nowWidth,
  PULSE_RGB,
  type ShowRenderer,
  SOFT_ALPHA,
  SOFT_PX,
  THREAD_RGB,
  WASH_CORE,
  WASH_PX,
} from "./canvas2d.ts";
import { type Frame, hexRgb, PLAIN_BOTTOM, PLAIN_HORIZON, RIDGE_POINTS } from "./project.ts";

/** Floats per vertex: x, y (CSS px), r, g, b, a, distance from the line's centre, half-width,
 * and the soft edge's width (wider where a reverb washes the ridge, SH-10). */
const STRIDE = 9;
/** Vertices per ridge: the profile and its ground for the fill, four per line segment, and
 * four for its sung line (SH-10; transparent where it has none). */
const FILL_VERTS = RIDGE_POINTS * 2;
const SEGMENTS = RIDGE_POINTS - 1;
const THREAD_AT = FILL_VERTS + SEGMENTS * 4;
const RIDGE_VERTS = THREAD_AT + 4;
const RIDGE_INDICES = SEGMENTS * 6 * 2 + 6;
/** A fill's "half-width": far wider than any pixel, so it is solid. */
const SOLID = 1e4;
/** What counts as bright for the bloom, and how much of it is added back. */
const BLOOM_THRESHOLD = 0.12;
const BLOOM_STRENGTH = 1.6;

const VERT_GEO = `#version 300 es
in vec2 aPos; in vec4 aColor; in vec3 aEdge;
uniform vec2 uSize;
out vec4 vColor; out vec3 vEdge;
void main() {
  vColor = aColor; vEdge = aEdge;
  vec2 c = aPos / uSize * 2.0 - 1.0;
  gl_Position = vec4(c.x, -c.y, 0.0, 1.0);
}`;
const FRAG_GEO = `#version 300 es
precision mediump float;
in vec4 vColor; in vec3 vEdge;
out vec4 o;
void main() {
  float d = abs(vEdge.x);
  float wash = clamp((vEdge.z - ${SOFT_PX.toFixed(1)}) / ${WASH_PX.toFixed(1)}, 0.0, 1.0);
  float core = clamp(vEdge.y + 0.5 - d, 0.0, 1.0) * (1.0 - ${WASH_CORE.toFixed(3)} * wash);
  float tail = ${SOFT_ALPHA.toFixed(3)} * (1.0 + wash) * (1.0 - smoothstep(vEdge.y, vEdge.y + vEdge.z, d));
  float a = vColor.a * max(core, tail);
  o = vec4(vColor.rgb * a, a);
}`;
const VERT_FULL = `#version 300 es
in vec2 aPos;
out vec2 vUv;
void main() { vUv = aPos * 0.5 + 0.5; gl_Position = vec4(aPos, 0.0, 1.0); }`;
const FRAG_PLAIN = `#version 300 es
precision highp float;
in vec2 vUv;
uniform vec2 uSize; uniform float uHorizon; uniform float uBand;
uniform vec3 uTop; uniform vec3 uBottom;
out vec4 o;
float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }
void main() {
  float y = (1.0 - vUv.y) * uSize.y;
  float k = y < uHorizon ? 1.0 - y / uHorizon : (y - uHorizon) / (uSize.y - uHorizon);
  vec3 c = mix(uTop, uBottom, clamp(k, 0.0, 1.0));
  float d = (y - uHorizon) / (uSize.y * 0.012);
  c += vec3(0.933, 0.949, 0.969) * uBand * exp(-d * d);
  // A fixed dither of a quarter step, against banding in the dark gradient.
  c += (hash(gl_FragCoord.xy) - 0.5) / 255.0;
  o = vec4(c, 1.0);
}`;
const FRAG_BRIGHT = `#version 300 es
precision mediump float;
in vec2 vUv;
uniform sampler2D uTex; uniform vec2 uTexel;
out vec4 o;
void main() {
  vec3 c = 0.25 * (texture(uTex, vUv + uTexel * vec2(-0.5, -0.5)).rgb
    + texture(uTex, vUv + uTexel * vec2(0.5, -0.5)).rgb
    + texture(uTex, vUv + uTexel * vec2(-0.5, 0.5)).rgb
    + texture(uTex, vUv + uTexel * vec2(0.5, 0.5)).rgb);
  o = vec4(max(c - ${BLOOM_THRESHOLD.toFixed(3)}, 0.0), 1.0);
}`;
const FRAG_BLUR = `#version 300 es
precision mediump float;
in vec2 vUv;
uniform sampler2D uTex; uniform vec2 uDir;
out vec4 o;
void main() {
  vec3 c = texture(uTex, vUv).rgb * 0.2270270;
  c += texture(uTex, vUv + uDir * 1.3846154).rgb * 0.3162162;
  c += texture(uTex, vUv - uDir * 1.3846154).rgb * 0.3162162;
  c += texture(uTex, vUv + uDir * 3.2307692).rgb * 0.0702703;
  c += texture(uTex, vUv - uDir * 3.2307692).rgb * 0.0702703;
  o = vec4(c, 1.0);
}`;
const FRAG_COMPOSE = `#version 300 es
precision mediump float;
in vec2 vUv;
uniform sampler2D uScene; uniform sampler2D uBloom; uniform float uStrength;
out vec4 o;
void main() {
  o = vec4(texture(uScene, vUv).rgb + texture(uBloom, vUv).rgb * uStrength, 1.0);
}`;
const FRAG_PULSE = `#version 300 es
precision mediump float;
in vec2 vUv;
uniform vec4 uRect; uniform vec2 uSize; uniform float uI; uniform vec3 uColor;
out vec4 o;
void main() {
  vec2 p = vec2(vUv.x, 1.0 - vUv.y) * uSize;
  if (p.x < uRect.x || p.y < uRect.y || p.x > uRect.x + uRect.z || p.y > uRect.y + uRect.w) discard;
  vec2 c = vec2(uRect.x + uRect.z * 0.5, uRect.y + uRect.w * 0.75);
  float r = length((p - c) / vec2(uRect.z * 0.5, uRect.w * 0.75));
  float a = r < 0.5 ? mix(0.55, 0.2, r / 0.5) : mix(0.2, 0.0, clamp((r - 0.5) / 0.5, 0.0, 1.0));
  o = vec4(uColor * a * uI, 0.0);
}`;

function compile(gl: WebGL2RenderingContext, vs: string, fs: string): WebGLProgram | null {
  const p = gl.createProgram();
  for (const [type, src] of [
    [gl.VERTEX_SHADER, vs],
    [gl.FRAGMENT_SHADER, fs],
  ] as const) {
    const s = gl.createShader(type);
    if (!s) return null;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) {
      throw new Error(`shader: ${gl.getShaderInfoLog(s)}`);
    }
    gl.attachShader(p, s);
  }
  gl.bindAttribLocation(p, 0, "aPos");
  gl.bindAttribLocation(p, 1, "aColor");
  gl.bindAttribLocation(p, 2, "aEdge");
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) {
    throw new Error(`program: ${gl.getProgramInfoLog(p)}`);
  }
  return p;
}

interface Target {
  fb: WebGLFramebuffer;
  tex: WebGLTexture;
  w: number;
  h: number;
}

function target(gl: WebGL2RenderingContext, w: number, h: number, old: Target | null): Target {
  if (old && old.w === w && old.h === h) return old;
  if (old) {
    gl.deleteFramebuffer(old.fb);
    gl.deleteTexture(old.tex);
  }
  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  const fb = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
  return { fb, tex, w, h };
}

/** A line of soft-edged quads along `pts` (x, y pairs), one colour and alpha per point. */
function pushLine(
  out: Float32Array,
  at: number,
  pts: number[],
  rgb: readonly number[],
  alpha: number,
  width: number,
): number {
  let o = at;
  const hw = width / 2;
  const ext = hw + SOFT_PX + 1;
  for (let i = 0; i + 3 < pts.length; i += 2) {
    const ax = pts[i] ?? 0;
    const ay = pts[i + 1] ?? 0;
    const bx = pts[i + 2] ?? 0;
    const by = pts[i + 3] ?? 0;
    const len = Math.hypot(bx - ax, by - ay) || 1;
    const nx = (-(by - ay) / len) * ext;
    const ny = ((bx - ax) / len) * ext;
    for (const [x, y, d] of [
      [ax + nx, ay + ny, ext],
      [ax - nx, ay - ny, -ext],
      [bx + nx, by + ny, ext],
      [ax - nx, ay - ny, -ext],
      [bx - nx, by - ny, -ext],
      [bx + nx, by + ny, ext],
    ] as const) {
      out.set([x, y, rgb[0] ?? 1, rgb[1] ?? 1, rgb[2] ?? 1, alpha, d, hw, SOFT_PX], o);
      o += STRIDE;
    }
  }
  return o;
}

export function webglRenderer(
  canvas: HTMLCanvasElement,
  opts: { preserve?: boolean } = {},
): ShowRenderer | null {
  const gl = canvas.getContext("webgl2", {
    alpha: false,
    antialias: false,
    depth: false,
    premultipliedAlpha: true,
    preserveDrawingBuffer: opts.preserve ?? false,
  });
  if (!gl) return null;
  const geo = compile(gl, VERT_GEO, FRAG_GEO);
  const plain = compile(gl, VERT_FULL, FRAG_PLAIN);
  const bright = compile(gl, VERT_FULL, FRAG_BRIGHT);
  const blur = compile(gl, VERT_FULL, FRAG_BLUR);
  const compose = compile(gl, VERT_FULL, FRAG_COMPOSE);
  const pulse = compile(gl, VERT_FULL, FRAG_PULSE);
  if (!geo || !plain || !bright || !blur || !compose || !pulse) return null;
  const u = (p: WebGLProgram, n: string) => gl.getUniformLocation(p, n);
  // biome-ignore lint/correctness/useHookAtTopLevel: WebGL's useProgram, not a React hook
  const program = (p: WebGLProgram) => gl.useProgram(p);

  // A full-screen triangle.
  const fullVao = gl.createVertexArray();
  gl.bindVertexArray(fullVao);
  const fullBuf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, fullBuf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

  // Ridges: one vertex buffer rewritten each frame, one index pattern repeated per ridge.
  const geoVao = gl.createVertexArray();
  gl.bindVertexArray(geoVao);
  const vbuf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, vbuf);
  for (const [loc, size, off] of [
    [0, 2, 0],
    [1, 4, 2],
    [2, 3, 6],
  ] as const) {
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, size, gl.FLOAT, false, STRIDE * 4, off * 4);
  }
  const ibuf = gl.createBuffer();
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ibuf);
  let capacity = 0;
  let verts = new Float32Array(0);
  const ensure = (ridges: number) => {
    if (ridges <= capacity) return;
    capacity = Math.max(ridges, Math.ceil(capacity * 1.5), 256);
    const idx = new Uint32Array(capacity * RIDGE_INDICES);
    let k = 0;
    for (let r = 0; r < capacity; r++) {
      const b = r * RIDGE_VERTS;
      // The sung line first: under this ridge's fill, over the ridges behind.
      const t = b + THREAD_AT;
      idx.set([t, t + 1, t + 2, t + 1, t + 3, t + 2], k);
      k += 6;
      for (let i = 0; i < SEGMENTS; i++) {
        // Fill: profile point i, i+1 over their ground points.
        const p = b + i;
        const g = b + RIDGE_POINTS + i;
        idx.set([p, p + 1, g + 1, p, g + 1, g], k);
        k += 6;
      }
      for (let i = 0; i < SEGMENTS; i++) {
        const q = b + FILL_VERTS + i * 4;
        idx.set([q, q + 1, q + 2, q + 1, q + 3, q + 2], k);
        k += 6;
      }
    }
    gl.bindVertexArray(geoVao);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ibuf);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, idx, gl.STATIC_DRAW);
    verts = new Float32Array(capacity * RIDGE_VERTS * STRIDE);
    gl.bindBuffer(gl.ARRAY_BUFFER, vbuf);
    gl.bufferData(gl.ARRAY_BUFFER, verts.byteLength, gl.DYNAMIC_DRAW);
  };
  // Lines that are not ridges (the now line, the gate): plain triangles.
  const extraVao = gl.createVertexArray();
  gl.bindVertexArray(extraVao);
  const ebuf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, ebuf);
  for (const [loc, size, off] of [
    [0, 2, 0],
    [1, 4, 2],
    [2, 3, 6],
  ] as const) {
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, size, gl.FLOAT, false, STRIDE * 4, off * 4);
  }
  const extra = new Float32Array(64 * 6 * STRIDE);
  gl.bindVertexArray(null);

  let sceneT: Target | null = null;
  let bloomA: Target | null = null;
  let bloomB: Target | null = null;
  const top = hexRgb(PLAIN_HORIZON);
  const bottom = hexRgb(PLAIN_BOTTOM);

  const fillRidges = (f: Frame): number => {
    ensure(f.ridges.length);
    let o = 0;
    for (const r of f.ridges) {
      const [fr, fg, fb] = r.fill;
      // Fill: profile points, then the ground under each.
      for (let i = 0; i < RIDGE_POINTS; i++) {
        verts.set(
          [r.points[i * 2] ?? 0, r.points[i * 2 + 1] ?? 0, fr, fg, fb, 1, 0, SOLID, SOFT_PX],
          o,
        );
        o += STRIDE;
      }
      for (let i = 0; i < RIDGE_POINTS; i++) {
        verts.set([r.points[i * 2] ?? 0, r.baseY, fr, fg, fb, 1, 0, SOLID, SOFT_PX], o);
        o += STRIDE;
      }
      // Line: a quad per segment, each end its own colour and alpha.
      const hw = r.lineWidth / 2;
      // A washed ridge (reverb, SH-10) loses its edge: a wider soft band, a fainter core.
      const soft = SOFT_PX + WASH_PX * r.wash;
      const ext = hw + soft + 1;
      for (let i = 0; i < SEGMENTS; i++) {
        const ax = r.points[i * 2] ?? 0;
        const ay = r.points[i * 2 + 1] ?? 0;
        const bx = r.points[i * 2 + 2] ?? 0;
        const by = r.points[i * 2 + 3] ?? 0;
        const len = Math.hypot(bx - ax, by - ay) || 1;
        const nx = (-(by - ay) / len) * ext;
        const ny = ((bx - ax) / len) * ext;
        const aa =
          r.brightness * (r.fullWidth ? Math.max(BAR_FLOOR, r.raised[i] ?? 0) : (r.raised[i] ?? 0));
        const ab =
          r.brightness *
          (r.fullWidth ? Math.max(BAR_FLOOR, r.raised[i + 1] ?? 0) : (r.raised[i + 1] ?? 0));
        const ca = i * 3;
        const cb = ca + 3;
        const c = r.colours;
        verts.set(
          [ax + nx, ay + ny, c[ca] ?? 1, c[ca + 1] ?? 1, c[ca + 2] ?? 1, aa, ext, hw, soft],
          o,
        );
        verts.set(
          [ax - nx, ay - ny, c[ca] ?? 1, c[ca + 1] ?? 1, c[ca + 2] ?? 1, aa, -ext, hw, soft],
          o + STRIDE,
        );
        verts.set(
          [bx + nx, by + ny, c[cb] ?? 1, c[cb + 1] ?? 1, c[cb + 2] ?? 1, ab, ext, hw, soft],
          o + 2 * STRIDE,
        );
        verts.set(
          [bx - nx, by - ny, c[cb] ?? 1, c[cb + 1] ?? 1, c[cb + 2] ?? 1, ab, -ext, hw, soft],
          o + 3 * STRIDE,
        );
        o += 4 * STRIDE;
      }
      // The sung line: one soft-edged quad, or four transparent vertices.
      const th = r.thread;
      if (th && th.alpha > 0) {
        const thw = th.width / 2;
        const tex = thw + SOFT_PX + 1;
        const len = Math.hypot(th.x1 - th.x0, th.y1 - th.y0) || 1;
        const nx = (-(th.y1 - th.y0) / len) * tex;
        const ny = ((th.x1 - th.x0) / len) * tex;
        const [tr, tg, tb] = THREAD_RGB;
        verts.set([th.x0 + nx, th.y0 + ny, tr, tg, tb, th.alpha, tex, thw, SOFT_PX], o);
        verts.set([th.x0 - nx, th.y0 - ny, tr, tg, tb, th.alpha, -tex, thw, SOFT_PX], o + STRIDE);
        verts.set(
          [th.x1 + nx, th.y1 + ny, tr, tg, tb, th.alpha, tex, thw, SOFT_PX],
          o + 2 * STRIDE,
        );
        verts.set(
          [th.x1 - nx, th.y1 - ny, tr, tg, tb, th.alpha, -tex, thw, SOFT_PX],
          o + 3 * STRIDE,
        );
      } else {
        verts.fill(0, o, o + 4 * STRIDE);
      }
      o += 4 * STRIDE;
    }
    return o;
  };

  const drawFull = () => {
    gl.bindVertexArray(fullVao);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };

  const drawScene = (f: Frame, w: number, h: number) => {
    gl.viewport(0, 0, w, h);
    gl.disable(gl.BLEND);
    program(plain);
    gl.uniform2f(u(plain, "uSize"), f.width, f.height);
    gl.uniform1f(u(plain, "uHorizon"), f.horizonY);
    gl.uniform1f(u(plain, "uBand"), horizonAlpha(f.horizon));
    gl.uniform3f(u(plain, "uTop"), top[0], top[1], top[2]);
    gl.uniform3f(u(plain, "uBottom"), bottom[0], bottom[1], bottom[2]);
    drawFull();
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    program(geo);
    gl.uniform2f(u(geo, "uSize"), f.width, f.height);
    const used = fillRidges(f);
    if (used > 0) {
      gl.bindVertexArray(geoVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, vbuf);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, verts, 0, used);
      gl.drawElements(gl.TRIANGLES, f.ridges.length * RIDGE_INDICES, gl.UNSIGNED_INT, 0);
    }
    // The now line and the gate.
    let o = pushLine(
      extra,
      0,
      [f.now.x0, f.now.y, f.now.x1, f.now.y],
      NOW_LINE.rgb,
      nowAlpha(f.now.light),
      nowWidth(f.now.light),
    );
    if (f.gate) {
      const pts: number[] = [];
      archPath(f.gate, (x, y) => pts.push(x, y));
      o = pushLine(extra, o, pts, f.gate.skipping ? GATE.warn : GATE.rgb, GATE.alpha, GATE.width);
    }
    gl.bindVertexArray(extraVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, ebuf);
    gl.bufferData(gl.ARRAY_BUFFER, extra.subarray(0, o), gl.STREAM_DRAW);
    gl.drawArrays(gl.TRIANGLES, 0, o / STRIDE);
  };

  return {
    kind: "webgl",
    draw(f, o: DrawOptions) {
      if (gl.isContextLost()) return;
      const w = Math.max(1, Math.round(f.width * o.ratio));
      const h = Math.max(1, Math.round(f.height * o.ratio));
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      if (o.bloom > 0) {
        sceneT = target(gl, w, h, sceneT);
        const bw = Math.max(1, Math.round(w * o.bloom));
        const bh = Math.max(1, Math.round(h * o.bloom));
        bloomA = target(gl, bw, bh, bloomA);
        bloomB = target(gl, bw, bh, bloomB);
        gl.bindFramebuffer(gl.FRAMEBUFFER, sceneT.fb);
        drawScene(f, w, h);
        gl.disable(gl.BLEND);
        // Bright parts, smaller.
        gl.bindFramebuffer(gl.FRAMEBUFFER, bloomA.fb);
        gl.viewport(0, 0, bw, bh);
        program(bright);
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, sceneT.tex);
        gl.uniform1i(u(bright, "uTex"), 0);
        gl.uniform2f(u(bright, "uTexel"), 1 / w, 1 / h);
        drawFull();
        // Blurred across, then down.
        program(blur);
        gl.uniform1i(u(blur, "uTex"), 0);
        for (const [src, dst, dx, dy] of [
          [bloomA, bloomB, 1 / bw, 0],
          [bloomB, bloomA, 0, 1 / bh],
          [bloomA, bloomB, 2 / bw, 0],
          [bloomB, bloomA, 0, 2 / bh],
          [bloomA, bloomB, 4 / bw, 0],
          [bloomB, bloomA, 0, 4 / bh],
        ] as const) {
          gl.bindFramebuffer(gl.FRAMEBUFFER, dst.fb);
          gl.bindTexture(gl.TEXTURE_2D, src.tex);
          gl.uniform2f(u(blur, "uDir"), dx, dy);
          drawFull();
        }
        // Back onto the screen: the scene and its glow.
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        gl.viewport(0, 0, w, h);
        program(compose);
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, sceneT.tex);
        gl.uniform1i(u(compose, "uScene"), 0);
        gl.activeTexture(gl.TEXTURE1);
        gl.bindTexture(gl.TEXTURE_2D, bloomA.tex);
        gl.uniform1i(u(compose, "uBloom"), 1);
        gl.uniform1f(u(compose, "uStrength"), BLOOM_STRENGTH);
        drawFull();
        gl.activeTexture(gl.TEXTURE0);
      } else {
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        drawScene(f, w, h);
      }
      // The pulse: added on top, inside its box, after the bloom so it cannot spread.
      if (!o.noPulse && f.pulse.intensity > 0) {
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.ONE, gl.ONE);
        program(pulse);
        gl.uniform4f(u(pulse, "uRect"), f.pulse.x, f.pulse.y, f.pulse.w, f.pulse.h);
        gl.uniform2f(u(pulse, "uSize"), f.width, f.height);
        gl.uniform1f(u(pulse, "uI"), f.pulse.intensity);
        gl.uniform3f(u(pulse, "uColor"), PULSE_RGB[0], PULSE_RGB[1], PULSE_RGB[2]);
        drawFull();
      }
    },
    destroy() {
      for (const t of [sceneT, bloomA, bloomB]) {
        if (!t) continue;
        gl.deleteFramebuffer(t.fb);
        gl.deleteTexture(t.tex);
      }
      for (const b of [fullBuf, vbuf, ibuf, ebuf]) gl.deleteBuffer(b);
      for (const p of [geo, plain, bright, blur, compose, pulse]) gl.deleteProgram(p);
    },
  };
}
