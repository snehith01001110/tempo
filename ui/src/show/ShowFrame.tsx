// The show on the fixture set, for the mock-ups, the look book and the frame budget (SH-03,
// SH-04): `#/mock/show` in a kit build. The query sets what is drawn:
// `?story=blend|cut|echo|stems|loop|edm|pop|tease|mashup|brake|wash|roll&at=<output s>&hold=1&renderer=webgl|canvas&level=<0..5>&pulse=0&unmatched=1&reduce=1`.
// With `hold=1` it draws the frame at `at` and stops; without, it plays on from `at`.
// `moments=1` (with `since`, `cause`, `rank`, `skip=1`) adds the DJ's choices as moments;
// `hud=1` adds the words over the show (title, countdown, song strip) as the console shows
// them; `tags=1` gives the songs a long title and an artist; `state=empty|analysing|ready|
// failed|stopped|lost` shows a still state (stopped and lost over the picture at `at`);
// `sheet=library|log|health` draws that sheet over the show with the top bar, on the recorded
// set's last status, library and transitions (SH-08). `inspect=next|played` opens the
// inspector on the story's transition, as the
// next one (Take beside the others) or as played and measured (SH-07); `inspect=auditioned`
// on the recorded transition an audition settled, and `inspect=repaired` on it as repaired
// (SH-10). `link=title_word|double|era|lift|contrast|words5` gives the story's transition a
// link made by hand (`LINK_MOCKS`), for the link caption (SH-10, TX-11).

import { type ReactNode, useCallback, useEffect, useMemo } from "react";
import { StatusProvider } from "../api/hooks.tsx";
import { recordedSetLog, replayClient, replaySocket } from "../api/mock.ts";
import { StatusStore } from "../api/status.ts";
import { ClientProvider } from "../app/deps.tsx";
import { ToastProvider } from "../app/toasts.tsx";
import { LostVeil } from "../display/Other.tsx";
import { recordedLibrary, recordedSet, recordedVisuals } from "../test/recording.ts";
import { Inspector } from "./Inspector.tsx";
import { plainInput } from "./live.ts";
import {
  auditionedTransition,
  engineFrames,
  fixtureVisuals,
  linkFrames,
  lookbook,
  MEASURED_OK,
  measuredByAudition,
  mixFrames,
  onTheBar,
  proofFrames,
  repairedTransition,
  SOLO,
  STORIES,
  type Story,
  storyAt,
  storyMoments,
  storyTransition,
  wordFrames,
} from "./lookbook.ts";
import { Sheet, sheetOf } from "./Sheet.tsx";
import { ShowCanvas } from "./ShowCanvas.tsx";
import { TopBar } from "./ShowControls.tsx";
import { Stage } from "./Stage.tsx";
import { Still, type StillKind } from "./Still.tsx";
import { frozenAt } from "./scene.ts";
import type { UpNext } from "./upnext.ts";

const STILLS: StillKind[] = ["empty", "analysing", "ready", "failed", "stopped"];

/** Fixture songs with the tags a real library has: a long title and an artist (fictional). */
function tagged() {
  const v = fixtureVisuals();
  let n = 0;
  for (const [id, d] of v.details) {
    n += 1;
    v.details.set(id, {
      ...d,
      track: {
        ...d.track,
        title: `A Song Title Long Enough To Need An Ellipsis, Part ${n} (Extended Mix)`,
        artist: `The Fixture Ensemble ${n}`,
      },
    });
  }
  return v;
}

/** The console's providers on the recorded set's last status (held), for the sheets. */
function Recorded({ children }: { children: ReactNode }) {
  const { store, client } = useMemo(() => {
    const last = [...recordedSet].reverse().find((e) => "status" in e && e.status.playing);
    const client = replayClient(recordedSet, recordedLibrary);
    // The recording's set log, with the running transition's recorded detail.
    client.getSetLog = async () => ({
      session_id: "mock",
      transitions: recordedSetLog(recordedSet, recordedVisuals.transitions.running),
    });
    return {
      store: new StatusStore({
        url: "mock",
        createSocket: replaySocket(last ? [last] : [], 3_600_000),
      }),
      client,
    };
  }, []);
  return (
    <StatusProvider store={store}>
      <ClientProvider client={client}>
        <ToastProvider>{children}</ToastProvider>
      </ClientProvider>
    </StatusProvider>
  );
}

