// Licences (RL-03): the third-party notices the engine is built with, shown on demand. The text
// is THIRD-PARTY-NOTICES, served by the engine at /v1/licenses.

import { useId, useState } from "react";
import { useClient } from "../../app/deps.tsx";
import { Button, Panel } from "../../design/primitives.tsx";
import s from "./health.module.css";

type State =
  | { kind: "closed" }
  | { kind: "loading" }
  | { kind: "shown"; text: string }
  | {
      kind: "failed";
    };

export function Licences() {
  const client = useClient();
  const [state, setState] = useState<State>({ kind: "closed" });
  const region = useId();
  const open = state.kind !== "closed";
  const toggle = () => {
    if (open) {
      setState({ kind: "closed" });
      return;
    }
    setState({ kind: "loading" });
    client
      .getLicences()
      .then((text) => setState({ kind: "shown", text }))
      .catch(() => setState({ kind: "failed" }));
  };
  return (
    <Panel title="Licences" flat>
      <p className={s.muted}>
        The open-source components this software is built with, and their licences.
      </p>
      <Button aria-expanded={open} aria-controls={region} onClick={toggle}>
        {open ? "Hide licences" : "Show licences"}
      </Button>
      <div id={region} hidden={!open}>
        {state.kind === "loading" && <p className={s.muted}>Loading…</p>}
        {state.kind === "failed" && (
          <p className={s.muted}>The engine did not send the licences. Try again.</p>
        )}
        {state.kind === "shown" && (
          // biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling region must be reachable by keyboard
          <section className={s.notices} aria-label="Third-party notices" tabIndex={0}>
            <pre>{state.text}</pre>
          </section>
        )}
      </div>
    </Panel>
  );
}
