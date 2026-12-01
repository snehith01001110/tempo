// Sending a command from a screen: a pending flag for the button, and a toast with the result.

import { useCallback, useState } from "react";
import { ApiError, type CommandKind } from "../api/client.ts";
import { useStore } from "../api/hooks.tsx";
import type { Ack } from "../api/types.gen.ts";
import { clock, countdown } from "../design/format.ts";
import { useClient } from "./deps.tsx";
import { useToasts } from "./toasts.tsx";

/** What the toast says for an acknowledgement, given the set clock when it arrived. */
export function ackToast(label: string, ack: Ack, now_s: number | null) {
  if (!ack.accepted) {
    return { title: `${label}: refused`, detail: ack.message, tone: "warn" as const };
  }
  const when =
    ack.effective_at_s === null
      ? ""
      : ` · ${countdown(ack.effective_at_s, now_s ?? ack.effective_at_s)}, at ${clock(ack.effective_at_s)}`;
  return { title: label, detail: `${ack.message}${when}`, tone: "ok" as const };
}

export function useCommand(label: string) {
  const client = useClient();
  const store = useStore();
  const toast = useToasts();
  const [pending, setPending] = useState(false);
  const send = useCallback(
    async (kind: CommandKind): Promise<Ack | null> => {
      setPending(true);
      try {
        const ack = await client.sendCommand(kind);
        toast(
          ackToast(label, ack, store.getSnapshot().status?.now_s ?? null),
          ack.accepted ? 6000 : 10_000,
        );
        return ack;
      } catch (err) {
        const message =
          err instanceof ApiError ? err.message : "Something went wrong sending the command.";
        toast({ title: `${label}: not sent`, detail: message, tone: "danger" }, 10_000);
        return null;
      } finally {
        setPending(false);
      }
    },
    [client, store, toast, label],
  );
  return { send, pending };
}
