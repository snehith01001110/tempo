// The app's window (RL-06, ADR 0040). Inside the app the console runs in a WKWebView, and the
// app offers what a page cannot do well itself through one message handler, `djShell`: the
// native folder picker, which macOS trusts without a privacy prompt where a typed path is not.
// In a browser there is no handler and the console asks the engine instead
// (`POST /v1/library/pick`).

/** The app's message handler: `postMessage` resolves with the app's answer. */
export interface ShellBridge {
  postMessage(message: unknown): Promise<unknown>;
}

/** The app's bridge when this page runs inside the app, else null. */
export function shellBridge(w: unknown = globalThis.window): ShellBridge | null {
  const handler = (w as { webkit?: { messageHandlers?: { djShell?: unknown } } } | undefined)
    ?.webkit?.messageHandlers?.djShell as Partial<ShellBridge> | undefined;
  return handler && typeof handler.postMessage === "function" ? (handler as ShellBridge) : null;
}

/**
 * Opens the app's native folder picker. Resolves with the chosen folder's path, or null when
 * it was closed without choosing.
 */
export async function shellPickFolder(bridge: ShellBridge): Promise<string | null> {
  const answer = await bridge.postMessage({ op: "pickFolder" });
  return typeof answer === "string" && answer.length > 0 ? answer : null;
}
