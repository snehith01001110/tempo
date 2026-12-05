//! Links between songs (TX-11, ADR 0036): what makes a choice clever. A link is a small bonus
//! among candidates whose transitions are already clean; the record keeps its kind and its
//! words so the show can say it.
//!
//! Every link is read from the songs' summaries (title words, artist, year, key, sound
//! character) and the order played, so it is the same for the same library and history.

use std::collections::BTreeSet;

use dj_core::character::{CHARACTER_LEN, CharacterScale};
use dj_core::config::LinksConfig;
use dj_core::music::Key;
use dj_core::transition::{LinkKind, SongLink};
use dj_core::words::{linking_words, main_artist};

use dj_core::analysis::TrackSummary;

/// A character scaled over the library (`None` per value the analysis did not measure).
type Scaled = [Option<f32>; CHARACTER_LEN];

/// A key as played, with its confidence.
type SureKey = Option<(Key, f32)>;

/// What links read of one song.
#[derive(Clone, Debug, Default)]
pub(crate) struct Facts {
    /// Its title's words that may link (`dj_core::words::linking_words`).
    words: Vec<String>,
    /// Its main artist, normalised (`dj_core::words::main_artist`).
    artist: Option<String>,
    /// Its artist tag as written, for the caption.
    artist_tag: Option<String>,
    /// Its decade (1980 for 1987).
    decade: Option<i32>,
    /// Its sound character, scaled over the library.
    character: Option<Scaled>,
}

/// What links read of the library: each song's facts, and the decades a run may come from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Library {
    facts: Vec<Facts>,
    /// Decades holding at most `era_max_share` of the songs with a year.
    rare_decades: BTreeSet<i32>,
}

/// The parts of a sound character a contrast is told by, each with its words for more and
/// for less (by index in `SoundCharacter::values`).
const CONTRAST_WORDS: [(usize, &str, &str); 9] = [
    (0, "faster", "slower"),
    (1, "more bass", "less bass"),
    (3, "brighter", "darker"),
    (5, "more drums", "fewer drums"),
    (6, "more dynamic", "flatter"),
    (9, "busier harmony", "simpler harmony"),
    (10, "more swing", "straighter"),
    (12, "more tonal", "less tonal"),
    (14, "more energy", "calmer"),
];

impl Library {
    /// The facts of the tracks whose summaries are `summaries` (in the planner's order;
    /// `None` for a track without analysis).
    pub(crate) fn of(summaries: &[Option<&TrackSummary>], cfg: &LinksConfig) -> Self {
        let scale = CharacterScale::of(
            summaries
                .iter()
                .filter_map(|s| s.and_then(|s| s.character.as_ref())),
        );
        let facts: Vec<Facts> = summaries
            .iter()
            .map(|s| match s {
                Some(s) => Facts {
                    words: linking_words(&s.title_words),
                    artist: s.artist.as_deref().and_then(main_artist),
                    artist_tag: s.artist.clone(),
                    decade: s.year.filter(|y| *y > 0).map(|y| y.div_euclid(10) * 10),
                    character: s.character.as_ref().map(|c| scale.scaled(c)),
                },
                None => Facts::default(),
            })
            .collect();
        let dated: Vec<i32> = facts.iter().filter_map(|f| f.decade).collect();
        let mut rare_decades = BTreeSet::new();
        for d in dated.iter().copied().collect::<BTreeSet<i32>>() {
            let n = dated.iter().filter(|x| **x == d).count();
            if n as f64 <= cfg.era_max_share * dated.len() as f64 + 1e-9 {
                rare_decades.insert(d);
            }
        }
        Self {
            facts,
            rare_decades,
        }
    }

    fn facts(&self, i: usize) -> Option<&Facts> {
        self.facts.get(i)
    }

    /// The main artist of track `i`.
    pub(crate) fn artist(&self, i: usize) -> Option<&str> {
        self.facts(i)?.artist.as_deref()
    }

