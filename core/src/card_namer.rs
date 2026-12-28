//! The Card Namer: turns a Sample's Pack and file name into a short file name
//! for the Card, readable on the M8's screen. It is applied once, at Upload;
//! a name on the Card is never recomputed (ADR 0001). It also names each Crate's
//! folder.

use crate::bpm;
use crate::card_record::card_key;
use crate::joined;
use crate::multisample;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Filler that says nothing on the Card, stripped from Pack and Sample names
/// (whole words, any case). Longer phrases first.
const FILLER: &[&[&str]] = &[&["samples", "from", "mars"], &["from", "mars"]];

/// Most characters of a Card name before `.wav`, so the whole name stays
/// within about 24 characters.
const STEM_MAX: usize = 20;

/// Most characters of the Pack prefix, unless a whole number in its first
/// word needs more.
const PREFIX_MAX: usize = 8;

/// Most characters of a Crate's folder name, so that the path of a file in it
/// stays short enough for an M8 song to hold.
const CRATE_FOLDER_MAX: usize = 64;

/// The name of a Crate's folder: the Crate's own, with what the Card's file
/// system can't hold replaced, then `suffix` to tell it from another's.
pub(crate) fn crate_folder_name(crate_name: &str, suffix: &str) -> String {
    let mut name: String = crate_name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    if is_reserved(&name) {
        name.insert(0, '_');
    }
    let cut: String = name.chars().take(CRATE_FOLDER_MAX - suffix.len()).collect();
    match cut.trim_end_matches([' ', '.']) {
        "" => format!("Crate{suffix}"),
        name => format!("{name}{suffix}"),
    }
}

/// Whether Windows takes the name for a device, whatever follows its first dot.
fn is_reserved(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or_default().trim_end();
    let device = device.to_ascii_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|port| {
        device.strip_prefix(port).is_some_and(|n| {
            n.chars().count() == 1 && n.contains(|c| matches!(c, '0'..='9' | '¹' | '²' | '³'))
        })
    });
    numbered || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&device.as_str())
}

