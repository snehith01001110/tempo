// The product licence (RL-08, ADR 0040): where it stands, and adding a licence file. A build
// without the licence check (every build by default) answers `checked: false`, and then this
// shows nothing at all. In the app the same file can be added from its menu (Add Licence File…).

import { useEffect, useId, useRef, useState } from "react";
import type { LicenceView } from "../../api/types.gen.ts";
import { useClient } from "../../app/deps.tsx";
import { Button, Panel } from "../../design/primitives.tsx";
import s from "./health.module.css";

/** Where the licence stands, in a sentence; exported for tests. */
export function licenceLine(v: LicenceView): string {
  switch (v.state) {
    case "licensed": {
      const who = v.licensee ?? "—";
      const until = v.expires ? `, valid until ${v.expires}` : "";
      return `Licensed to ${who} (version ${v.major ?? "—"}${until}).`;
    }
    case "trial": {
      const days = v.trial_days_left;
      if (days === null) return "Trial.";
      return `Trial: ${days} ${days === 1 ? "day" : "days"} left.`;
    }
    case "ended":
      return "The trial has ended. The set playing finishes; a new set starts once a licence file is added. Nothing is deleted.";
    default:
      return "";
  }
}

export function ProductLicence() {
  const client = useClient();
  const [view, setView] = useState<LicenceView | null>(null);
  const [said, setSaid] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const inputId = useId();
  useEffect(() => {
    let live = true;
    client
      .getLicence()
      .then((v) => live && setView(v))
      // An engine from before the licence endpoint, or one that is down: nothing to show.
      .catch(() => live && setView(null));
    return () => {
      live = false;
    };
  }, [client]);
  if (!view?.checked) return null;

  const add = async (file: File) => {
    setBusy(true);
    try {
      const ack = await client.addLicence(await file.text());
      setView(ack.licence);
      setSaid(ack.accepted ? `Added: ${ack.message}.` : `Not added: ${ack.message}.`);
    } catch {
      setSaid("The engine did not answer. Try again.");
    } finally {
      setBusy(false);
      if (input.current) input.current.value = "";
    }
  };

  return (
    <Panel title="Licence" flat>
      <p>{licenceLine(view)}</p>
      {view.problem && <p>The licence file was not accepted: {view.problem}.</p>}
      <input
        ref={input}
        id={inputId}
        type="file"
        accept=".txt,text/plain"
        hidden
        aria-label="Licence file"
        onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          if (file) void add(file);
        }}
      />
      <Button pending={busy} disabled={busy} onClick={() => input.current?.click()}>
        Add a licence file…
      </Button>
      {said && (
        <p role="status" className={s.muted}>
          {said}
        </p>
      )}
    </Panel>
  );
}