    /// Whether `played` (in order, the song playing last) may take a double next: no two
    /// neighbours by one main artist among the last `double_every` transitions, and the
    /// playing song's artist not among the `separation` songs before it.
    pub(crate) fn double_allowed(
        &self,
        played: &[usize],
        cfg: &LinksConfig,
        separation: usize,
    ) -> bool {
        let Some((&last, before)) = played.split_last() else {
            return false;
        };
        let Some(artist) = self.artist(last) else {
            return false;
        };
        if before
            .iter()
            .rev()
            .take(separation)
            .any(|&i| self.artist(i) == Some(artist))
        {
            return false;
        }
        let tail = &played[played.len().saturating_sub(cfg.double_every as usize)..];
        !tail.windows(2).any(|w| {
            let (x, y) = (self.artist(w[0]), self.artist(w[1]));
            x.is_some() && x == y
        })
    }

    /// The link the song `b` makes after `played` (in order, the song playing last), with its
    /// bonus: the kind with the largest bonus that applies (ties in [`LinkKind::ALL`]'s order),
    /// at most `max_bonus`. `keys` are the outgoing and the incoming songs' keys as played
    /// (after any pitch shift), with their confidences. `None` when links are off or none
    /// applies.
    pub(crate) fn link(
        &self,
        played: &[usize],
        b: usize,
        keys: (SureKey, SureKey),
        cfg: &LinksConfig,
        separation: usize,
    ) -> Option<(SongLink, f64)> {
        if !cfg.enabled {
            return None;
        }
        let &a = played.last()?;
        let (fa, fb) = (self.facts(a)?, self.facts(b)?);
        let mut found: Vec<(LinkKind, f64, Vec<String>)> = Vec::new();
        // A word both titles share.
        let shared: Vec<String> = fb
            .words
            .iter()
            .filter(|w| fa.words.contains(w))
            .take(5)
            .cloned()
            .collect();
        if !shared.is_empty() {
            found.push((LinkKind::TitleWord, cfg.title_word_bonus, shared));
        }
        // The same artist twice, on purpose.
        if fb.artist.is_some()
            && fb.artist == fa.artist
            && self.double_allowed(played, cfg, separation)
        {
            let name = fb
                .artist_tag
                .as_deref()
                .unwrap_or_default()
                .split_whitespace()
                .take(5)
                .collect::<Vec<_>>()
                .join(" ");
            found.push((LinkKind::Double, cfg.double_bonus, vec![name]));
        }
        // A third song in a row from a decade that is not most of the library.
        if let (Some(d), Some(prev)) = (fb.decade, played.len().checked_sub(2)) {
            let before = self.facts(played[prev]).and_then(|f| f.decade);
            if fa.decade == Some(d) && before == Some(d) && self.rare_decades.contains(&d) {
                found.push((LinkKind::Era, cfg.era_bonus, vec![format!("{d}s")]));
            }
        }
        // A lift: one or two semitones up, one mode.
        if let (Some((ka, ca)), Some((kb, cb))) = keys
            && ca >= cfg.lift_min_confidence
            && cb >= cfg.lift_min_confidence
            && ka.mode == kb.mode
        {
            let step = (i32::from(kb.tonic.index()) - i32::from(ka.tonic.index())).rem_euclid(12);
            if step == 1 || step == 2 {
                found.push((
                    LinkKind::Lift,
                    cfg.lift_bonus,
                    vec![
                        format!("+{step}"),
                        ka.circle_position().open_key(),
                        kb.circle_position().open_key(),
                    ],
                ));
            }
        }
        // After three songs alike, one that is not.
        if let Some(words) = self.contrast(played, b, cfg) {
            found.push((LinkKind::Contrast, cfg.contrast_bonus, words));
        }
        let (kind, bonus, words) = found
            .into_iter()
            .filter(|(_, bonus, _)| *bonus > 0.0)
            .fold(
                None,
                |best: Option<(LinkKind, f64, Vec<String>)>, x| match &best {
                    Some(b) if b.1 >= x.1 => best,
                    _ => Some(x),
                },
            )?;
        Some((SongLink { kind, words }, bonus.min(cfg.max_bonus)))
    }

