# Listening checklist

Automated tests measure; they cannot hear. Everything below needs a person listening on a
proper system, with real music, before the feature is trusted at an event. Record date,
tracks used and findings next to each item.

## Fixtures (M0)

- [ ] Play a few generated fixtures (`cargo run -p dj-fixtures --release -- fixtures/out`):
      `house_124_am`, `hiphop_85`, `dembow_96`, `swing_96`, `waltz_3_4_120`. Do they sound like
      the musical idiom their name claims (kick on the beat, snare where expected, swing
      audible, chords in the stated key)? Synthetic fixtures that do not sound musical would
      make analysis tests meaningless.
- [ ] `kick_sharp_126` vs `kick_soft_126`: the kicks should sound clearly different while the
      groove is identical.

## Analysis on real tracks (M1)

Use `dj analyze --report` on 20 or more real tracks across genres; it writes a click-overlay WAV
per track (clicks on beats, accented downbeats, a tone at phrase boundaries).

- [ ] Clicks sit on the kick throughout, including kick-only intros and outros and after
      breakdowns. No drift by the end of the track.
- [ ] Accented clicks fall on the musical "one", in kick-only intros too.
- [ ] Phrase tones mark where a DJ would hear a new section start.
- [ ] Beatless intros and breakdowns: clicks continue at the right tempo and land back on the
      kick when drums return.
- [ ] Live-drummer or swung material: clicks follow the band without flamming.
- [ ] Full vs small Beat This! model on the same tracks: note any track where they disagree and
      which one is right.
- [ ] Key: for tracks where the tag and the analysis disagree, which one is right by ear?
- [ ] Percussive or atonal tracks are reported without a key.
- [ ] MP3 gapless: an album with continuous tracks (live or DJ-mix album) shows no gap or
      overlap when the decoded files are concatenated.

## Engine (M2)

- [ ] Isolator EQ: full kills sound like kills (no residual thump on low kill); flat at unity.
- [ ] Bass swap over one beat: no gap, no doubled bass, no click.
- [ ] Time-stretch at ±2%, ±5%, ±10%: artifacts on vocals, pianos and hi-hats.
- [ ] Pitch shift ±1 semitone: vocal and bass quality.
- [ ] Limiter: no audible pumping or distortion at −1 dBTP on loud masters.
- [ ] Filter sweeps: smooth, no zipper noise, resonance not harsh.
- [ ] Echo-out tails: in time, decay naturally, no clicks when the dry signal stops.
- [ ] Fading from bypass into the stretcher as a tempo change starts: inaudible.
- [ ] A track left on the stretcher at ratio 1 after a tempo ramp (ADR 0013): compare with
      bypass on vocals, pianos and hi-hats; is the difference audible?
- [ ] A stretch needed without warning (resampling until the stretcher is warm, then a 20 ms
      fade): any audible pitch wobble?

## Planner (M3)

