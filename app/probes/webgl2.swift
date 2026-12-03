// The smallest program that could fail (RL-06, ADR 0040): a window with a WKWebView that
// draws with WebGL2 for a few seconds, then prints what it measured and quits.
//
//   swiftc -O app/probes/webgl2.swift -o target/app-probe-webgl2 && target/app-probe-webgl2
//
// It prints one JSON line: whether a WebGL2 context was made, the renderer, and the frame
// rate requestAnimationFrame reached while every frame redrew a full-window shader.

import AppKit
import WebKit

let page = """
<!doctype html><html><body style="margin:0;background:#000">
<canvas id="c" width="1280" height="720" style="width:100vw;height:100vh"></canvas>
<script>
const report = (o) => window.webkit.messageHandlers.probe.postMessage(JSON.stringify(o));
const c = document.getElementById("c");
const gl = c.getContext("webgl2", { antialias: false, powerPreference: "high-performance" });
if (!gl) { report({ webgl2: false }); } else {
  const dbg = gl.getExtension("WEBGL_debug_renderer_info");
  const renderer = dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
  const vs = `#version 300 es
  in vec2 p; void main(){ gl_Position = vec4(p, 0.0, 1.0); }`;
  const fs = `#version 300 es
  precision highp float; uniform float t; out vec4 o;
  void main(){ vec2 u = gl_FragCoord.xy / 720.0;
    float g = 0.0; for (int i = 0; i < 24; i++) { g += 0.02 / abs(sin(u.x * 6.0 + t + float(i)) - u.y + 0.5); }
    o = vec4(g * 0.2, g * 0.5, g, 1.0); }`;
  const sh = (type, src) => { const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; };
  const pr = gl.createProgram();
  gl.attachShader(pr, sh(gl.VERTEX_SHADER, vs)); gl.attachShader(pr, sh(gl.FRAGMENT_SHADER, fs));
  gl.linkProgram(pr); gl.useProgram(pr);
  const buf = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1, 3,-1, -1,3]), gl.STATIC_DRAW);
  const loc = gl.getAttribLocation(pr, "p"); gl.enableVertexAttribArray(loc);
  gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
  const tl = gl.getUniformLocation(pr, "t");
  const gaps = []; let last = 0; const start = performance.now();
  const frame = (now) => {
    if (last) gaps.push(now - last); last = now;
    gl.uniform1f(tl, now / 1000); gl.drawArrays(gl.TRIANGLES, 0, 3);
    if (now - start < 5000) { requestAnimationFrame(frame); return; }
    const sorted = gaps.slice(1).sort((a, b) => a - b);
    const q = (p) => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))];
    report({ webgl2: true, renderer, version: gl.getParameter(gl.VERSION),
      frames: gaps.length, fps: gaps.length / ((now - start) / 1000),
      gap_ms_p50: q(0.5), gap_ms_p99: q(0.99), gap_ms_max: sorted[sorted.length - 1] });
  };
  requestAnimationFrame(frame);
  // A hidden page (screen locked, window covered) gets no animation frames at all.
  setTimeout(() => {
    if (!gaps.length) report({ webgl2: true, renderer, version: gl.getParameter(gl.VERSION),
      frames: 0, visibility: document.visibilityState });
  }, 2000);
}
</script></body></html>
"""

final class Probe: NSObject, NSApplicationDelegate, WKScriptMessageHandler {
    var window: NSWindow?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let config = WKWebViewConfiguration()
        config.userContentController.add(self, name: "probe")
        let frame = NSRect(x: 0, y: 0, width: 1280, height: 720)
        let web = WKWebView(frame: frame, configuration: config)
        let window = NSWindow(
            contentRect: frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.contentView = web
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
        self.window = window
        web.loadHTMLString(page, baseURL: URL(string: "http://127.0.0.1/"))
    }

    func userContentController(
        _ userContentController: WKUserContentController, didReceive message: WKScriptMessage
    ) {
        print(message.body)
        NSApp.terminate(nil)
    }
}

let app = NSApplication.shared
let probe = Probe()
app.delegate = probe
app.setActivationPolicy(.regular)
app.run()