/// What a Sample's Card name must end in, if anything.
#[derive(Clone, Copy)]
pub(crate) enum Ending<'a> {
    /// A note of a Multisample: its note name.
    Note(&'a str),
    /// A joined Multisample, named after this note of it: the range it holds.
    Joined(&'a str),
    /// A LOOP: the BPM in its name, else the one only its folder says, if any.
    Bpm { in_folder: Option<&'a str> },
    /// Any other Sample: nothing its name does not.
    AsNamed,
}

/// The file names used in one Sound Type folder, and the claiming of new ones.
#[derive(Default)]
pub(crate) struct FolderNames {
    /// By [`card_key`].
    taken: HashSet<String>,
    /// For a shortened name and a number of digits, the lowest numeric suffix
    /// not tried yet, so that thousands of alike names don't each try them all.
    next_suffix: HashMap<(String, u32), usize>,
}

impl FolderNames {
    pub fn take(&mut self, file_name: &str) {
        self.taken.insert(card_key(file_name));
    }

    /// The Card file name for a Sample: a short Pack prefix, then the Sample's
    /// cleaned name, then `.wav`. A name already used in the folder (any case)
    /// gets a numeric suffix (`-2`, `-3`, …), after its `ending`.
    pub fn claim(&mut self, pack: &str, sample_name: &str, ending: Ending) -> String {
        let is_loop = matches!(ending, Ending::Bpm { .. });
        let (name, ending) = match ending {
            // Text after a note is a take's number or random letters: left out.
            Ending::Note(note) => (
                multisample::base_name(sample_name, note).to_string(),
                Some(note.to_string()),
            ),
            Ending::Joined(note) => (
                multisample::base_name(sample_name, note).to_string(),
                Some(joined::RANGE_NAME.to_string()),
            ),
            Ending::Bpm { in_folder } => match bpm::in_name(sample_name) {
                Some(named) => (named.rest, Some(named.bpm)),
                None => (sample_name.to_string(), in_folder.map(str::to_string)),
            },
            Ending::AsNamed => (sample_name.to_string(), None),
        };
        let stem = match ending {
            Some(bpm) if is_loop => Stem::with_bpm(pack, &name, bpm),
            ending => Stem::new(pack, &name, ending),
        };
        let first = format!("{}.wav", stem.shorten(STEM_MAX));
        if self.taken.insert(card_key(&first)) {
            return first;
        }
        (1..)
            .find_map(|digits| self.claim_suffixed(&stem, digits))
            .expect("some suffix is free")
    }

    fn claim_suffixed(&mut self, stem: &Stem, digits: u32) -> Option<String> {
        let short = stem.shorten(STEM_MAX - 1 - digits as usize);
        let next = self
            .next_suffix
            .entry((card_key(&short), digits))
            .or_insert(10usize.pow(digits - 1).max(2));
        while *next < 10usize.pow(digits) {
            let name = format!("{short}-{next}.wav");
            *next += 1;
            if self.taken.insert(card_key(&name)) {
                return Some(name);
            }
        }
        None
    }
}

/// A full, unshortened Card name before `.wav`.
struct Stem {
    head: String,
    /// The word kept whole when the name is cut.
    ending: Option<String>,
    /// Kept as well, where it fits.
    own_number: Option<OwnNumber>,
}

/// The number that tells a loop from its neighbours, with the single letter
/// before it: `A07` in `STO A 07 G#`.
struct OwnNumber {
    text: String,
    /// Where it stands in the [`Stem`]'s head.
    at: Range<usize>,
    prefix_len: usize,
}

impl Stem {
    /// The Pack prefix plus the Sample's words, leaving out filler and words
    /// that repeat the Pack's (the prefix already says them), then `ending` as
    /// it is written: split into words, the note `C-2` would read like `C2`.
    /// Without an `ending`, a short numbered last word (`03`, `A#5`) is one, as
    /// it is what tells similar Samples apart.
    fn new(pack: &str, sample_name: &str, ending: Option<String>) -> Stem {
        let pack_words = strip_filler(words(pack));
        let mut name_words: Vec<String> = strip_filler(words(sample_name))
            .into_iter()
            .filter(|w| !pack_words.iter().any(|p| p.eq_ignore_ascii_case(w)))
            .collect();
        if name_words.is_empty() && ending.is_none() {
            name_words = words(sample_name);
        }
        let mut parts: Vec<String> = pack_prefix(&pack_words)
            .into_iter()
            .chain(name_words)
            .collect();
        let ending = ending.or_else(|| parts.pop_if(|w| is_numbered(w)));
        if parts.is_empty() && ending.is_none() {
            parts.push("Sample".to_string());
        }
        Stem {
            head: parts.join(" "),
            ending,
            own_number: None,
        }
    }

    /// A loop's name ending in its BPM, which already says it is a loop.
    fn with_bpm(pack: &str, sample_name: &str, bpm: String) -> Stem {
        let is_loop_word = |w: &String| ["loop", "loops"].contains(&&*w.to_ascii_lowercase());
        let mut name_words = words(sample_name);
        name_words.retain(|w| !is_loop_word(w));
        let mut stem = Stem::new(pack, &name_words.join(" "), Some(bpm));
        let prefix_len = pack_prefix(&strip_filler(words(pack))).map_or(0, |p| p.len());
        stem.own_number = own_number(&stem.head, prefix_len);
        stem
    }

    /// The name cut to `max` characters, before its ending if it has one.
    fn shorten(&self, max: usize) -> String {
        let cut = |max: usize| self.head[..max.min(self.head.len())].trim_end();
        match &self.ending {
            None => cut(max).to_string(),
            Some(ending) if self.head.is_empty() => ending.clone(),
            Some(ending) => {
                let room = max - ending.len() - 1;
                match &self.own_number {
                    Some(own) if own.is_cut_off(room) => {
                        let before = cut(own.at.start.min(room - own.text.len() - 1));
                        format!("{before} {} {ending}", own.text)
                    }
                    _ => format!("{} {ending}", cut(room)),
                }
            }
        }
    }
}

impl OwnNumber {
    /// Whether a cut to `room` characters loses the number though it would fit
    /// after the Pack prefix.
    fn is_cut_off(&self, room: usize) -> bool {
        self.at.end > room && self.prefix_len + 1 + self.text.len() <= room
    }
}

fn is_numbered(word: &str) -> bool {
    word.len() <= 4 && word.contains(|c: char| c.is_ascii_digit())
}

/// The last short numbered word of `head` after its Pack prefix that is no part
/// of a time signature (`6 8`).
fn own_number(head: &str, prefix_len: usize) -> Option<OwnNumber> {
    let mut start = 0;
    let spans: Vec<(usize, &str)> = head
        .split(' ')
        .map(|word| {
            let at = start;
            start += word.len() + 1;
            (at, word)
        })
        .filter(|(at, _)| *at >= prefix_len)
        .collect();
    let single = |i: Option<usize>, is: fn(&u8) -> bool| {
        i.and_then(|i| spans.get(i))
            .is_some_and(|(_, w)| w.len() == 1 && is(&w.as_bytes()[0]))
    };
    let i = (0..spans.len()).rev().find(|&i| {
        let in_time_signature = single(Some(i), u8::is_ascii_digit)
            && (single(i.checked_sub(1), u8::is_ascii_digit)
                || single(Some(i + 1), u8::is_ascii_digit));
        is_numbered(spans[i].1) && !in_time_signature
    })?;
    let (at, number) = spans[i];
    let end = at + number.len();
    let (start, letter) = match i.checked_sub(1) {
        Some(before) if single(Some(before), u8::is_ascii_alphabetic) => spans[before],
        _ => (at, ""),
    };
    Some(OwnNumber {
        text: format!("{letter}{number}"),
        at: start..end,
        prefix_len,
    })
}

/// The Pack prefix, from the Pack-group's own words alone (ADR 0002): the
/// first word, joined with the next when it is very short ("SP 909" →
/// `SP909`), then the initial of each later word ("808 From Mars - Legacy" →
/// `808L`). Only the first word is cut to fit, and never between two digits
/// (`MPC3000`, not `MPC300`).
fn pack_prefix(pack_words: &[String]) -> Option<String> {
    let (first, mut rest) = pack_words.split_first()?;
    let mut head = first.clone();
    if head.len() <= 2 {
        if let Some((next, after)) = rest.split_first() {
            head.push_str(next);
            rest = after;
        }
    }
    let initials: String = rest.iter().map(|w| initial(w)).collect();
    let mut keep = PREFIX_MAX.saturating_sub(initials.len()).max(1);
    let digit = |i: usize| head.as_bytes().get(i).is_some_and(u8::is_ascii_digit);
    while keep < head.len() && digit(keep - 1) && digit(keep) {
        keep += 1;
    }
    head.truncate(keep);
    Some(head + &initials)
}

/// A later Pack word's part of the prefix: its first character, upper-cased,
/// or its whole leading number (`2000`) if it starts with a digit.
fn initial(word: &str) -> String {
    let number: String = word.chars().take_while(char::is_ascii_digit).collect();
    if number.is_empty() {
        word.chars()
            .take(1)
            .collect::<String>()
            .to_ascii_uppercase()
    } else {
        number
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_prefix(pack: &str) -> Option<String> {
        super::pack_prefix(&strip_filler(words(pack)))
    }

    #[test]
    fn prefixes_tell_similar_real_packs_apart() {
        for (pack, expected) in [
            ("808 From Mars", "808"),
            ("808 From Mars - Legacy", "808L"),
            ("909 From Mars", "909"),
            ("909 Loops From Mars", "909L"),
            ("Lindrum From Mars", "Lindrum"),
            ("Lindrum From Mars - Legacy", "LindrumL"),
            ("Modular Creations From Mars", "ModularC"),
            ("Modular Drum Loops From Mars", "ModulaDL"),
            ("Modular Drums From Mars", "ModularD"),
            ("Vinyl Drum Machines From Mars", "VinylDM"),
            ("Vinyl Drums From Mars", "VinylD"),
            ("Vinyl Synths From Mars", "VinylS"),
            ("MPC3000 From Mars", "MPC3000"),
            ("MPC2000 Snacks From Mars", "MPC2000S"),
            ("Drumulator From Mars", "Drumulat"),
            ("Databenders_Toolkit - Samples From Mars", "DatabenT"),
            ("Essential WAV From Mars", "EssentiW"),
            ("SP 909 From Mars", "SP909"),
            ("Dr Sample From Mars", "DrSample"),
            ("Acid From Mars", "Acid"),
        ] {
            assert_eq!(pack_prefix(pack).as_deref(), Some(expected), "{pack}");
        }
    }

    /// Every Pack-group under the real Library Root (`Z:\media\samples`),
    /// named as the Scanner names them.
    const REAL_PACK_GROUPS: [&str; 76] = [
        "101 From Mars",
        "2600 From Mars",
        "360 From Mars",
        "505 From Mars",
        "606 From Mars",
        "626 From Mars",
        "707 From Mars",
        "727 From Mars",
        "808 From Mars",
        "808 From Mars - Legacy",
        "909 From Mars",
        "909 Loops From Mars",
        "Acid From Mars",
        "Arp Omni From Mars",
        "CR78 From Mars",
        "DMX From Mars",
        "DX From Mars",
        "DX100 From Mars",
        "Databenders_Toolkit - Samples From Mars",
        "Dr Bohm From Mars",
        "Dr Sample From Mars",
        "Drumtrax From Mars",
        "Drumulator From Mars",
        "Ekko From Mars",
        "Essential WAV From Mars",
        "Found Sounds From Mars",
        "Grooves From Mars",
        "Jupiter Drums From Mars",
        "Kawaii Dreams From Mars",
        "LM1 From Mars",
        "Lin Loops From Mars",
        "Lindrum From Mars",
        "Lindrum From Mars - Legacy",
        "Linn60 From Mars",
        "MPC1 From Mars",
        "MPC2000 Snacks From Mars",
        "MPC3000 From Mars",
        "MPC60 From Mars",
        "MR10 From Mars",
        "MS10 From Mars",
        "Micro From Mars",
        "Mini From Mars",
        "Minipops Snacks From Mars",
        "Mirage From Mars",
        "Modern Oddities From Mars",
        "Modular Creations From Mars",
        "Modular Drum Loops From Mars",
        "Modular Drums From Mars",
        "OB From Mars",
        "Private Reserve From Mars",
        "Pulsar From Mars",
        "Rhythm From Mars",
        "S612 From Mars",
        "S950 Snacks From Mars",
        "SDS800 From Mars",
        "SDSV From Mars",
        "SH5 From Mars",
        "SK1 From Mars",
        "SP 909 From Mars",
        "SP1200 From Mars",
        "SYS100M From Mars",
        "Sample Journal From Mars",
        "Sid From Mars",
        "Soviet Synths From Mars",
        "Synare From Mars",
        "TOM From Mars",
        "Tape Fragments From Mars",
        "Trumpet Fragments From Mars",
        "VP330 From Mars",
        "Vinyl Drum Machines From Mars",
        "Vinyl Drums From Mars",
        "Vinyl Synths From Mars",
        "Viscount From Mars",
        "Voyetra From Mars",
        "Wasp From Mars",
        "Wendel From Mars",
    ];

    #[test]
    fn no_two_real_pack_groups_share_a_prefix() {
        let mut seen = std::collections::HashMap::new();
        for pack in REAL_PACK_GROUPS {
            let prefix = pack_prefix(pack).unwrap();
            if let Some(other) = seen.insert(prefix.to_lowercase(), pack) {
                panic!("{pack:?} and {other:?} both get {prefix:?}");
            }
        }
    }

    #[test]
    fn a_prefix_is_cut_to_8_characters_but_never_through_a_number() {
        for (pack, expected) in [
            ("Synclavier Drums", "SynclavD"),
            ("Drums 2000 Edition", "Dru2000E"),
            ("Juno106 Super Pads", "Juno106SP"),
            ("MPC3000XL Drum Loops", "MPC3000DL"),
        ] {
            assert_eq!(pack_prefix(pack).as_deref(), Some(expected), "{pack}");
        }
        for pack in REAL_PACK_GROUPS {
            let prefix = pack_prefix(pack).unwrap();
            assert!(prefix.len() <= 8, "{pack:?} gets {prefix:?}");
        }
    }

    #[test]
    fn card_names_stay_within_20_characters_before_wav() {
        for pack in REAL_PACK_GROUPS.into_iter().chain(["Juno106 Super Pads"]) {
            for name in ["Shimmering Glass Evolving Pad 03", "Kick"] {
                let mut names = FolderNames::default();
                let cards: Vec<String> = (0..12)
                    .map(|_| names.claim(pack, name, Ending::AsNamed))
                    .collect();
                for card in &cards {
                    let stem = card.strip_suffix(".wav").unwrap();
                    assert!(stem.len() <= 20, "{card:?} from {pack:?}");
                }
                assert!(cards[11].ends_with("-12.wav"), "{:?}", cards[11]);
            }
        }
        assert_eq!(
            FolderNames::default().claim(
                "MPC2000 Snacks From Mars",
                "Shimmering Glass Pad 03",
                Ending::AsNamed
            ),
            "MPC2000S Shimmeri 03.wav"
        );
    }

    fn loop_name(pack: &str, name: &str) -> String {
        FolderNames::default().claim(pack, name, Ending::Bpm { in_folder: None })
    }

    #[test]
    fn a_loops_card_name_ends_in_the_bpm_in_its_name() {
        for (pack, name, expected) in [
            (
                "Dr Bohm",
                "Backbeat V1 Dr Bohm 105bpm",
                "DrBohm Backbe V1 105",
            ),
            ("Dr Bohm", "Polka Dr Bohm 100 bpm", "DrBohm Polka 100"),
            (
                "Lin Loops",
                "BD Sketch Lin Loops 120 Tape",
                "LinL BD Sketch T 120",
            ),
            ("Lin Loops", "HH Stop Lin Loops 105", "LinL HH Stop 105"),
            (
                "Ekko",
                "12 Step Full A Ekko 6-8 100",
                "Ekko 12 Step Ful 100",
            ),
            (
                "Minipops Snacks",
                "Bossa Reverse Minipops 75-5",
                "MinipopS Bossa 75.5",
            ),
            (
                "Essential WAV",
                "Loop SYS100 01 124",
                "EssentiW SYS1 01 124",
            ),
            (
                "Viscount",
                "Disco 1 Full Viscount Perc 120",
                "Viscount Disco 1 120",
            ),
            ("Mine", "120 BPM Break 03", "Mine Break 03 120"),
            ("Mine", "Break 98bpm 120", "Mine Break 120 98"),
            ("Mine", "Break 100 110", "Mine Break 100 110"),
            ("Mine", "Slow 48bpm", "Mine Slow 48"),
            ("Mine", "Break 92.5bpm", "Mine Break 92.5"),
            ("Mine", "Break 120-2", "Mine Break 2 120"),
        ] {
            let expected = format!("{expected}.wav");
            assert_eq!(loop_name(pack, name), expected, "{name}");
        }
    }

    #[test]
    fn a_loop_with_a_bpm_keeps_its_own_number_and_drops_the_word_loop() {
        let in_folder = |pack: &str, name: &str, bpm: &str| {
            let in_folder = Some(bpm);
            FolderNames::default().claim(pack, name, Ending::Bpm { in_folder })
        };
        for (pack, name, expected) in [
            (
                "Modular Creations",
                "STO_Loops_A_07_G#",
                "ModularC STO A07 120",
            ),
            (
                "Modular Creations",
                "Basimilus_Loops_B_01_F#",
                "ModularC Bas B01 120",
            ),
            (
                "Modular Creations",
                "Elements_Loops_04_D",
                "ModularC Elem 04 120",
            ),
            ("SYS100M", "Bass_01_SYS100M_C", "SYS100M Bass 01 120"),
            ("Mine", "Loop A 07", "Mine A 07 120"),
            ("Mine", "Loops", "Mine 120"),
            ("Mine", "Long Waltz Shuffle 6-8", "Mine Long Waltz 120"),
        ] {
            let expected = format!("{expected}.wav");
            assert_eq!(in_folder(pack, name, "120"), expected, "{name}");
        }
        assert_eq!(loop_name("Mine", "Dusty Loop 03"), "Mine Dusty Loop 03.wav");
    }

    #[test]
    fn a_loops_own_number_stays_before_a_number_that_avoids_a_clash() {
        let mut names = FolderNames::default();
        let mut claim = |name| {
            let in_folder = Some("120");
            names.claim("Modular Creations", name, Ending::Bpm { in_folder })
        };
        assert_eq!(claim("STO_Loops_A_07_G#"), "ModularC STO A07 120.wav");
        assert_eq!(claim("STO_Loops_A_07_C"), "ModularC S A07 120-2.wav");
    }

    #[test]
    fn a_loops_own_number_gives_way_to_the_pack_prefix_and_the_bpm() {
        let mut names = FolderNames::default();
        for _ in 0..120 {
            let in_folder = Some("120.25");
            let ending = Ending::Bpm { in_folder };
            let card = names.claim("Juno106 Super Pads", "Shimmering A 1234", ending);
            assert!(
                card.starts_with("Juno106S") && card.contains("120.25"),
                "{card}"
            );
            assert!(card.len() <= 24, "{card}");
        }
    }

    #[test]
    fn a_loops_bpm_is_in_its_card_name_once() {
        for (pack, name, expected) in [
            ("Mine", "Break 120 Clean 120bpm", "Mine Break Clean 120"),
            ("Break 120", "Break 120", "Break120 120"),
            ("Mine", "120", "Mine 120"),
        ] {
            let expected = format!("{expected}.wav");
            assert_eq!(loop_name(pack, name), expected, "{name}");
        }
    }

    #[test]
    fn a_number_that_is_no_bpm_does_not_move_to_the_end_of_a_loops_card_name() {
        for (pack, name, expected) in [
            ("CR78", "Enka_B_CR78 Dist", "CR78 Enka B Dist"),
            ("Mine", "4Beat SK1 Dry", "Mine 4Beat SK1 Dry"),
            ("Mine", "Disco MR10 Dry", "Mine Disco MR10 Dry"),
            ("Mine", "Hat 909Loops Dry", "Mine Hat 909Loops Dr"),
            ("Mine", "Loops_03_SVC150_G", "Mine Loops 03 SVC150"),
            ("Mine", "Waltz 6-8 Dry", "Mine Waltz 6 8 Dry"),
            ("Mine", "Hit 099 Dry", "Mine Hit 099 Dry"),
            ("Mine", "Hit 201 Dry", "Mine Hit 201 Dry"),
        ] {
            let expected = format!("{expected}.wav");
            assert_eq!(loop_name(pack, name), expected, "{name}");
        }
    }

    #[test]
    fn a_number_that_avoids_a_clash_comes_after_the_bpm() {
        let mut names = FolderNames::default();
        let mut claim = || {
            names.claim(
                "Juno106 Super Pads",
                "Shimmering Glass Break 120 Tape",
                Ending::Bpm { in_folder: None },
            )
        };
        assert_eq!(claim(), "Juno106SP Shimme 120.wav");
        assert_eq!(claim(), "Juno106SP Shim 120-2.wav");
        for _ in 3..100 {
            claim();
        }
        assert_eq!(claim(), "Juno106SP Sh 120-100.wav");
    }

    #[test]
    fn only_a_loop_has_its_bpm_moved_to_the_end() {
        for (name, ending, expected) in [
            ("Sweep 120 Tape", Ending::AsNamed, "Mine Sweep 120 Tape.wav"),
            ("Sweep 120 C3", Ending::Note("C3"), "Mine Sweep 120 C3.wav"),
        ] {
            let card = FolderNames::default().claim("Mine", name, ending);
            assert_eq!(card, expected);
        }
    }
}