- [ ] Each template on suitable real pairs: does it sound like a DJ chose it?
- [ ] Cross-genre transitions (echo-out, filter fade, cut on the one): musical, not jarring.
- [ ] Track order: energy arc and key flow feel intentional over a 1-hour render.
- [ ] Loudness: no transition stands out as a jump or dip.
- [ ] Quiet intros: A held up until B's drop, then out over one beat (ADR 0014). Intended, or abrupt?
- [ ] Bass swap moved late (B's intro too quiet to carry): one bassline throughout, no thin moment?
- [ ] Tempo ramps that extend before the overlap: is A's speed change noticeable while it plays alone?
- [ ] Half/double-time blends (85 ↔ 170): does the groove lock?
- [ ] A track pitch-shifted by a semitone for its whole length: acceptable?

## Stems (M6, once a separator exists)

- [ ] Vocal handover in blends: A's vocal leaves before B's enters; does the gap feel natural?
- [ ] Muting a stem leaves no artifacts of the separator audible.
- [ ] htdemucs on rten (M10 ST-02; `dj separate <files> --out <dir> --raw` in the personal
  build, then listen to `<dir>/raw/*.f32` as 44.1 kHz stereo float): drum punch, vocal bleed
  into the other stems, cymbals smeared into "other". The port matches upstream demucs to
  −69 dB or better, so these are the model's own artifacts.
- [ ] The seams every 5.85 s (chunk cross-fades): no level step or swish on held notes.
- [ ] Synthetic fixture vocals land in "other", not "vocals" (measured, ST-02): check a real
  song's vocal stem holds the voice and little else.
- [ ] SCNet against htdemucs, same songs, once SCNet's host code exists (ST-02 trial): which
  has less bleed and better transients. No claim is made either way.
- [ ] M10 ST-04: in the personal build, a set started before separation finishes: the first
  blend between two songs whose stems arrived mid-set (the vocal handover appears) against
  the same pair before; no step in level when a deck switches from the mix to its stems at a
  clip boundary.
- [ ] M10 AN-03: real songs with stems, the vocal lines behind the mix points' "inside a
  line" and "just ended": do they match where the voice sings, through ad-libs, backing
  vocals and reverb tails? Lines were checked against fixtures only.
- [ ] M10 AN-02: on real songs, the breakdowns, builds and drops the analysis marks (ADR 0032;
  `events` in a track's analysis): is each drop where the bass and drums come back, and is a
  "breakdown" a real breakdown and not a quiet verse? On the real set 20 of 107 tracks have a
  drop and 47 a breakdown; there is no truth for either on real music.
- [ ] M10 AN-04: the hook each song is given (its first occurrence and the strongest eight
  bars): is it the chorus a crowd knows, or a verse? Chosen without vocals on 80 of 107 real
  tracks.
- [ ] M10 AN-05: the 5 real tracks that report no key (their best key fits with a correlation
  of 0.25 to 0.29): are they without a key (speech, noise, drums), or tonal songs the detector
  misses?

## Live (M4)

- [ ] `skip` at random moments: never a hard cut, never silence, lands musically.
- [ ] `play_next` and `play_soon` during a running transition.
- [ ] Unplug and replug the audio interface mid-set: recovery without a loud transient.
- [ ] Kill and restart the process mid-set (`--resume`): the fade-in at the saved position sounds intended.
- [ ] `skip` while a track is still ramping after its entry: the echo-out or crossfade sounds intended.
- [ ] A shortened transition (`skip` during a blend): the 4–8 beat exit is not abrupt.
- [ ] Multi-hour run on the real sound system: no glitches heard.

## M10

- [ ] TX-01: quick blends and filter fades the band-aware prediction now allows (holes
  predicted under 3 LU through the high-pass and low-pass sweeps): the dip is not heard.
- [ ] TX-01: blends between two songs not known to sing that stretch 8 to 10 %: the stretch
  is not heard on the instruments.
- [ ] Owner report (ADR 0044): switch macOS's output to a Bluetooth speaker mid-set (Control
  Centre, Sound). The music carries on from the speaker within a second, with a short gap and
  no click; Health's "Output device" row reads 44,100 Hz, converted. Switch back to the Mac's
  speakers or the interface: 48,000 Hz, not converted, again without a click. Then pick a
  headset in hands-free mode (16 or 24 kHz, mono): it plays, duller. Listen for any
  graininess or aliasing in cymbals on the converted outputs (measured: aliases at −137 dB or
  lower, flat to 20 kHz).
- [ ] ST-06 (ADR 0045): in the sellable build (default features, macOS 27), play a set of songs
  without stems and listen at each transition between two sung songs: no line is cut off
  mid-word by the outgoing song's exit, and the incoming voice does not start over the
  outgoing one. The vocal lines come from Apple's activity analysis, which agreed with the
  vocal stem on 86 % of beats over only 7 real songs; note any song where a voice is
  ignored (spoken parts, choirs, vocal chops).
- [ ] EN-01 (ADR 0025): `DJ_LOOP_WAV_DIR=target/loops cargo test --release -p dj-audit
  --test loops` writes a fixture bar looped 16 times and a roll of 4, 2, 1 and ½ beat, each
  native and stretched 4 %. Listen at every wrap: no click, no dip, no flam; the roll stays on
  the grid; the stretched loop sounds as steady as the native one. Then the same on a real
  song with a held note or a vocal across the wrap, once a technique writes loops (TX-08).
  Measured: S17 −2.5 dB at worst (gate 6 dB), the beat after the loop within 1 ms.
- [ ] PF-03 cold start (ADR 0037, the opening): choose a folder never analysed. The set should
  start in about half a minute on one of the folder's first two songs (path order), with the
  rest arriving while it plays. Listen to the opener and the first two transitions: is the
  opening as good as a set that waited for eight songs? Listen for any stutter while the
  opening's two workers run beside the set (measured: 0 underruns at load 50).
- [ ] AN-06: on the real library, pick a song and the three the sound character calls nearest
  (`dj_core::character::CharacterScale` over the library) and the three it calls farthest:
  the near ones sound like the same kind of music (drums, density, how much they sing), the
  far ones do not. Note pairs where tempo or meter alone decided it.
- [ ] EN-04 (ADR 0046): each deck's time-stretcher now starts up to 30 ms early so the four
  decks' heavy steps fall in different blocks. Listen to a stretched blend (rate not 1) on
  the fixtures and a real set: the incoming song's first beats sound as before (no flam, no
  smear at the moment the stretcher takes over). Measured on the fixture set: the same gates
  pass and fail; one transition's worst beat offset moved from 21 to 4 ms.