    /// What changes most from the song playing to `b`, in words, when the last three songs
    /// played sound alike and `b` does not.
    fn contrast(&self, played: &[usize], b: usize, cfg: &LinksConfig) -> Option<Vec<String>> {
        let n = played.len();
        if n < 3 {
            return None;
        }
        let c = |i: usize| self.facts(i).and_then(|f| f.character.as_ref());
        let (x, y, a, cb) = (
            c(played[n - 3])?,
            c(played[n - 2])?,
            c(played[n - 1])?,
            c(b)?,
        );
        let alike =
            |p: &Scaled, q: &Scaled| distance(p, q).is_some_and(|d| d <= cfg.similar_max as f32);
        if !(alike(x, y) && alike(y, a)) || distance(a, cb)? < cfg.contrast_min as f32 {
            return None;
        }
        let mut parts: Vec<(f32, &str)> = CONTRAST_WORDS
            .iter()
            .filter_map(|&(k, more, less)| {
                let d = cb[k]? - a[k]?;
                Some((d.abs(), if d > 0.0 { more } else { less }))
            })
            .collect();
        parts.sort_by(|p, q| q.0.total_cmp(&p.0).then(p.1.cmp(q.1)));
        Some(
            parts
                .into_iter()
                .take(2)
                .map(|(_, w)| w.to_owned())
                .collect(),
        )
    }
}

