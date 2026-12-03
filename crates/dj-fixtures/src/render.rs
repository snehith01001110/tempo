//! Renders a [`FixtureSpec`] to stereo audio and its [`GroundTruth`].

use dj_core::music::{Key, Mode};
use dj_core::stems::{Stem, StemAudio};

use crate::spec::{DrumPattern, FixtureSpec, HatPattern, SectionSpec, Vocal};
use crate::synth::{self, Mix, Rng, Vowel, Wavetable};
use crate::tempo::BeatClock;
use crate::truth::{GroundTruth, IntroKind, TruthBeat, TruthSection, TruthSpan};

/// A rendered fixture.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    /// Left channel.
    pub left: Vec<f32>,
    /// Right channel.
    pub right: Vec<f32>,
    /// The exact stems (drums, bass, vocals, other), stereo each; they sum to the mix.
    pub stems: StemAudio,
    /// Ground truth.
    pub truth: GroundTruth,
}

impl Rendered {
    /// Mono mixdown.
    pub fn mono(&self) -> Vec<f32> {
        self.left
            .iter()
            .zip(&self.right)
            .map(|(l, r)| 0.5 * (l + r))
            .collect()
    }
}

/// End-of-track fade length, in seconds.
const END_FADE_S: f64 = 0.25;
/// How far a recorded fade-out falls, in dB.
const FADE_OUT_DB: f64 = 40.0;

/// Collects sung lines: notes closer than a beat belong to one line.
#[derive(Default)]
struct Lines {
    spans: Vec<TruthSpan>,
}

impl Lines {
    fn note(&mut self, start_s: f64, end_s: f64, beat_s: f64) {
        match self.spans.last_mut() {
            Some(last) if start_s - last.end_s < beat_s => last.end_s = last.end_s.max(end_s),
            _ => self.spans.push(TruthSpan { start_s, end_s }),
        }
    }
}

/// Chord intervals (semitones above the tonic) for a four-bar cycle, with the bass root offset.
fn progression(mode: Mode) -> [([i32; 3], i32); 4] {
    match mode {
        // I - vi - IV - V
        Mode::Major => [
            ([0, 4, 7], 0),
            ([9, 12, 16], -3),
            ([5, 9, 12], 5),
            ([7, 11, 14], -5),
        ],
        // i - VI - iv - V (harmonic-minor dominant: the raised leading tone marks the mode)
        Mode::Minor => [
            ([0, 3, 7], 0),
            ([8, 12, 15], -4),
            ([5, 8, 12], 5),
            ([7, 11, 14], -5),
        ],
    }
}

/// Kick and snare positions (beats within the bar).
fn drum_positions(pattern: DrumPattern, beats_per_bar: u8) -> (Vec<f64>, Vec<f64>) {
    let all: Vec<f64> = (0..beats_per_bar).map(f64::from).collect();
    if beats_per_bar != 4 {
        return match pattern {
            DrumPattern::None | DrumPattern::Percussion => (vec![], vec![]),
            DrumPattern::KickOnly => (all, vec![]),
            // Waltz: kick on 1, snare on the remaining beats.
            _ => (vec![0.0], all[1..].to_vec()),
        };
    }
    match pattern {
        DrumPattern::None | DrumPattern::Percussion => (vec![], vec![]),
        DrumPattern::KickOnly => (all, vec![]),
        DrumPattern::FourOnFloor => (all, vec![1.0, 3.0]),
        DrumPattern::Backbeat => (vec![0.0, 2.0], vec![1.0, 3.0]),
        DrumPattern::HipHop => (vec![0.0, 1.75, 2.5], vec![1.0, 3.0]),
        DrumPattern::Dembow => (all, vec![0.75, 1.5, 2.75, 3.5]),
        DrumPattern::HalfTime => (vec![0.0], vec![2.0]),
        DrumPattern::Breakbeat => (vec![0.0, 2.5], vec![1.0, 3.0]),
    }
}