- [ ] EN-04 gain staging: once a template plays three or four decks at once (TX tickets), the
  master gain dips up to a few dB half a second before the third deck sounds and comes back
  at 6 dB a second. Listen for the dip itself (pumping, a hole before a double drop), and
  whether the passage still sounds squashed. The limiter measure: `limiter_hold_s` in the
  audit.
- [ ] TX-02: echo-outs at each delay (½, ¾ and 1 beat) and tail (1 and 2 bars): the repeats
  sit in time with the outgoing song, and the tail closes without a click or a cut-off repeat.
- [ ] TX-02: filter fades at resonance 1.4: the peak on the moving cutoff is not harsh, and a
  fade that sweeps only one song sounds intended.
- [ ] TX-02: a cut on the one with a beat of silence before it: the gap reads as a drop, not
  as a dropout.
- [ ] TX-02: blends whose bass swaps early (a quarter in) or late (three quarters in): no
  thin stretch or doubled bass around the swap.
- [ ] TX-03: a whole real set with variety: does it still feel samey, and do the cuts (about
  one in four) feel like too many?
- [ ] EN-03 (ADR 0025): `DJ_EFFECTS_WAV_DIR=$PWD/target/effects cargo test --release -p dj-engine
  --test effects` writes each effect on a synthetic signal: a reverb wash (a tone cluster cut
  into a 2 s tail), a bar of clicks frozen in the echo for 8 passes and cut, a brake over one
  beat (native and from a stretched deck), a spin-back at −1 and −3 (on a ramp: listen for
  clicks at the start and end only), the riser at 1 kHz. Listen for: the reverb tail's
  colour (metallic ringing, flutter, a grainy decay), the held loop's seam once a bar (no
  click, no dulling pass after pass), the brake's last tenth (does it die like a platter, or
  buzz?), the stretched brake's first 20 ms (the stretcher fading out under the direct read),
  the riser's hiss (too bright, too narrow?). Then on real songs once TX-09 writes them: does a
  reverb wash, a freeze into a drop, a brake or a spin-back feel earned or cheap; is the riser
  well under the music (TX-09 keeps it at least 12 dB under). All start modest: reverb 2 s,
  riser at most −10 dBFS.
- [ ] ST-05 (ADR 0047): stems now play only inside windows around the spans where a stem moves
  (2 s each side); elsewhere the deck plays the file. On a real set in the personal build,
  listen to a vocal handover from 4 s before it to 4 s after: nothing changes at the moments
  the deck switches between the file and its stems (no click, no change of tone), on a
  stretched blend too. Measured: −136 dB against the file on the direct path, level within
  0.01 dB across the edges when stretched.
- [ ] EN-02 (ADR 0025): clips that name their stems. Render `stem_clips` with a fixture and
  then a real song once TX-07 or TX-08 writes them: an acapella echoed out on its own deck
  while its instrumental plays dry on another (does the echo sit on the voice only; does the
  instrumental stay as it was, with no thinning or phasing where the two decks meet); a hook
  teased without its vocal under another song (does the hole where the voice was sound like a
  part being left out, or like damage). And the rule a measurement made: a song split over two
  decks plays at its own tempo, because two stretched halves differ from the song stretched
  whole by +2 to +3 dB of residual. If a split, stretched passage is ever wanted, listen to
  one against the whole song stretched before relaxing the rule.
- [ ] Split stretcher (ADR 0038, amended in M10): the stretched sound itself is the same
  computation one interval later (a test bounds the difference at 4e-6 of a 0.6 peak), but a
  stretched clip now plays its bypass path 30 ms longer before the stretcher fades in, and
  decks whose clips start together engage up to 8 ms apart. On a set with stretched entries
  (`render --auto` on real music), listen to the first quarter second of each stretched clip:
  any pitch wobble or flam where the stretcher takes over.