/// The root mean square of two scaled characters' differences over the values both know.
fn distance(a: &Scaled, b: &Scaled) -> Option<f32> {
    let (mut sum, mut n) = (0.0f32, 0u32);
    for (x, y) in a.iter().zip(b) {
        if let (Some(x), Some(y)) = (x, y) {
            sum += (x - y) * (x - y);
            n += 1;
        }
    }
    (n > 0).then(|| (sum / n as f32).sqrt())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use dj_core::analysis::AudioBounds;
    use dj_core::character::SoundCharacter;
    use dj_core::music::{KeyEstimate, Mode, PitchClass};
    use dj_core::words::title_words;

    use super::*;

    fn summary(title: &str, artist: &str, year: Option<i32>, tempo: f32) -> TrackSummary {
        TrackSummary {
            duration_s: 200.0,
            bounds: AudioBounds {
                start_s: 0.0,
                end_s: 200.0,
            },
            bpm: Some(f64::from(tempo)),
            grid_stability: Some(0.9),
            meter_confidence: Some(0.9),
            key: KeyEstimate {
                key: None,
                confidence: 0.0,
                tonalness: 0.0,
                harmonic_ratio: 0.0,
                margin: 0.0,
            },
            integrated_lufs: -9.0,
            body_lufs: Some(-9.0),
            energy: 0.5,
            energy_parts: [None; 4],
            title: Some(title.to_owned()),
            artist: Some(artist.to_owned()),
            beat_tracker: "dsp:1".to_owned(),
            title_words: title_words(title),
            year,
            character: Some(SoundCharacter {
                tempo_folded_bpm: Some(tempo),
                energy: Some(tempo / 200.0),
                ..SoundCharacter::default()
            }),
        }
    }

    fn library(s: &[TrackSummary]) -> Library {
        let refs: Vec<Option<&TrackSummary>> = s.iter().map(Some).collect();
        Library::of(&refs, &LinksConfig::default())
    }

    fn key(tonic: i32, mode: Mode) -> SureKey {
        Some((Key::new(PitchClass::wrapping(tonic), mode), 0.9))
    }

    const NONE: (SureKey, SureKey) = (None, None);

    #[test]
    fn a_shared_title_word_links_and_a_marker_does_not() {
        let lib = library(&[
            summary("Night Moves - Explicit", "A", None, 120.0),
            summary("Night Drive", "B", None, 120.0),
            summary("Morning - Explicit", "C", None, 120.0),
        ]);
        let cfg = LinksConfig::default();
        let (link, bonus) = lib.link(&[0], 1, NONE, &cfg, 3).unwrap();
        assert_eq!(link.kind, LinkKind::TitleWord);
        assert_eq!(link.words, ["night"]);
        assert!((bonus - cfg.title_word_bonus.min(cfg.max_bonus)).abs() < 1e-12);
        assert!(lib.link(&[0], 2, NONE, &cfg, 3).is_none());
    }

    #[test]
    fn a_double_is_allowed_once_in_a_while() {
        let lib = library(&[
            summary("One", "The Band feat. Guest", None, 120.0),
            summary("Two", "the band", None, 120.0),
            summary("Three", "Other", None, 120.0),
            summary("Four", "The Band", None, 120.0),
        ]);
        let cfg = LinksConfig::default();
        let (link, _) = lib.link(&[2, 0], 1, NONE, &cfg, 3).unwrap();
        assert_eq!(link.kind, LinkKind::Double);
        assert_eq!(link.words, ["the band"]);
        // Just after a double: none.
        assert!(lib.link(&[0, 1], 3, NONE, &cfg, 3).is_none());
        // The artist played within the separation before the song playing: none.
        assert!(lib.link(&[3, 2, 0], 1, NONE, &cfg, 3).is_none());
    }

    #[test]
    fn an_era_run_needs_three_songs_of_a_rare_decade() {
        let mut s = vec![
            summary("A", "a", Some(1983), 120.0),
            summary("B", "b", Some(1987), 120.0),
            summary("C", "c", Some(1989), 120.0),
        ];
        for i in 0..6 {
            s.push(summary(&format!("X{i}"), "x", Some(2015), 120.0));
        }
        let lib = library(&s);
        let cfg = LinksConfig::default();
        let (link, _) = lib.link(&[0, 1], 2, NONE, &cfg, 3).unwrap();
        assert_eq!(
            (link.kind, link.words),
            (LinkKind::Era, vec!["1980s".into()])
        );
        // Two in a row is no run; the 2010s are most of the library.
        assert!(lib.link(&[1], 2, NONE, &cfg, 3).is_none());
        assert!(lib.link(&[3, 4], 5, NONE, &cfg, 3).is_none());
    }

    #[test]
    fn a_lift_is_one_or_two_semitones_up_in_one_mode() {
        let lib = library(&[
            summary("A", "a", None, 120.0),
            summary("B", "b", None, 120.0),
        ]);
        let cfg = LinksConfig::default();
        let lift = |a, b| lib.link(&[0], 1, (a, b), &cfg, 3).map(|(l, _)| l);
        let up2 = lift(key(9, Mode::Minor), key(11, Mode::Minor)).unwrap();
        assert_eq!(up2.kind, LinkKind::Lift);
        assert_eq!(up2.words, ["+2", "1m", "3m"]);
        assert_eq!(
            lift(key(11, Mode::Major), key(0, Mode::Major))
                .unwrap()
                .words[0],
            "+1"
        );
        // Down, three up, or another mode: none.
        assert!(lift(key(9, Mode::Minor), key(7, Mode::Minor)).is_none());
        assert!(lift(key(9, Mode::Minor), key(0, Mode::Minor)).is_none());
        assert!(lift(key(9, Mode::Minor), key(11, Mode::Major)).is_none());
        // An unsure key: none.
        let unsure = Some((Key::new(PitchClass::wrapping(11), Mode::Minor), 0.2));
        assert!(lift(key(9, Mode::Minor), unsure).is_none());
    }

    #[test]
    fn a_contrast_follows_three_songs_alike() {
        let lib = library(&[
            summary("A", "a", None, 120.0),
            summary("B", "b", None, 121.0),
            summary("C", "c", None, 122.0),
            summary("D", "d", None, 159.0),
            summary("E", "e", None, 125.0),
            summary("F", "f", None, 90.0),
        ]);
        let cfg = LinksConfig::default();
        let (link, _) = lib.link(&[0, 1, 2], 3, NONE, &cfg, 3).unwrap();
        assert_eq!(link.kind, LinkKind::Contrast);
        assert_eq!(link.words, ["faster", "more energy"]);
        // Not after songs that differ, nor towards a song alike.
        assert!(lib.link(&[5, 1, 2], 3, NONE, &cfg, 3).is_none());
        assert!(lib.link(&[0, 1, 2], 4, NONE, &cfg, 3).is_none());
    }

    #[test]
    fn the_largest_link_wins_and_the_cap_holds() {
        let lib = library(&[
            summary("Night", "The Band", None, 120.0),
            summary("Night Two", "The Band", None, 120.0),
        ]);
        let cfg = LinksConfig {
            title_word_bonus: 0.05,
            double_bonus: 0.5,
            max_bonus: 0.1,
            ..LinksConfig::default()
        };
        let (link, bonus) = lib.link(&[0], 1, NONE, &cfg, 3).unwrap();
        assert_eq!(link.kind, LinkKind::Double);
        assert!((bonus - 0.1).abs() < 1e-12);
        let off = LinksConfig {
            enabled: false,
            ..cfg
        };
        assert!(lib.link(&[0], 1, NONE, &off, 3).is_none());
    }
}
