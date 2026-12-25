//! Series detection, part of the Scanner: Samples in one folder whose names are
//! the same apart from a number at the end (`BD A 808 Decay A 01`,
//! `Snare_Clean_C_808 1`, `Clap-MO 86`).

use crate::multisample::SEPARATORS;
use std::collections::BTreeMap;

const MIN_HITS: usize = 3;

pub struct FoundSeries {
    pub id: String,
    pub name: String,
    pub hits: Vec<FoundHit>,
}

pub struct FoundHit {
    pub sample_id: String,
    pub number: i64,
}

/// Every Series among `samples`, given as (Sample id, Sample name) pairs,
/// none of which may be a note of a note-named Multisample.
pub fn group<'a>(samples: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<FoundSeries> {
    let mut candidates: BTreeMap<(&str, &str), Vec<FoundHit>> = BTreeMap::new();
    for (id, name) in samples {
        let (base, digits) = split_number(name);
        if digits.is_empty() || base.trim_matches(SEPARATORS).is_empty() {
            continue;
        }
        let folder = id.rsplit_once('/').map_or("", |(folder, _)| folder);
        candidates
            .entry((folder, base))
            .or_default()
            .push(FoundHit {
                sample_id: id.to_string(),
                number: digits.parse().unwrap_or(i64::MAX),
            });
    }
    candidates
        .into_iter()
        .filter(|(_, hits)| hits.len() >= MIN_HITS)
        .map(|((folder, base), hits)| FoundSeries {
            // No file name can hold a `*`, so no Sample or note-named Multisample has this id.
            id: match folder {
                "" => format!("{base}*"),
                folder => format!("{folder}/{base}*"),
            },
            name: base.trim_end_matches(SEPARATORS).to_string(),
            hits,
        })
        .collect()
}

/// A Sample name without the number at its end, and that number's digits.
pub(crate) fn split_number(name: &str) -> (&str, &str) {
    name.split_at(name.trim_end_matches(|c: char| c.is_ascii_digit()).len())
}
