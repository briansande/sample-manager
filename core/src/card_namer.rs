//! The Card Namer: turns a Sample's Pack and file name into a short file name
//! for the Card, readable on the M8's screen. It is applied once, at Upload;
//! a name on the Card is never recomputed (ADR 0001).

/// Filler that says nothing on the Card, stripped from Pack and Sample names
/// (whole words, any case). Longer phrases first.
const FILLER: &[&[&str]] = &[&["samples", "from", "mars"], &["from", "mars"]];

/// Most characters of a Card name before `.wav`, so the whole name stays
/// within about 24 characters.
const STEM_MAX: usize = 20;

/// Most characters of the Pack prefix.
const PREFIX_MAX: usize = 6;

/// The Card file name for a Sample: a short Pack prefix, then the Sample's
/// cleaned name, then `.wav`. `taken` says whether a file name (any case) is
/// already used in the target folder; a taken name gets a numeric suffix
/// (`-2`, `-3`, …).
pub(crate) fn card_name(pack: &str, sample_name: &str, taken: impl Fn(&str) -> bool) -> String {
    let stem = stem(pack, sample_name);
    let file = |stem: String| format!("{stem}.wav");
    let first = file(shorten(&stem, STEM_MAX));
    if !taken(&first) {
        return first;
    }
    (2..)
        .map(|n| {
            let suffix = format!("-{n}");
            file(shorten(&stem, STEM_MAX - suffix.len()) + &suffix)
        })
        .find(|name| !taken(name))
        .expect("some suffix is free")
}

/// The full, unshortened name: prefix plus the Sample's words, leaving out
/// filler and words that repeat the Pack's (the prefix already says them).
fn stem(pack: &str, sample_name: &str) -> String {
    let pack_words = strip_filler(words(pack));
    let mut name_words: Vec<String> = strip_filler(words(sample_name))
        .into_iter()
        .filter(|w| !pack_words.iter().any(|p| p.eq_ignore_ascii_case(w)))
        .collect();
    if name_words.is_empty() {
        name_words = words(sample_name);
    }
    let parts: Vec<String> = prefix(&pack_words).into_iter().chain(name_words).collect();
    if parts.is_empty() {
        "Sample".to_string()
    } else {
        parts.join(" ")
    }
}

/// The Pack's short prefix: its first word ("808 From Mars" → `808`), joined
/// with the next when that word is very short ("SP 909" → `SP909`).
fn prefix(pack_words: &[String]) -> Option<String> {
    let mut prefix = pack_words.first()?.clone();
    if prefix.len() <= 2 {
        if let Some(next) = pack_words.get(1) {
            prefix.push_str(next);
        }
    }
    prefix.truncate(PREFIX_MAX);
    Some(prefix)
}

/// The words of a name: runs of ASCII letters, digits and `#` (as in `A#5`);
/// everything else (spaces, `_`, `-`, `.`, accents) separates words.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn strip_filler(words: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let filler = FILLER.iter().find(|phrase| {
            words.len() - i >= phrase.len()
                && phrase
                    .iter()
                    .zip(&words[i..])
                    .all(|(f, w)| w.eq_ignore_ascii_case(f))
        });
        match filler {
            Some(phrase) => i += phrase.len(),
            None => {
                out.push(words[i].clone());
                i += 1;
            }
        }
    }
    out
}

/// `stem` cut to `max` characters. A short numbered last word (`03`, `A#5`,
/// `120`) is what tells similar Samples apart, so it is kept and the middle is
/// cut instead.
fn shorten(stem: &str, max: usize) -> String {
    if stem.len() <= max {
        return stem.to_string();
    }
    let cut = |s: &str, n: usize| s[..n.min(s.len())].trim_end().to_string();
    match stem.rsplit_once(' ') {
        Some((head, tail)) if tail.len() <= 4 && tail.chars().any(|c| c.is_ascii_digit()) => {
            format!("{} {tail}", cut(head, max - tail.len() - 1))
        }
        _ => cut(stem, max),
    }
}