fn hat_positions(pattern: HatPattern, beats_per_bar: u8) -> Vec<(f64, bool)> {
    let beats = f64::from(beats_per_bar);
    let grid = |step: f64, open: bool, skip_on_beat: bool| -> Vec<(f64, bool)> {
        let n = (beats / step).round() as usize;
        (0..n)
            .map(|i| i as f64 * step)
            .filter(|p| !(skip_on_beat && p.fract() == 0.0))
            .map(|p| (p, open))
            .collect()
    };
    match pattern {
        HatPattern::None => vec![],
        HatPattern::Offbeat => grid(0.5, true, true),
        HatPattern::Eighths => grid(0.5, false, false),
        HatPattern::Sixteenths => grid(0.25, false, false),
    }
}

fn bass_positions(drums: DrumPattern, beats_per_bar: u8) -> Vec<(f64, f64)> {
    let beats = f64::from(beats_per_bar);
    if beats_per_bar != 4 {
        return vec![(0.0, beats - 0.1)];
    }
    match drums {
        DrumPattern::FourOnFloor | DrumPattern::KickOnly | DrumPattern::Dembow => {
            (0..4).map(|b| (f64::from(b) + 0.5, 0.4)).collect()
        }
        _ => vec![(0.0, 1.4), (1.5, 0.9), (2.5, 1.4)],
    }
}

/// MIDI note of the tonic placed in the pad register (A3..G#4).
fn pad_tonic_midi(key: Key) -> i32 {
    57 + (i32::from(key.tonic.index()) - 9).rem_euclid(12)
}