- [ ] TX-04: the transitions audition repaired (`audition.repairs` in a record, or the
  audit's "repaired" count): does the repair (a later entry, an echo-out, another family)
  sound better than the first pick did, or only measure better? Render both from the audit's
  clips.
- [ ] TX-04: a transition auditioned in the short form after a skip: no audible difference
  from an unauditioned skip (the audition only chooses; it never delays the cut).
- [ ] TX-05: exits after the hook. In an audit on real music (`report.html`, the transitions
  whose outgoing song has a hook), listen to where the song is left: does it feel finished
  (the hook heard, a line just ended), or cut short? Compare with the same pair in an audit
  with `planner.points.enabled = false`.
- [ ] TX-05: a cut on the one straight onto a drop or hook past the incoming song's first 40 %:
  does entering that late sound like a DJ's moment, or like a song started in the middle?
- [ ] TX-05: a quick blend, echo-out or cut on a half phrase (4 bars into an 8-bar phrase):
  does it land where the music turns, or does it sound early?
- [ ] TX-06: each stem technique on real music with htdemucs stems (personal build; the
  audit's clips of `vocal_safe_blend`, `part_swap`, `drums_bridge`, `acapella_bridge`,
  `half_double_time` and `echo_out/.../vocal`): does the part that is meant to carry (the
  bridging drums, the acapella, B's drums first) carry, or does the mix thin out? Are
  separation artefacts audible where a stem plays alone (a vocal over the other song's beat,
  drums alone under music)?
- [ ] TX-06: a drums bridge between songs whose keys clash: does it sound like no clash at
  all (only A's drums under B), or does A's drum stem bleed pitched sound?
- [ ] TX-06: the vocal-only echo-out: A's instrumental leaves over the build as the echo
  opens. Does the build sound like a deliberate acapella, or like a hole before the drop?
- [ ] TX-06: a part swap: does trading drums, bass, music and vocal one at a time sound like
  one record turning into another, or like two records glued at four seams?
- [ ] TX-07: a mashup passage on real music (personal build, htdemucs stems; the audit's
  clips of `mashup_passage/.../acapella-out` and `acapella-in`): does the vocal sit in the
  other song's key and groove, or does it sound off-key or off-beat against it? Where the
  instrumental is shifted a semitone or two, is the shift heard as wrong (tone, artefacts)?
  Does the instrumental's own vocal bleed through its muted stem? Over 16 or 32 bars, does
  the passage hold interest, or is it too long?
- [ ] TX-07: the map's ranking: listen to a song's best-scored partner and to a partner
  scored just above `min_score` (0.4). Is the best one the better mashup, and is the barely
  admitted one still acceptable?
- [ ] TX-08: tease and recall. In an audit on real music, the transitions named
  `tease_recall/...`: is the teased hook recognisable under A at its level (0.5), and does it
  read as a promise when the song arrives 16 or 32 bars later, or as a mistake? With
  `/no-vocal`, does the hook still read as the hook without its voice?
- [ ] TX-08: the loop-in (`loop_in/...`): does the looped bar sound like a DJ's loop (no
  click at each wrap, the groove intact), and does the release into the song feel like an
  arrival? Compare 4 and 8 passes.
- [ ] TX-12: a skip pressed in an echo-out's tail. The repeats ring out and the song that has
  just arrived stays: does the press sound like it did nothing (the intended answer: the
  song being skipped is already gone), or does the operator expect more?
- [ ] TX-12: a skip pressed while a tease plays (`skip_tease` in `crates/dj-cli/tests`, or
  a live set with a `tease_recall/...` coming): the tease leaves over a quarter of a second
  and A holds until B's real entry, up to half a minute later. Does the fade of the tease
  sound deliberate, and does the wait after the press feel like the skip was heard?
- [ ] TX-12: a skip pressed in a song's last phrase keeps the planned move when it leaves
  within the wait: does the set sound skipped, or merely continued?
- [ ] TX-09: echo hold into a drop (`echo_hold/...`): does the held bar sound frozen and
  deliberate (no click where the dry signal stops or where the hold is cut), and does B land
  as a drop? Compare `moment-4` and `moment-8`; is 8 beats of a held bar too long?
- [ ] TX-09: reverb wash (`reverb_wash/...`): does A dissolve, or does the tail sound like a
  mistake under B's first bars? Is the 2 s tail too long or too short against B's entry?
- [ ] TX-09: roll into a drop (`roll_drop/...`): do the halving loops build tension with no
  click at each jump, and does the high-pass rise sound musical? With `/silence-1`, does the
  silent beat land as a breath before the one, or as a gap?
- [ ] TX-09: drop swap (`drop_swap/...`): does B's drop land where the room expects A's (the
  build pays off), or does the swap sound like a wrong song?
- [ ] TX-09: double drop (`double_drop/...`): do both drops sound together without mud (B's
  bass only, A at half level), and is 16 bars too long? Does A's fade over the last bar
  sound like an exit?
- [ ] TX-09: reset (`reset/...`): does the brake sound like a turntable stopping, and the
  spin-back like a real one (pitch falling, then pulled back), with no click at the end? Does
  the room hear a deliberate break before a very different song?
- [ ] TX-09: the riser (`.../riser`): at 15 dB under A, is it heard at all, and does it add
  tension without sounding cheap? Should it be quieter or gone at style 0.5?
- [ ] TX-10: a set at style 0 and the same seed at style 1 (`dj audit <dir> --style 0` and
  `--style 1`, `set.wav` of each): does style 0 sound like a regular night (songs heard
  out, few moments) and style 1 like a funky one (shorter songs, more moments and
  techniques), and is 0.5 between them?
- [ ] TX-10: the energy waves (a trough, a peak half a wave later, then the release, every 3
  to 5 songs): does the set breathe, or does a release sound like the set losing the room?
- [ ] TX-10: a mashup passage the planner now allows on its map (key labels that clash, a
  predicted hole up to 1 LU over the gate): do the vocal and the instrumental fit, and is
  there a dip at the passage's start?
- [ ] SH-11: on the sound card (not `--mock`), the console's show open full screen on the DJ
  Mac's own display (3456 × 2234) through three skips, then with the room display open on a
  TV as well: no click, dropout or stutter in any transition (`xruns` stays 0 in Health).
  The virtual device measured none (`e2e/audio.spec.ts`), but it is a sleeping thread, not
  CoreAudio.
- [ ] SH-11: the recorded roll into a drop (hiphop_85 into house_48k_124, `scripts/console
  --test` until the planner picks one, or the audit's clips): do the four repeats (2 beats,
  1, ½, ½) sound like a roll tightening into the drop, as the mix panel's words say ("A
  rolls 2 beats down to half a beat")?
- [ ] TX-11: links (`spec.link` in each record; the audit's report counts them in V8). For each
  kind that played: does a shared title word (`title_word`) register as a nod when the second
  song's title is sung, or pass unheard? Does a deliberate double (`double`) sound like a
  choice or like a repeat? Does a lift (`lift`, one or two semitones up, often through a cut
  or an echo-out) raise the room, or sound off-key against what just played? Does a contrast
  (`contrast`, after three songs alike) refresh the set, or break its flow? Does an era run
  (`era`) feel like a run?
- [ ] TX-13, the listening pack (`scripts/listening-pack`; the pack is under
  `target/listening/<date>/` and names songs, so it is never committed): open its
  `index.html` and, for each family, play the best, median and worst clip by score; tick
  each and write one line of what was heard (the ticks stay in the browser; `sheet.txt` has
  the same lines). The numbers beside each clip are measurements, not a verdict.
- [ ] TX-13, stems (personal build): the drums bridge, part swap and acapella bridge clips.
  Does the drum stem keep its punch through the splitter (kick and snare as solid as in the
  song itself), or does it sound thinned or smeared? On every clip where a voice plays alone
  (acapella bridge, mashup passage, vocal echo out): warble, swirl, hiss or the other
  instruments bleeding through the vocal stem.
- [ ] TX-13, teases: the `tease_recall` clips. Does the teased hook feel musical (a promise
  the arriving song keeps), or like the wrong song playing for a moment?
- [ ] TX-13, moments: the echo hold, reverb wash, roll and reset clips, best and worst. Does
  each feel earned (it lands on something worth landing on) or cheap (an effect for its own
  sake)? Is the riser (`/riser` in the variant) heard, and is it too much? The reverb tail:
  smooth or metallic, too long under the new song's first bars? The brake and spin-back: a
  turntable, or a buzz at the stop?
- [ ] TX-13, the filter fade into a song that is beatless for most of its length (planner 15):
  the pack's before and after pair. Before, such a song was entered at about 70 % of its
  length and left again 17 to 36 s later; now it is entered inside its first 40 %. Does the
  song now get time to be heard, and does the fade still sound intended?
- [ ] TX-13, a skip pressed in an echo-out's tail: the console's toast now says the last
  song's tail rings out, the new song stays, and when a skip will be about the new song.
  Does that answer match what the room hears?
