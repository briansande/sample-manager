//! Multisample detection, part of the Scanner: Samples in one folder whose names
//! share a base name and end in successive note names (`Pluck C3`, `Pluck C#3`,
//! …) are grouped into one Multisample. Each note stays an ordinary Sample; the
//! Multisample only groups them.
//!
//! Real Packs name notes like `0_3Squares_ARP2600_C-2`, `12DeepPlanet_SH5_C#-1`,
//! `0 Bell Air Kawaii C-2_0001` or `0_Fisherman'sFriend_SH101_C-2-NBQM`: an
//! optional numeric prefix (the MIDI number, not part of the base name), a note
//! with an optional sharp or flat and a possibly negative octave, and
//! sometimes a tail after it. Micro From Mars names them by MIDI number alone
//! (`SFM-MicroMoog1-60`).

use crate::series::{split_number, FoundSeries};
use crate::SoundType;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::RangeInclusive;

/// Fewer notes than this sharing a base name are not taken for a Multisample.
const MIN_NOTES: usize = 3;

/// The numbers a set named by MIDI number may hold, and how many different
/// ones it needs, chosen to fit every set in the real Library (#46).
const MIDI_NOTES: RangeInclusive<i64> = 12..=127;
const MIN_MIDI_NOTES: usize = 20;

/// The pitch of C3, which a Multisample's row plays (or the note nearest it).
pub(crate) const MIDDLE_C: i32 = 60;

/// Whether a Multisample of this Sound Type goes to the Card as one joined
/// file. Drums, percussion and loops are played one Sample at a time.
pub(crate) fn is_joined(sound_type: SoundType) -> bool {
    use SoundType::*;
    !matches!(
        sound_type,
        Kick | Snare | Clap | Hat | Cymbal | Tom | Perc | Loop
    )
}

/// A Multisample found among the Catalog's Samples.
pub struct FoundMultisample {
    /// The folder of its notes plus its name, `/`-separated. One named by MIDI
    /// number keeps the id it had as a Series, which no other can have.
    pub id: String,
    pub name: String,
    /// Its notes, in pitch order.
    pub notes: Vec<FoundNote>,
}

impl FoundMultisample {
    /// The note that stands for a joined Multisample in Crates, Checks and the
    /// Record file: the one nearest C3, the lower on a tie.
    pub fn stand_in(&self) -> &FoundNote {
        self.notes
            .iter()
            .min_by_key(|n| ((n.pitch - MIDDLE_C).abs(), n.pitch))
            .expect("a Multisample has notes")
    }
}

pub struct FoundNote {
    pub sample_id: String,
    /// The note name, e.g. `F#6` or `C-2`, as written in the file name if it is.
    pub note: String,
    /// Semitones above C-2, for ordering.
    pub pitch: i32,
}

/// A Sample name split around its note name.
#[derive(Clone)]
struct NoteName<'a> {
    base: &'a str,
    note: &'a str,
    pitch: i32,
    tail: &'a str,
}

/// Every Multisample among `samples`, given as (Sample id, Sample name) pairs.
pub fn group<'a>(samples: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<FoundMultisample> {
    // Candidates: same folder and same base name.
    let mut candidates: BTreeMap<(&str, &str), Notes> = BTreeMap::new();
    for (id, name) in samples {
        if let Some(parsed) = parse(name) {
            candidates
                .entry((folder_of(id), parsed.base))
                .or_default()
                .push((id, parsed));
        }
    }
    let mut found = Vec::new();
    for ((folder, base), notes) in candidates {
        for (tail, mut notes) in split_sets(notes) {
            notes.sort_by(|(a_id, a), (b_id, b)| (a.pitch, a_id).cmp(&(b.pitch, b_id)));
            let name = match tail {
                "" => base.to_string(),
                tail => format!("{base} {tail}"),
            };
            found.push(FoundMultisample {
                id: match folder {
                    "" => name.clone(),
                    folder => format!("{folder}/{name}"),
                },
                name,
                notes: notes
                    .into_iter()
                    .map(|(id, n)| FoundNote {
                        sample_id: id.to_string(),
                        note: n.note.to_string(),
                        pitch: n.pitch,
                    })
                    .collect(),
            });
        }
    }
    found
}

/// Splits off the Series that are Multisamples named by MIDI note number
/// (`SFM-MicroMoog1-60`), returned first; the rest stay Series. Numbered drum
/// hits mostly start at 1, run short, or share their folder with others. In
/// doubt a Series stays one: a wrong Multisample leaves hits out when Checked.
pub fn take_midi_numbered(series: Vec<FoundSeries>) -> (Vec<FoundMultisample>, Vec<FoundSeries>) {
    let mut per_folder: HashMap<String, usize> = HashMap::new();
    for s in &series {
        *per_folder.entry(folder_of(&s.id).to_string()).or_default() += 1;
    }
    let (numbered, series): (Vec<_>, Vec<_>) = series
        .into_iter()
        .partition(|s| per_folder[folder_of(&s.id)] == 1 && has_midi_numbers(s));
    (
        numbered.into_iter().map(from_midi_numbers).collect(),
        series,
    )
}