/// Renders a fixture. Deterministic: the same spec always yields identical samples.
pub fn render(spec: &FixtureSpec) -> Rendered {
    let clock = BeatClock::new(spec);
    let bpb = spec.beats_per_bar;
    let music_end_s = clock.end_s();
    let audio_end_s = music_end_s + END_FADE_S;
    let duration_s = audio_end_s + spec.tail_silence_s;
    let frames = (duration_s * f64::from(spec.sample_rate_hz)).ceil() as usize;
    let mut mix = Mix::new(spec.sample_rate_hz, frames);
    let mut rng = Rng::new(spec.seed);
    let pad_table = Wavetable::new(10, 1.4);
    let bass_table = Wavetable::new(4, 1.0);
    let lead_table = Wavetable::new(8, 1.0);
    let voice_table = Wavetable::new(40, 1.0);
    let mut lines = Lines::default();

    let beat_count = clock.beats();
    let mut kick_at = vec![false; beat_count];
    let mut perc_at = vec![false; beat_count];
    let mark = |flags: &mut Vec<bool>, beat_position: f64| {
        if beat_position.fract() == 0.0
            && beat_position >= 0.0
            && let Some(f) = flags.get_mut(beat_position as usize)
        {
            *f = true;
        }
    };

    // Pickup: a sixteenth-note snare fill over the anacrusis beats.
    mix.target = Stem::Drums;
    for i in 0..usize::from(spec.pickup_beats) * 4 {
        let pos = i as f64 / 4.0;
        let gain = 0.25 + 0.35 * (i as f32 / (f32::from(spec.pickup_beats) * 4.0));
        synth::snare(&mut mix, &mut rng, clock.time_at(pos), gain);
        mark(&mut perc_at, pos);
    }

    let mut truth_sections = Vec::with_capacity(spec.sections.len());
    let mut bar: u32 = 1;
    for section in &spec.sections {
        let start_index = clock.bar_start_index(bar);
        let end_index = clock.bar_start_index(bar + section.bars);
        truth_sections.push(TruthSection {
            start_bar: bar as i32,
            bars: section.bars,
            start_s: clock.beat_time(start_index),
            end_s: clock.beat_time(end_index),
            role: section.role,
            energy: section.energy,
            // Hats alone keep time too (a trap intro).
            has_beat: section.drums != DrumPattern::None || section.hats != HatPattern::None,
            has_kick: !matches!(section.drums, DrumPattern::None | DrumPattern::Percussion),
            has_bassline: section.bass && spec.key.is_some(),
            tonal: spec.key.is_some() && (section.bass || section.chords || section.lead),
            vocal: if spec.key.is_some() {
                section.vocal
            } else {
                Vocal::None
            },
            part: section.part,
        });
        for b in 0..section.bars {
            render_bar(
                spec,
                section,
                bar + b,
                &clock,
                &mut mix,
                &mut rng,
                &Tables {
                    pad: &pad_table,
                    bass: &bass_table,
                    lead: &lead_table,
                    voice: &voice_table,
                },
                &mut kick_at,
                &mut perc_at,
                &mut lines,
                b,
            );
        }
        bar += section.bars;
    }

    // A recorded fade-out (falling linearly in dB), then the end-of-track fade, then digital
    // silence; the stems get exactly what the mix gets.
    let fade_out_start_s =
        (spec.fade_out_s > 0.0).then(|| (music_end_s - spec.fade_out_s).max(0.0));
    let fo_start = fade_out_start_s.map(|t| mix.frame_at(t));
    let fade_start = mix.frame_at(music_end_s);
    let fade_end = mix.frame_at(audio_end_s);
    let fo_gain_end = 10f32.powf(-(FADE_OUT_DB as f32) / 20.0);
    mix.map(|i, s| {
        let mut g = 1.0f32;
        if let Some(fo) = fo_start
            && i >= fo
        {
            let x = ((i - fo) as f64 / (fade_start - fo).max(1) as f64).min(1.0);
            g = 10f32.powf(-(FADE_OUT_DB * x) as f32 / 20.0);
        }
        if i >= fade_end {
            0.0
        } else if i >= fade_start {
            let x = (i - fade_start) as f32 / (fade_end - fade_start).max(1) as f32;
            let base = if fo_start.is_some() { fo_gain_end } else { 1.0 };
            s * base * (1.0 - x)
        } else {
            s * g
        }
    });

    // Stops: digital silence, cut hard, while the clock runs on.
    let stops: Vec<(usize, usize)> = spec
        .stops
        .iter()
        .map(|s| (mix.frame_at(s.at_s), mix.frame_at(s.at_s + s.length_s)))
        .collect();
    if !stops.is_empty() {
        mix.map(|i, s| {
            if stops.iter().any(|&(a, b)| i >= a && i < b) {
                0.0
            } else {
                s
            }
        });
    }

    // Peak-normalize to -1 dBFS, then apply the level offset.
    let peak = mix
        .left
        .iter()
        .chain(&mix.right)
        .fold(0.0f32, |m, s| m.max(s.abs()));
    let target = 10f32.powf((-1.0 + spec.level_db) / 20.0);
    let gain = if peak > 0.0 { target / peak } else { 0.0 };
    mix.map(|_, s| s * gain);
    let peak = peak * gain;

    let beats = (0..beat_count)
        .map(|i| {
            let (bar, beat_in_bar) = clock.bar_and_beat(i);
            TruthBeat {
                time_s: clock.beat_time(i),
                bar,
                beat_in_bar,
                bpm: 60.0 / clock.beat_duration(i),
                kick: kick_at[i],
                percussive_onset: perc_at[i] || kick_at[i],
            }
        })
        .collect::<Vec<_>>();
    let first_index = mix
        .left
        .iter()
        .zip(&mix.right)
        .position(|(l, r)| *l != 0.0 || *r != 0.0)
        .unwrap_or(0);

    let intro_kind = spec.sections.first().map_or(IntroKind::FullBand, |s| {
        if s.vocal != Vocal::None && spec.key.is_some() {
            IntroKind::VocalFirst
        } else if s.drums == DrumPattern::None {
            IntroKind::Beatless
        } else if !(s.bass || s.chords || s.lead) || spec.key.is_none() {
            IntroKind::DrumsOnly
        } else {
            IntroKind::FullBand
        }
    });
    let truth = GroundTruth {
        name: spec.name.clone(),
        sample_rate_hz: spec.sample_rate_hz,
        duration_s: frames as f64 / f64::from(spec.sample_rate_hz),
        bpm: 60.0 / clock.beat_duration(clock.bar_start_index(1)),
        acceptable_alt_bpm: spec.acceptable_alt_bpm,
        beats_per_bar: bpb,
        expect_low_meter_confidence: spec.expect_low_meter_confidence,
        beats,
        key: spec.key,
        boundary_bars: truth_sections.iter().map(|s| s.start_bar).collect(),
        sections: truth_sections,
        audio_start_s: first_index as f64 / f64::from(spec.sample_rate_hz),
        audio_end_s,
        music_end_s,
        peak,
        fade_out_start_s,
        vocal_lines: lines.spans,
        intro_kind,
        spec: spec.clone(),
    };
    let stems = StemAudio {
        sample_rate_hz: spec.sample_rate_hz,
        stems: Stem::ALL
            .iter()
            .zip(mix.stems)
            .map(|(s, (l, r))| (*s, vec![l, r]))
            .collect(),
    };
    Rendered {
        left: mix.left,
        right: mix.right,
        stems,
        truth,
    }
}

