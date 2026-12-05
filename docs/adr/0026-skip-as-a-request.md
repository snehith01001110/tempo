# ADR 0026: Skip asks; the DJ answers

Status: Accepted (2026-12-02); amended 2026-12-04 (TX-12), 2026-12-05 (TX-13). Amends ADR 0015 (Skip).

## Context

Skip mixed the planned next song in by an express template within 16 beats of the press, at
the first phrase start or downbeat it found. The owner's brief: pressing skip should be like
asking the DJ "can we please skip this song?"; the DJ decides when and into what, within
about a minute (`docs/transitions/plan.md`, TR-14).

## Decision

- **No transition running:** skip asks the planner for the best way out of the song within
  `planner.requests.skip_max_wait_s` (60 s): the exit (a phrase start from the mix map, never
  inside a fade-out), the next song and the technique are chosen together by cost, with the
  full technique set and the predicted loudness (ADR 0023). Sooner is only a mild preference
  (30 % of an exit's score). A requested song (`play_next`) is the target if there is one;
  otherwise the planner chooses among the songs it would consider next. A song that has just
  arrived first plays `skip_min_stay_s` (20 s).
- **Pressed again while a skip is pending: sooner.** The same next song, starting within
  `skip_max_wait_beats` (8, two bars), with an express template: never a cut. A third press
  changes nothing and says so.
- **During a transition:** as before, the remainder is compressed into 4–8 beats.
- **The acknowledgement says what will happen:** "skipping: blend_bass_swap in 6 s, at bar
  25", "sooner: echo_out in 2 s, at bar 23", with the start time.
- The first skip may choose a cut on the one, as a DJ would; "sooner" may not.

## Consequences

- A skip takes longer to start (up to a minute, typically a phrase or two), and lands on a
  good moment instead of the nearest one; a second press gets the old urgency.
- Still to do in TR-14: the status's pending skip with its reason for the console (TR-17),
  the echo-tail case, logging skips as a signal about the song (TR-16), and the soak's
  invariants for the new behaviour.

## Amendment (2026-12-04, TX-12)

What TR-14 left, decided:

- **A press in a tail is about the song that is leaving.** While a committed transition is
  still sounding after its outgoing song is out (an echo-out's repeats; any technique whose
  end is after its outgoing end), skip answers "transition already finishing" and changes
  nothing. It used to fall through to the song that had just arrived and leave it after its
  minimum stay. The dead-air guard and `play_next` still count the transition as over when
  its outgoing song is out (audio first: the guard must not wait for a tail).
- **A skip chooses as the sequencer does.** Within the window, the options of every family
  whose preconditions hold there (the planner's per-family list and alternates) are weighed
  with the variety terms after what was just played (ADR 0033), so a skip keeps V2 and the
  moment budget. An option whose pivot is outside the window is dropped whatever family
  offers it, so a family added later (TX-09's moments) can never take a skip past its wait.
  "Sooner" still takes the cheapest express technique.
- **Never past the song's last phrase; the planned move when it already leaves in time.**
  When no phrase start (outside a fade-out) lies in the window, the window opens at the
  last one still ahead, even inside the minimum stay. When none is left at all (pressed in
  the song's last phrase) and the planned next transition already leaves the song within
  the window (and no request names another song), it stays:
  the sequencer chose it by its own standards. Both came from a soak whose skips left on a
  bare downbeat where no phrase start remained. Not for the dead-air guard.
- **"Sooner" may leave off the phrase.** Two bars hold a phrase start or a half phrase only
  sometimes; a downbeat is the best they can offer. The scorecard's phrase gate is not
  changed: such transitions are counted as failing it.
- **A mashup passage may answer a skip** only when the whole passage, ramp included, lies in
  the window: the outgoing song is gone within the wait. A skip leaves when asked, not after
  its hooks.
- **A skip auditions its short list inside its window** (TX-04's skip form, 2 candidates
  within 2 s, now with one repair round and three renders at most; no render starts after
  the deadline): the candidates and the repairs are the window's options, and the session
  looks the result up among them.
- **A shortened transition holds the outgoing song until the incoming one sounds.** A
  skip during a running transition fades A from the skip; when B enters later (a tempo
  ramp's lead-in, a tease's gap before the real entry, ADR 0052), A now holds its level
  until B's clip starts and fades after. A skip in a tease's gap faded A for 38 s to near
  silence (a hole of 24 LU) before.
- Planner version 11 (10 is TX-08's): what a skip plays changed.

## Amendment (2026-12-05, TX-13)

- **A press in a tail is answered, not acted on.** The review asked whether the console should
  say so or skip the song that has just arrived. It says so: the answer reads "transition
  already finishing: the last song's tail rings out and the new song stays; skip again once
  the tail ends to leave it", and its `effective_at_s` is the tail's end (it was the outgoing
  song's end, already past, which the console's toast showed as "now"). Acting on it would
  skip a song nobody has heard yet, and a double press (the usual answer to a press that
  seems to do nothing) would skip two; the answer and its time let the operator press again.
