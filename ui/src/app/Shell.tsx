// The frame the console sits in: the skip link, the connection and library banners, and the
// show filling the rest of the window. The show's top bar carries the views (SH-06); Library,
// Set log and Health open as sheets over the show (SH-08), so there is no header and no
// health strip: the top bar's health dot reports the faults, the Health sheet the detail.

import { type ReactNode, useId } from "react";
import { useStatus } from "../api/hooks.tsx";
import { ConnectionBanner } from "./ConnectionBanner.tsx";
import { LibraryBanner } from "./music.tsx";
import s from "./shell.module.css";

export function Shell({ children }: { children: ReactNode }) {
  const connection = useStatus((st) => st.connection);
  // Exposed for end-to-end tests: a restart of the engine changes it.
  const session = useStatus((st) => st.status?.session_id ?? "");
  const main = useId();
  return (
    <div className={s.showShell} data-session={session}>
      <a
        className={s.skip}
        href={`#${main}`}
        onClick={(e) => {
          e.preventDefault();
          document.getElementById(main)?.focus();
        }}
      >
        Skip to content
      </a>
      <ConnectionBanner />
      <LibraryBanner />
      <main
        id={main}
        className={s.showMain}
        tabIndex={-1}
        data-dimmed={connection !== "live" && connection !== "connecting"}
      >
        {children}
      </main>
    </div>
  );
}
