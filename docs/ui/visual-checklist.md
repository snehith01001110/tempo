# Visual checklist

What a person must check by eye, because an agent cannot see the UI (the listening checklist
does the same for ears). The end-to-end tests write screenshots of each state to
`ui/test-results/screens/`; CI keeps them as the `ui-e2e` artifact. Look at those first, then
check the items below on the real setup: the DJ Mac with its sound card, in the booth.
`scripts/console <music folder> --real` runs it the way it will run at an event.

Record each check with the date, the build (commit) and who checked.

## In the booth

- [ ] The track name and the set clock are readable at arm's length in the dark, in the dark
      theme.
- [ ] The Skip button and the navigation are easy to hit on the booth tablet (48 px targets).
- [ ] Nothing on the Now Playing screen moves when nothing is happening: the position bar and
      the clock move, the rest stays still.
- [ ] With "reduce motion" on in macOS, the spinner and the progress bar stop animating.
- [ ] The light theme (macOS in light mode) is readable in daylight.

## States

- [ ] Kill `dj serve` while the page is open: the red banner appears within about a second,
      the badge says "offline" or "reconnecting", the screen dims and keeps the last track.
- [ ] Restart it with `--resume`: the page reconnects on its own and shows the resumed track.
- [ ] Unplug the audio interface while playing: the yellow "clock has stopped" banner appears
      (stalled, not offline), and clears when the device comes back.
- [ ] A refused command (play the current track next, from curl) shows its reason in a toast.

## Skip (M8, ADR 0026)

- [ ] After one Skip, the Transition panel shows an amber "Skipping" badge, the song it will go
      into, the technique and a countdown with its clock time, and "Press Skip again for
      sooner."; after a second Skip the badge reads "Skipping sooner" and the hint is gone
      (`ui/test-results/screens/2-skip-acknowledged.png`).
- [ ] The Skip button's tooltip reads as an ask ("at the next good moment, within a minute").

## Rating a transition (M9, FB-03)

- [ ] During a transition, and until three minutes after it, the Transition panel shows "How
      was that?" with Good and Bad; after a tap the chosen one is outlined and six reason
      chips appear, numbered 1 to 6, with "More…" (`ui/test-results/screens/3b-rated.png`).
- [ ] A chosen chip is filled with the accent colour; the text on it is readable.
- [ ] The card never covers the Skip button or the next track, and the toasts do not hide
      the chips on a 1280 × 720 window.
- [ ] Keys G, B and 1 to 6 work without clicking into the page first, and do nothing while
      typing in a text field.
- [ ] "Saved: it goes into the feedback report." appears within a moment of each tap; with the
      engine stopped, "Not saved: …" and a Retry button appear instead.

## Audio first

The end-to-end audio check runs on a silent virtual device; it is a smoke test. On the real
sound card:

- [ ] Play a set for 30 minutes with the console open in a browser on the same Mac, switching
      views and leaving it in the background. `curl -s localhost:7878/v1/metrics | grep xruns`
      stays at 0, and `dj_render_max_microseconds` stays well under
      `dj_block_budget_microseconds`.
- [ ] Repeat with the console open on a tablet on the LAN instead (needs `--listen` on the
      LAN address and `--allow-host`; see ADR 0019 for what that exposes).