struct Tables<'a> {
    pad: &'a Wavetable,
    bass: &'a Wavetable,
    lead: &'a Wavetable,
    voice: &'a Wavetable,
}

#[allow(clippy::too_many_arguments)]
fn render_bar(
    spec: &FixtureSpec,
    section: &SectionSpec,
    bar: u32,
    clock: &BeatClock,
    mix: &mut Mix,
    rng: &mut Rng,
    tables: &Tables<'_>,
    kick_at: &mut [bool],
    perc_at: &mut [bool],
    lines: &mut Lines,
    bar_in_section: u32,
) {
    let bpb = spec.beats_per_bar;
    let base = clock.bar_start_index(bar) as f64;
    let e = section.energy;
    let at = |pos_in_bar: f64| clock.time_at(base + spec.swing.apply(pos_in_bar));
    let mark = |flags: &mut [bool], pos_in_bar: f64| {
        let p = base + spec.swing.apply(pos_in_bar);
        if p.fract() == 0.0
            && let Some(f) = flags.get_mut(p as usize)
        {
            *f = true;
        }
    };
    let first_bar_of_section = {
        // Sections start where the cumulative bar count lands.
        let mut start = 1;
        let mut is_first = false;
        for s in &spec.sections {
            if start == bar {
                is_first = true;
            }
            start += s.bars;
        }
        is_first
    };

    // Drums.
    mix.target = Stem::Drums;
    let (kicks, snares) = drum_positions(section.drums, bpb);
    for &p in &kicks {
        synth::kick(mix, rng, at(p), 0.9, spec.kick);
        mark(kick_at, p);
    }
    for &p in &snares {
        let accent = if p.fract() == 0.0 { 1.0 } else { 0.7 };
        synth::snare(mix, rng, at(p), (0.45 + 0.2 * e) * accent);
        mark(perc_at, p);
    }
    if section.drums == DrumPattern::Percussion {
        for (i, &p) in [0.0, 0.75, 1.5, 2.0, 2.5, 3.25].iter().enumerate() {
            if p < f64::from(bpb) {
                let hz = [118.0, 157.0, 93.0][i % 3];
                synth::tom(mix, rng, at(p), 0.6 + 0.2 * e, hz);
                mark(perc_at, p);
            }
        }
        for p in [1.0, 3.0] {
            if p < f64::from(bpb) {
                synth::snare(mix, rng, at(p), 0.5);
                mark(perc_at, p);
            }
        }
    }
    for (p, open) in hat_positions(section.hats, bpb) {
        let accent = if (p * 2.0).fract() == 0.0 { 1.0 } else { 0.6 };
        synth::hat(mix, rng, at(p), (0.3 + 0.3 * e) * accent, open);
        mark(perc_at, p);
    }
    if section.crash && first_bar_of_section {
        synth::crash(mix, rng, at(0.0), 0.7);
        mark(perc_at, 0.0);
    }

    // Pitched material.
    let Some(key) = spec.key else { return };
    let (chord, bass_offset) = progression(key.mode)[((bar - 1) % 4) as usize];
    let tonic = pad_tonic_midi(key);
    let bar_len_s = clock.time_at(base + f64::from(bpb)) - clock.time_at(base);
    mix.target = Stem::Other;
    if section.chords {
        for (v, interval) in chord.iter().enumerate() {
            let hz = synth::midi_hz(tonic + interval);
            let pan = [-0.4, 0.0, 0.4][v];
            synth::tone(
                mix,
                tables.pad,
                at(0.0),
                bar_len_s - 0.05,
                hz,
                0.1 + 0.06 * e,
                pan,
                0.04,
                0.08,
            );
        }
    }
    if section.bass {
        mix.target = Stem::Bass;
        let root = synth::midi_hz(tonic - 24 + bass_offset);
        for (p, len_beats) in bass_positions(section.drums, bpb) {
            let start = at(p);
            let len_s = clock.time_at(base + p + len_beats) - clock.time_at(base + p);
            synth::tone(
                mix,
                tables.bass,
                start,
                len_s,
                root,
                0.35 + 0.15 * e,
                0.0,
                0.005,
                0.03,
            );
        }
    }
    if section.vocal != Vocal::None {
        mix.target = Stem::Vocals;
        let beat_s = clock.beat_duration(base as usize);
        // Sung register: chord tones folded into MIDI 57..=76.
        let fold = |n: i32| {
            let mut n = n;
            while n > 76 {
                n -= 12;
            }
            while n < 57 {
                n += 12;
            }
            n
        };
        let line_bar = bar_in_section % 4;
        let e = section.energy;
        match section.vocal {
            Vocal::Verse if line_bar < 3 => {
                let steps = usize::from(bpb) * 2;
                let vowels = [Vowel::E, Vowel::A, Vowel::O];
                for i in 0..steps {
                    let p = i as f64 / 2.0;
                    let n = fold(tonic + [chord[0], chord[1], chord[0], chord[2]][i % 4]);
                    let start = at(p);
                    let len = 0.42 * beat_s;
                    synth::vocal(
                        mix,
                        tables.voice,
                        start,
                        len,
                        synth::midi_hz(n),
                        0.16 + 0.04 * e,
                        vowels[i % 3],
                    );
                    lines.note(start, start + len, beat_s);
                }
            }
            Vocal::Hook => {
                let half = f64::from(bpb) / 2.0;
                for (k, p) in [0.0, half].into_iter().enumerate() {
                    // The line breathes on its last beat.
                    let beats = if line_bar == 3 && k == 1 {
                        half - 1.0
                    } else {
                        half - 0.1
                    };
                    if beats <= 0.0 {
                        continue;
                    }
                    let n = fold(tonic + 12 + chord[1 + k]);
                    let start = at(p);
                    let len = beats * beat_s;
                    let vowel = if k == 0 { Vowel::A } else { Vowel::O };
                    synth::vocal(
                        mix,
                        tables.voice,
                        start,
                        len,
                        synth::midi_hz(n),
                        0.2 + 0.06 * e,
                        vowel,
                    );
                    lines.note(start, start + len, beat_s);
                }
            }
            _ => {}
        }
        mix.target = Stem::Other;
    }
    if section.lead {
        let notes = [chord[0], chord[1], chord[2], chord[1] + 12];
        let steps = usize::from(bpb) * 4;
        for i in 0..steps {
            let p = i as f64 / 4.0;
            let hz = synth::midi_hz(tonic + 12 + notes[i % 4]);
            let len_s = 0.2 * clock.beat_duration(base as usize);
            synth::tone(
                mix,
                tables.lead,
                at(p),
                len_s,
                hz,
                0.07 + 0.04 * e,
                -0.2,
                0.003,
                0.04,
            );
        }
    }
}
