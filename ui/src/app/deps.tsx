// What the app is built from: the status store and the API client. Real ones talk to the
// engine; tests and mock mode pass their own.

import { createContext, type ReactNode, useContext } from "react";
import type { Client } from "../api/client.ts";

const ClientContext = createContext<Client | null>(null);

export function ClientProvider({ client, children }: { client: Client; children: ReactNode }) {
  return <ClientContext.Provider value={client}>{children}</ClientContext.Provider>;
}

export function useClient(): Client {
  const client = useContext(ClientContext);
  if (!client) throw new Error("useClient outside <ClientProvider>");
  return client;
}
