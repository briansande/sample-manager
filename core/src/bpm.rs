//! Reading a loop's BPM from its name (`Backbeat V1 Dr Bohm 105bpm`,
//! `BD Sketch Lin Loops 120 Tape`), or else from its folders
//! (`Drum Loops 120 BPM`).

use std::ops::{Range, RangeInclusive};

/// The BPMs a number written without "bpm" is taken for.
const LIKELY: RangeInclusive<f64> = 60.0..=200.0;

pub(crate) struct NamedBpm {
    /// As a plain number: `105`, `75.5`.
    pub bpm: String,
    /// The name with every mention of this BPM taken out.
    pub rest: String,
}

struct Mention {
    bpm: String,
    /// Whether "bpm" is written with the number.
    written: bool,
    at: Range<usize>,
}

/// The BPM in a Sample's name: the last number written with "bpm", else the last
/// separate number that is a likely BPM.
pub(crate) fn in_name(name: &str) -> Option<NamedBpm> {
    let mentions = mentions(name);
    let found = mentions
        .iter()
        .rfind(|m| m.written)
        .or_else(|| mentions.last())?;
    let mut rest = name.to_string();
    for same in mentions.iter().rev().filter(|m| m.bpm == found.bpm) {
        rest.replace_range(same.at.clone(), " ");
    }
    Some(NamedBpm {
        bpm: found.bpm.clone(),
        rest,
    })
}

/// The BPM the folders of the Sample `id` inside its Pack-group say and its
/// `name` does not: the nearest one written with "bpm".
pub(crate) fn only_in_folders(id: &str, pack_group: &str, name: &str) -> Option<String> {
    let in_pack = id.strip_prefix(pack_group).unwrap_or(id);
    let (folders, _) = in_pack.rsplit_once('/')?;
    let bpm = folders.rsplit('/').find_map(|folder| {
        let written = mentions(folder).into_iter().rfind(|m| m.written)?;
        Some(written.bpm)
    })?;
    in_name(name).is_none().then_some(bpm)
}

fn mentions(name: &str) -> Vec<Mention> {
    let words = word_spans(name);
    let mut found = Vec::new();
    let mut i = 0;
    while i < words.len() {
        match mention_at_start(name, &words[i..]) {
            Some((mention, length)) => {
                found.push(mention);
                i += length;
            }
            None => i += 1,
        }
    }
    found
}

/// The mention that begins with the first of `words`, and how many of them it takes.
fn mention_at_start(name: &str, words: &[Range<usize>]) -> Option<(Mention, usize)> {
    let word = |i: usize| words.get(i).map(|w| split_bpm(&name[w.clone()]));
    let (whole, written) = word(0)?;
    if !is_whole_bpm(whole) {
        return None;
    }
    let fraction = word(1)
        .filter(|(digits, _)| !written && is_fraction(&name[words[0].end..words[1].start], digits));
    let (bpm, written, length) = match fraction {
        Some((digits, written)) => (format!("{whole}.{digits}"), written, 2),
        None => (whole.to_string(), written, 1),
    };
    let bpm_follows = !written && word(length) == Some(("", true));
    let written = written || bpm_follows;
    let length = length + usize::from(bpm_follows);
    if !written && !bpm.parse().is_ok_and(|n| LIKELY.contains(&n)) {
        return None;
    }
    let at = words[0].start..words[length - 1].end;
    Some((Mention { bpm, written, at }, length))
}

fn word_spans(name: &str) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = Vec::new();
    for (i, c) in name.char_indices() {
        if c.is_alphanumeric() || c == '#' {
            let end = i + c.len_utf8();
            match spans.last_mut() {
                Some(span) if span.end == i => span.end = end,
                _ => spans.push(i..end),
            }
        }
    }
    spans
}

/// A word without the "bpm" at its end, and whether it had one.
fn split_bpm(word: &str) -> (&str, bool) {
    match word.to_ascii_lowercase().strip_suffix("bpm") {
        Some(number) => (&word[..number.len()], true),
        None => (word, false),
    }
}

/// Two or three digits, with no zero before them as a hit's number may have.
fn is_whole_bpm(number: &str) -> bool {
    matches!(number.len(), 2..=3) && is_digits(number) && !number.starts_with('0')
}

/// Packs write half a BPM as `75-5`; after a hyphen any other digit is
/// likelier a take's number.
fn is_fraction(separator: &str, digits: &str) -> bool {
    match separator {
        "." => matches!(digits.len(), 1..=2) && is_digits(digits),
        "-" => digits == "5",
        _ => false,
    }
}

fn is_digits(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_digit())
}