fn has_midi_numbers(series: &FoundSeries) -> bool {
    let numbers: BTreeSet<i64> = series.hits.iter().map(|h| h.number).collect();
    numbers.len() >= MIN_MIDI_NOTES && numbers.iter().all(|n| MIDI_NOTES.contains(n))
}

pub(crate) fn folder_of(id: &str) -> &str {
    id.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn from_midi_numbers(series: FoundSeries) -> FoundMultisample {
    let mut notes: Vec<FoundNote> = series
        .hits
        .into_iter()
        .map(|hit| {
            let pitch = hit.number as i32;
            FoundNote {
                sample_id: hit.sample_id,
                note: midi_note_name(pitch),
                pitch,
            }
        })
        .collect();
    notes.sort_by(|a, b| (a.pitch, &a.sample_id).cmp(&(b.pitch, &b.sample_id)));
    FoundMultisample {
        id: series.id,
        name: series.name,
        notes,
    }
}

fn midi_note_name(pitch: i32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[pitch as usize % 12], pitch / 12 - 2)
}

type Notes<'a> = Vec<(&'a str, NoteName<'a>)>;

/// The Multisamples among notes sharing a folder and base name, each with the
/// tail that tells it apart ("" if none). One note per pitch is one set.
/// Repeated pitches mean either several sets side by side (`… C3` and
/// `… C3_0001`), told apart by their tails, or several takes of each note
/// (`… E6-8WN3`, `… E6-V3MU`), which stay one set.
fn split_sets<'a>(notes: Notes<'a>) -> Vec<(&'a str, Notes<'a>)> {
    if has_repeated_pitch(&notes) {
        let mut by_tail: BTreeMap<&str, Notes> = BTreeMap::new();
        for (id, note) in &notes {
            by_tail
                .entry(note.tail)
                .or_default()
                .push((id, note.clone()));
        }
        let sets: Vec<(&str, Notes)> = by_tail
            .into_iter()
            .filter(|(_, set)| distinct_pitches(set) >= MIN_NOTES)
            .map(|(tail, set)| (tail.trim_matches(SEPARATORS), set))
            .collect();
        if !sets.is_empty() {
            return sets;
        }
    }
    if distinct_pitches(&notes) >= MIN_NOTES {
        vec![("", notes)]
    } else {
        Vec::new()
    }
}

fn distinct_pitches(notes: &[(&str, NoteName)]) -> usize {
    let mut pitches: Vec<i32> = notes.iter().map(|(_, n)| n.pitch).collect();
    pitches.sort_unstable();
    pitches.dedup();
    pitches.len()
}

fn has_repeated_pitch(notes: &[(&str, NoteName)]) -> bool {
    distinct_pitches(notes) < notes.len()
}

/// Characters that separate words in Sample names.
pub(crate) const SEPARATORS: &[char] = &[' ', '_', '-', '.'];

/// Split a Sample name into base name, note and tail, if it holds a note name:
/// the last one standing as a word of its own.
fn parse(name: &str) -> Option<NoteName<'_>> {
    let body = strip_numeric_prefix(name);
    let bytes = body.as_bytes();
    (1..bytes.len()).rev().find_map(|start| {
        let before = bytes[start - 1] as char;
        if !SEPARATORS.contains(&before) {
            return None;
        }
        let (note, pitch) = note_at(&body[start..])?;
        let base = body[..start].trim_end_matches(SEPARATORS);
        (!base.is_empty()).then_some(NoteName {
            base,
            note,
            pitch,
            tail: &body[start + note.len()..],
        })
    })
}

/// What the name of a Multisample's `note` says besides the note, which stands
/// in it as a note name or as a MIDI number at its end.
pub(crate) fn base_name<'a>(sample_name: &'a str, note: &str) -> &'a str {
    match parse(sample_name) {
        Some(named) if named.note == note => named.base,
        _ => split_number(sample_name).0,
    }
}

/// A name without a leading MIDI number such as `0_`, `12 ` or `12`, unless
/// the name is nothing else.
fn strip_numeric_prefix(name: &str) -> &str {
    let rest = name.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = rest
        .strip_prefix(|c: char| SEPARATORS.contains(&c))
        .unwrap_or(rest);
    if rest.is_empty() {
        name
    } else {
        rest
    }
}

/// The note name at the start of `text`, and its pitch, if one stands there
/// followed by the end of the text or a separator: a letter A–G, an optional
/// `#` or `b`, and an octave from -2 to 9.
fn note_at(text: &str) -> Option<(&str, i32)> {
    let bytes = text.as_bytes();
    let semitone = match bytes.first()? {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let mut i = 1;
    let accidental = match bytes.get(i) {
        Some(b'#') => 1,
        Some(b'b') => -1,
        _ => 0,
    };
    if accidental != 0 {
        i += 1;
    }
    let negative = bytes.get(i) == Some(&b'-');
    if negative {
        i += 1;
    }
    let digit = *bytes.get(i).filter(|b| b.is_ascii_digit())?;
    i += 1;
    let octave = i32::from(digit - b'0');
    let octave = if negative { -octave } else { octave };
    if !(-2..=9).contains(&octave) {
        return None;
    }
    if let Some(&next) = bytes.get(i) {
        if !SEPARATORS.contains(&(next as char)) {
            return None;
        }
    }
    Some((&text[..i], (octave + 2) * 12 + semitone + accidental))
}