export function ShowFrame({ search }: { search: string }) {
  const q = useMemo(() => new URLSearchParams(search), [search]);
  const { at, hold } = frozenAt(search);
  const st = q.get("story");
  const story: Story = STORIES.find((x) => x === st) ?? "blend";
  const skipping = q.get("skip") === "1";
  const input = useMemo(
    () =>
      storyAt(q.get("tags") === "1" ? tagged() : fixtureVisuals(), story, {
        unmatched: q.get("unmatched") === "1",
        reduceMotion: q.get("reduce") === "1",
        skipping,
      }),
    [story, q, skipping],
  );
  // The moments (SH-05): `moments=1`, with `since=<output s>` when the choice was made,
  // `cause=request|nudge|skip`, `rank=<n>` for the chosen song's rank by step cost.
  const momentsFn = useMemo(() => {
    if (q.get("moments") !== "1") return undefined;
    const since = q.get("since");
    const cause = q.get("cause");
    const rank = q.get("rank");
    const link = q.get("link");
    return storyMoments(q.get("tags") === "1" ? tagged() : fixtureVisuals(), story, {
      skipping,
      ...(since === null ? {} : { since: Number(since) }),
      ...(cause === "request" || cause === "nudge" || cause === "skip" ? { cause } : {}),
      ...(rank === null ? {} : { rank: Number(rank) }),
      ...(link === null ? {} : { link }),
    });
  }, [q, story, skipping]);
  const clock = useMemo(() => {
    const from = at ?? 0;
    if (hold) return () => from;
    const start = performance.now();
    return () => from + (performance.now() - start) / 1000;
  }, [at, hold]);
  // The look book's frames and a bar line, for the end-to-end checks (SH-03).
  useEffect(() => {
    const v = fixtureVisuals();
    (window as unknown as { __djLookbook: unknown }).__djLookbook = {
      frames: lookbook(v),
      mix: mixFrames(v),
      engine: engineFrames(v),
      words: wordFrames(v),
      proof: proofFrames(v),
      links: linkFrames(v),
      bar: onTheBar(v),
    };
  }, []);
  const r = q.get("renderer");
  const level = Number(q.get("level") ?? "0");
  const renderer = r === "canvas" || r === "webgl" ? r : "auto";
  const state = q.get("state");
  const plain = useMemo(() => plainInput(), []);
  const plainFn = useCallback(() => plain, [plain]);
  const zero = useCallback(() => 0, []);
  const next = useMemo(() => {
    const i = input(at ?? 0);
    const tr = i.next ? i.transitions.find((x) => x.id === i.next?.id) : undefined;
    const to = tr ? i.visuals.details.get(tr.to)?.track : undefined;
    return tr
      ? {
          start_s: tr.start_s,
          skipping: i.next?.skipping ?? false,
          title: to ? to.title?.trim() || to.name : null,
        }
      : null;
  }, [input, at]);

  if (state === "lost" || (state && STILLS.includes(state as StillKind))) {
    const kind = state as StillKind | "lost";
    const overPicture = kind === "stopped" || kind === "lost";
    const still =
      kind === "lost" ? null : (
        <Still
          kind={kind}
          folder="/Users/dj/Music/Friday"
          pending={kind === "analysing" ? 107 : null}
          startsAfter={kind === "analysing" ? 6 : null}
          startsInS={kind === "analysing" ? 75 : null}
          message={kind === "failed" ? "no playable tracks in the folder" : null}
        />
      );
    return (
      <main style={{ position: "fixed", inset: 0 }}>
        <Stage
          input={overPicture ? input : plainFn}
          clock={overPicture ? clock : zero}
          hold
          next={kind === "lost" ? next : null}
          renderer={renderer}
          dimmed={overPicture}
          words={kind === "lost"}
          hudChildren={still}
        />
        {kind === "lost" && <LostVeil />}
      </main>
    );
  }
  const sheet = sheetOf(q.get("sheet") ?? "");
  if (sheet) {
    return (
      <Recorded>
        <main style={{ position: "fixed", inset: 0 }}>
          <Stage
            input={input}
            clock={clock}
            hold={hold}
            next={next}
            renderer={renderer}
            reduceMotion={q.get("reduce") === "1"}
            bar
          >
            <Sheet kind={sheet} onClose={() => undefined} />
            <TopBar onKeys={() => undefined} sheet={sheet} />
          </Stage>
        </main>
      </Recorded>
    );
  }
  const inspect = q.get("inspect");
  if (
    inspect === "next" ||
    inspect === "played" ||
    inspect === "auditioned" ||
    inspect === "repaired"
  ) {
    const v = fixtureVisuals();
    // `auditioned`: the recorded transition an audition settled, as played (measured by its
    // audition); `repaired`: the same as a repair would have left it, as next (SH-10).
    const d =
      inspect === "auditioned"
        ? auditionedTransition()
        : inspect === "repaired"
          ? repairedTransition()
          : storyTransition(v, story);
    if (inspect === "played") d.measured = { ...MEASURED_OK };
    if (inspect === "auditioned") d.measured = measuredByAudition(d);
    const played = inspect === "played" || inspect === "auditioned";
    const names = new Map([...v.details.values()].map((x) => [x.track.id, x.track]));
    return (
      <Recorded>
        <main style={{ position: "fixed", inset: 0 }}>
          <Stage
            input={input}
            clock={clock}
            hold={hold}
            next={next}
            renderer={renderer}
            reduceMotion={q.get("reduce") === "1"}
            {...(momentsFn ? { moments: momentsFn } : {})}
            bar
            inspecting
          >
            <Inspector
              detail={d}
              visuals={v}
              names={names}
              now={played ? d.end_s + 30 : (at ?? 0)}
              next={!played}
              onTake={() => undefined}
              onClose={() => undefined}
            />
            <TopBar onKeys={() => undefined} sheet={null} />
          </Stage>
        </main>
      </Recorded>
    );
  }
  if (q.get("hud") === "1") {
    // `console=1`: the console's Now screen with the controls at rest (owner requests): the
    // larger title, the Up next card (revealing the choice with `moments=1&since=`), and the
    // mix panel around the story's transition.
    const onConsole = q.get("console") === "1";
    const v = q.get("tags") === "1" ? tagged() : fixtureVisuals();
    // A song alone (SH-10) has no transition: no card, no mix panel.
    const tr = SOLO[story] ? null : storyTransition(v, story, { skipping });
    const to = tr ? v.details.get(tr.to) : undefined;
    const upNext = (t: number): UpNext | null =>
      tr && to && t < tr.start_s
        ? {
            track: {
              id: to.track.id,
              name: to.track.name,
              title: to.track.title,
              artist: to.track.artist,
            },
            art: to.art,
            template: tr.template,
            params: tr.spec.params,
            start_s: tr.start_s,
            skipping,
          }
        : null;
    return (
      <main style={{ position: "fixed", inset: 0 }}>
        <Stage
          input={input}
          clock={clock}
          hold={hold}
          next={next}
          renderer={renderer}
          level={Number.isFinite(level) ? level : 0}
          noPulse={q.get("pulse") === "0"}
          reduceMotion={q.get("reduce") === "1"}
          {...(momentsFn ? { moments: momentsFn } : {})}
          {...(onConsole ? { bar: true, noTiles: true, upNext, mix: () => (tr ? [tr] : []) } : {})}
        />
      </main>
    );
  }
  return (
    <main style={{ position: "fixed", inset: 0 }}>
      <ShowCanvas
        input={input}
        clock={clock}
        hold={hold}
        renderer={renderer}
        level={Number.isFinite(level) ? level : 0}
        noPulse={q.get("pulse") === "0"}
      />
    </main>
  );
}
