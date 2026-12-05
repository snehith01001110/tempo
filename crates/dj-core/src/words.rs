//! Title words (AN-06): a song's title as a normalised list of words, so two songs can be
//! linked by a word they share (TX-11). Lower case; what is in brackets, and what follows
//! "feat." and similar, or a dash before "remaster", "edit", "version" or "mix", removed;
//! apostrophes dropped inside words; common words dropped by a short stop list per language
//! (English first).

/// English words too common to link two songs by.
pub const STOP_WORDS_EN: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "i", "im", "in", "is",
    "it", "its", "me", "my", "no", "not", "of", "on", "or", "so", "that", "the", "this", "to",
    "up", "we", "you", "your",
];

/// Words that start the credit of a guest artist; the title ends before them.
const FEATURING: &[&str] = &["feat", "feat.", "ft", "ft.", "featuring"];

/// Words that, after a dash, mark a version of the song rather than its title.
const VERSION_WORDS: &[&str] = &[
    "remaster",
    "remastered",
    "edit",
    "version",
    "mix",
    "remix",
    "live",
    "mono",
    "stereo",
    "demo",
    "instrumental",
    "acoustic",
    "extended",
];

/// Words a title carries that say what release or edition it is, or are too plain to make a
/// link, though they stay among its words (TX-11): two titles sharing one of these are not
/// linked. A shop's "Explicit" marker was a fifth of one real library's titles.
pub const NOT_LINKING_EN: &[&str] = &[
    "explicit",
    "clean",
    "radio",
    "original",
    "bonus",
    "track",
    "deluxe",
    "edition",
    "single",
    "album",
    "intro",
    "outro",
    "interlude",
    "skit",
    "reprise",
    "part",
    "pt",
    "vol",
    "remastered",
    "with",
    "all",
    "what",
    "when",
    "where",
    "who",
    "how",
    "if",
    "into",
    "out",
    "off",
    "over",
    "do",
    "dont",
    "can",
    "cant",
    "will",
    "wont",
    "was",
    "oh",
    "yeah",
    "la",
    "na",
    "vs",
];

/// The words of `words` (a title's, [`title_words`]) that may link it to another title
/// (TX-11): not a stop word, not a version or edition word, not in [`NOT_LINKING_EN`], at
/// least two letters, not a number.
pub fn linking_words(words: &[String]) -> Vec<String> {
    words
        .iter()
        .filter(|w| w.chars().count() >= 2)
        .filter(|w| !w.chars().all(|c| c.is_ascii_digit()))
        .filter(|w| {
            let w = w.as_str();
            !STOP_WORDS_EN.contains(&w)
                && !VERSION_WORDS.contains(&w)
                && !FEATURING.contains(&w)
                && !NOT_LINKING_EN.contains(&w)
        })
        .cloned()
        .collect()
}

/// The main artist of an artist tag, normalised to compare two songs (TX-11's double): lower
/// case, trimmed, and cut where a guest's credit starts ("feat.", "ft.", "featuring", "with",
/// " & ", " x ", ", ", " and "). `None` for an empty tag.
pub fn main_artist(artist: &str) -> Option<String> {
    let lower = artist.trim().to_lowercase();
    let mut end = lower.len();
    for sep in [
        " feat.",
        " feat ",
        " ft.",
        " ft ",
        " featuring ",
        " with ",
        " & ",
        " x ",
        ", ",
        " and ",
        " / ",
        ";",
    ] {
        if let Some(at) = lower.find(sep) {
            end = end.min(at);
        }
    }
    let main = lower[..end].trim();
    (!main.is_empty()).then(|| main.to_owned())
}

/// The title words a file's name gives (its stem, underscores as spaces): for a track without
/// a title tag, where [`crate::analysis::TrackAnalysis::title_words`] is empty.
pub fn file_name_words(path: &std::path::Path) -> Vec<String> {
    path.file_stem()
        .and_then(|n| n.to_str())
        .map(|n| title_words(&n.replace('_', " ")))
        .unwrap_or_default()
}

/// The words of `title`, normalised, in order, without stop words or repeats.
pub fn title_words(title: &str) -> Vec<String> {
    let lower = title.to_lowercase();
    let unbracketed = strip_brackets(&lower);
    // A dash followed by a version ("- 2011 Remaster", "- Radio Edit") ends the title.
    let mut text = unbracketed.as_str();
    for dash in [" - ", " – ", " — "] {
        if let Some(at) = text.find(dash) {
            let tail = &text[at + dash.len()..];
            if tail
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| VERSION_WORDS.contains(&w))
            {
                text = &text[..at];
            }
        }
    }
    let mut out: Vec<String> = Vec::new();
    for raw in text.split_whitespace() {
        if FEATURING.contains(&raw) {
            break;
        }
        let word: String = raw
            .chars()
            .filter(|c| *c != '\'' && *c != '’')
            .collect::<String>()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        for w in word.split(' ').filter(|w| !w.is_empty()) {
            if !STOP_WORDS_EN.contains(&w) && !out.iter().any(|o| o == w) {
                out.push(w.to_owned());
            }
        }
    }
    out
}

/// `text` without anything inside (), [] or {} (nested brackets included).
fn strip_brackets(text: &str) -> String {
    let mut depth = 0u32;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_normalised_to_their_words() {
        assert_eq!(title_words("Tonight"), ["tonight"]);
        assert_eq!(
            title_words("Dancing In The Moonlight (Radio Edit)"),
            ["dancing", "moonlight"]
        );
        assert_eq!(title_words("Lights Out - 2011 Remaster"), ["lights", "out"]);
        assert_eq!(
            title_words("Night Drive feat. Someone Else"),
            ["night", "drive"]
        );
        assert_eq!(
            title_words("Dancing With Myself"),
            ["dancing", "with", "myself"]
        );
        assert_eq!(title_words("Don't Stop [Live] {Bonus}"), ["dont", "stop"]);
        assert_eq!(title_words("Love, Love, LOVE!"), ["love"]);
        assert_eq!(
            title_words("Twenty-One Pilots' Song"),
            ["twenty", "one", "pilots", "song"]
        );
        // A dash that is part of the title stays.
        assert_eq!(
            title_words("Rock - Paper - Scissors"),
            ["rock", "paper", "scissors"]
        );
        assert_eq!(title_words("Été à Paris"), ["été", "à", "paris"]);
        assert!(title_words("(Intro)").is_empty());
        assert!(title_words("").is_empty());
    }

    #[test]
    fn markers_and_plain_words_never_link() {
        let words = |t: &str| linking_words(&title_words(t));
        assert_eq!(words("Night Drive - Explicit"), ["night", "drive"]);
        assert_eq!(words("Dancing With Myself"), ["dancing", "myself"]);
        assert_eq!(words("Lights Out Part 2"), ["lights"]);
        assert_eq!(words("22 Explicit Radio"), Vec::<String>::new());
        assert_eq!(words("Oh Yeah"), Vec::<String>::new());
    }

    #[test]
    fn the_main_artist_drops_guests_and_case() {
        assert_eq!(
            main_artist("The Band feat. Someone").as_deref(),
            Some("the band")
        );
        assert_eq!(main_artist("  Duo & Friend ").as_deref(), Some("duo"));
        assert_eq!(main_artist("ONE, Two").as_deref(), Some("one"));
        assert_eq!(main_artist("Solo"), Some("solo".to_owned()));
        assert_eq!(main_artist("   "), None);
    }
}
