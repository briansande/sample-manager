//! The Auto Tagger: derives a Sample's Auto Tags and its Sound Type from its
//! path and name, and whether it is a note of a Multisample, so it can be
//! re-run at any time.

use serde::{Deserialize, Serialize};

/// The one kind of sound a Sample is. It decides which folder the Sample lands
/// in on the Card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum SoundType {
    Kick,
    Snare,
    Clap,
    Hat,
    Cymbal,
    Tom,
    Perc,
    Bass,
    Synth,
    Pad,
    Keys,
    Loop,
    Fx,
    Vox,
    Other,
}

impl SoundType {
    /// The fixed list, in order.
    pub const ALL: [SoundType; 15] = [
        SoundType::Kick,
        SoundType::Snare,
        SoundType::Clap,
        SoundType::Hat,
        SoundType::Cymbal,
        SoundType::Tom,
        SoundType::Perc,
        SoundType::Bass,
        SoundType::Synth,
        SoundType::Pad,
        SoundType::Keys,
        SoundType::Loop,
        SoundType::Fx,
        SoundType::Vox,
        SoundType::Other,
    ];

    /// The upper-case name, as on the Card (e.g. `KICK`).
    pub fn as_str(self) -> &'static str {
        match self {
            SoundType::Kick => "KICK",
            SoundType::Snare => "SNARE",
            SoundType::Clap => "CLAP",
            SoundType::Hat => "HAT",
            SoundType::Cymbal => "CYMBAL",
            SoundType::Tom => "TOM",
            SoundType::Perc => "PERC",
            SoundType::Bass => "BASS",
            SoundType::Synth => "SYNTH",
            SoundType::Pad => "PAD",
            SoundType::Keys => "KEYS",
            SoundType::Loop => "LOOP",
            SoundType::Fx => "FX",
            SoundType::Vox => "VOX",
            SoundType::Other => "OTHER",
        }
    }

    /// The Sound Type named `name` (upper case, as [`SoundType::as_str`] gives).
    pub fn from_name(name: &str) -> Option<SoundType> {
        SoundType::ALL.into_iter().find(|t| t.as_str() == name)
    }
}

/// What the Auto Tagger derives for one Sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoTagging {
    pub sound_type: SoundType,
    /// Auto Tag names: the Pack, then the Sound Type in lower case (unless OTHER).
    pub tags: Vec<String>,
}

/// One rule: if any keyword (a word, or several words in a row) appears, the
/// Sample is of this Sound Type.
struct Rule {
    sound_type: SoundType,
    keywords: &'static [&'static str],
}

/// Rules that apply to the whole path inside the Pack: a Sample anywhere under
/// a "Loops" folder is a loop, whatever its file is called.
const WHOLE_PATH_RULES: &[Rule] = &[Rule {
    sound_type: SoundType::Loop,
    keywords: &[
        "loop",
        "loops",
        "groove",
        "grooves",
        "breakbeat",
        "breakbeats",
        "breaks",
        "beats",
        "bpm",
        "fills",
        "top modular drums",
    ],
}];

/// Rules tried on the file name first, then on each folder from the nearest
/// up to the Pack; within one name, the first rule that matches wins. More
/// specific sounds come before general ones ("bass drum" is a KICK, "synth
/// bass" is a BASS, "synth perc" is a PERC).
const RULES: &[Rule] = &[
    Rule {
        sound_type: SoundType::Kick,
        keywords: &[
            "bass drum",
            "bassdrum",
            "bassdrums",
            "base drum",
            "basedrum",
            "basedrums",
            "kick",
            "kicks",
            "bd",
            "kik",
            "kck",
        ],
    },
    Rule {
        sound_type: SoundType::Snare,
        keywords: &["snare", "snares", "sd", "snr"],
    },
    Rule {
        sound_type: SoundType::Clap,
        keywords: &[
            "clap",
            "claps",
            "handclap",
            "handclaps",
            "cp",
            "snap",
            "snaps",
        ],
    },
    Rule {
        sound_type: SoundType::Hat,
        keywords: &[
            "hat",
            "hats",
            "hihat",
            "hihats",
            "openhat",
            "closedhat",
            "hh",
            "ch",
            "oh",
            "chh",
            "ohh",
            "phh",
            "hhch",
            "hhoh",
            "charleston",
        ],
    },
    Rule {
        sound_type: SoundType::Cymbal,
        keywords: &[
            "cymbal", "cymbals", "crash", "crashes", "ride", "rides", "cym", "cy", "china",
            "splash", "cup 626",
        ],
    },
    Rule {
        sound_type: SoundType::Tom,
        keywords: &["tom", "toms", "lt", "mt", "ht"],
    },
    Rule {
        sound_type: SoundType::Perc,
        keywords: &[
            "perc",
            "percs",
            "percussion",
            "percussive",
            "shaker",
            "shakers",
            "cabasa",
            "cowbell",
            "cowbells",
            "cowb",
            "cb",
            "rim",
            "rims",
            "rimshot",
            "rimshots",
            "rs",
            "cross stick",
            "sidestick",
            "side stick",
            "conga",
            "congas",
            "bongo",
            "bongos",
            "clave",
            "claves",
            "tamb",
            "tambourine",
            "tambo",
            "block",
            "woodblock",
            "triangle",
            "agogo",
            "maracas",
            "timbale",
            "timbales",
            "timbal",
            "timpani",
            "djembe",
            "quijada",
            "star chime",
            "whistle long",
            "whistle short",
            "guiro",
            "cuica",
        ],
    },
    Rule {
        sound_type: SoundType::Bass,
        keywords: &["bass", "basses", "bassline", "sub", "subs", "reese"],
    },
    Rule {
        sound_type: SoundType::Vox,
        keywords: &[
            "vox", "vocal", "vocals", "voice", "voices", "choir", "vocoder", "speech", "spoken",
        ],
    },
    Rule {
        sound_type: SoundType::Pad,
        keywords: &[
            "pad",
            "pads",
            "chordpad",
            "string",
            "strings",
            "drone",
            "drones",
            "texture",
            "textures",
            "atmosphere",
            "atmospheres",
            "atmos",
        ],
    },
    Rule {
        sound_type: SoundType::Keys,
        keywords: &[
            "keys",
            "piano",
            "pianos",
            "e piano",
            "epiano",
            "ep",
            "rhodes",
            "organ",
            "organs",
            "wurli",
            "wurlitzer",
            "clav",
            "clavinet",
            "harpsichord",
            "vibes",
            "vibraphone",
            "marimba",
            "celesta",
            "celeste",
            "harpsi",
            "pianet",
            "harmonium",
        ],
    },
    Rule {
        sound_type: SoundType::Synth,
        keywords: &[
            "synth",
            "synths",
            "synthesizer",
            "lead",
            "leads",
            "arp",
            "arps",
            "arpeggio",
            "pluck",
            "plucks",
            "stab",
            "stabs",
            "chord",
            "chords",
            "seq",
            "sequence",
            "waveform",
            "waveforms",
        ],
    },
    Rule {
        sound_type: SoundType::Fx,
        keywords: &[
            "fx", "sfx", "effect", "effects", "noise", "noises", "riser", "risers", "sweep",
            "sweeps", "impact", "impacts", "laser", "lasers", "zap", "glitch", "foley", "whoosh",
        ],
    },
];

/// Rules tried only when nothing in the path matches [`RULES`]: the name of a
/// synthesizer, which any other word outranks (a "MicroMoog FX" folder is FX).
const LAST_RULES: &[Rule] = &[Rule {
    sound_type: SoundType::Synth,
    keywords: &["micro moog", "omni"],
}];

/// Tried after [`LAST_RULES`], but not on a Multisample's note: bells or steel
/// drums recorded at every pitch are an instrument to play.
const HIT_RULES: &[Rule] = &[Rule {
    sound_type: SoundType::Perc,
    keywords: &["drum", "drums", "bell", "bells"],
}];

/// Tried on the Pack's own name when nothing inside it matches: Packs whose
/// Samples have invented names. On a Multisample's note only the SYNTH rule is
/// tried, as a pitched set is an instrument to play whatever its Pack.
const PACK_RULES: &[Rule] = &[
    Rule {
        sound_type: SoundType::Synth,
        keywords: &[
            "minimoog",
            "oberheim matrix",
            "roland alpha juno",
            "roland jv",
            "yamaha pss",
            "modular creations",
            "dr sample",
            "mirage",
            "tape fragments",
            "trumpet fragments",
            "sh 5",
            "sys 100 m",
        ],
    },
    Rule {
        sound_type: SoundType::Perc,
        keywords: &["wendel", "modular drums"],
    },
    Rule {
        sound_type: SoundType::Fx,
        keywords: &["synare", "found sounds", "databenders"],
    },
];

/// Tried last, and not on a Multisample's note: words too vague, or names too
/// particular to one Pack, to outrank anything else in the path. Many are hits
/// copied into a kit folder, which take the type of the originals.
const VAGUE_RULES: &[Rule] = &[
    Rule {
        sound_type: SoundType::Clap,
        keywords: &["clapnormal"],
    },
    Rule {
        sound_type: SoundType::Hat,
        keywords: &["hatopen"],
    },
    Rule {
        sound_type: SoundType::Cymbal,
        keywords: &["crashtwo"],
    },
    Rule {
        sound_type: SoundType::Bass,
        keywords: &["synthbass"],
    },
    Rule {
        sound_type: SoundType::Loop,
        keywords: &["loopoz"],
    },
    Rule {
        sound_type: SoundType::Synth,
        keywords: &[
            "synht",
            "saw",
            "jd 800",
            "blip perkons",
            "stun perkons",
            "click lxr",
        ],
    },
    Rule {
        sound_type: SoundType::Fx,
        keywords: &[
            "scratch", "rev mo", "rev 2 mo", "rev b", "chrev", "buzzer", "rise", "growl",
            "blaster", "stun gun", "dripper",
        ],
    },
    Rule {
        sound_type: SoundType::Perc,
        keywords: &[
            "tabla",
            "udu",
            "brush",
            "roll",
            "whistle",
            "ss lindrum",
            "ma jupiter",
            "wendel",
            "tone",
            "splat",
            "wub",
            "crunch",
            "smash",
            "blip",
            "clack",
            "click",
            "cup verb",
            "knock",
            "muffed",
            "punch",
            "scatter",
            "slap",
            "springy",
            "thump",
        ],
    },
];

/// The Auto Tags and Sound Type of the Sample with identity `id` (its
/// Pack-group path plus its relative path in the Pack, `/`-separated) in the
/// Pack named `pack` (empty if it is in none). A Multisample's note that no rule
/// matches is a SYNTH: a pitched set under an invented patch name.
pub fn auto_tag(id: &str, pack: &str, is_multisample_note: bool) -> AutoTagging {
    let fallback = if is_multisample_note {
        SoundType::Synth
    } else {
        SoundType::Other
    };
    let parts: Vec<Vec<String>> = in_pack_parts(id, pack).into_iter().map(words).collect();
    let sound_type = matched_sound_type(&parts, is_multisample_note)
        .or_else(|| pack_sound_type(pack, is_multisample_note))
        .or_else(|| {
            (!is_multisample_note)
                .then(|| nearest_match(VAGUE_RULES, &parts))
                .flatten()
        })
        .unwrap_or(fallback);
    let mut tags = Vec::new();
    if !pack.is_empty() {
        tags.push(pack.to_string());
    }
    if sound_type != SoundType::Other {
        tags.push(sound_type.as_str().to_lowercase());
    }
    AutoTagging { sound_type, tags }
}

/// The parts of `id` below the Pack folder, nearest first: the file name
/// (without extension), then its folders. The Pack's own name is left out, so
/// a Pack called "Tom From Mars" doesn't make everything in it a TOM.
fn in_pack_parts<'a>(id: &'a str, pack: &str) -> Vec<&'a str> {
    let parts: Vec<&str> = id.split('/').collect();
    let start = match pack {
        "" => 0,
        pack => parts.iter().position(|p| *p == pack).map_or(0, |i| i + 1),
    };
    let mut inside: Vec<&str> = parts[start..].to_vec();
    if let Some(file) = inside.last_mut() {
        *file = file.rsplit_once('.').map_or(*file, |(stem, _)| stem);
    }
    inside.reverse();
    inside
}

fn matched_sound_type(parts: &[Vec<String>], is_multisample_note: bool) -> Option<SoundType> {
    for rule in WHOLE_PATH_RULES {
        if parts.iter().any(|part| matches(rule, part)) {
            return Some(rule.sound_type);
        }
    }
    let hit_rules = if is_multisample_note { &[] } else { HIT_RULES };
    [RULES, LAST_RULES, hit_rules]
        .into_iter()
        .find_map(|rules| nearest_match(rules, parts))
}

fn pack_sound_type(pack: &str, is_multisample_note: bool) -> Option<SoundType> {
    let pack = words(pack);
    PACK_RULES
        .iter()
        .filter(|rule| !is_multisample_note || rule.sound_type == SoundType::Synth)
        .find(|rule| matches(rule, &pack))
        .map(|rule| rule.sound_type)
}

/// The type of the first rule to match the nearest part that any rule matches.
fn nearest_match(rules: &[Rule], parts: &[Vec<String>]) -> Option<SoundType> {
    parts
        .iter()
        .find_map(|part| rules.iter().find(|rule| matches(rule, part)))
        .map(|rule| rule.sound_type)
}

fn matches(rule: &Rule, words: &[String]) -> bool {
    rule.keywords.iter().any(|keyword| {
        let keyword: Vec<&str> = keyword.split(' ').collect();
        words
            .windows(keyword.len())
            .any(|w| w.iter().zip(&keyword).all(|(a, b)| a == b))
    })
}

/// The lower-case words of a file or folder name. Words break at anything
/// that isn't a letter or digit, between letters and digits ("BD01"), and
/// where a lower-case letter meets an upper-case one ("HiHat") two or more
/// capitals run into a capitalised word ("FXLaser"), so keywords match whole words only: "bd" never matches inside "abdomen".
fn words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut prev: Option<char> = None;
    let mut capitals = 0;
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        if !c.is_alphanumeric() {
            flush(&mut word, &mut words);
            prev = None;
            capitals = 0;
            continue;
        }
        if let Some(p) = prev {
            let starts_word = c.is_uppercase() && chars.peek().is_some_and(|n| n.is_lowercase());
            let boundary = (p.is_alphabetic() != c.is_alphabetic())
                || (p.is_lowercase() && c.is_uppercase())
                || (capitals >= 2 && starts_word);
            if boundary {
                flush(&mut word, &mut words);
            }
        }
        word.extend(c.to_lowercase());
        prev = Some(c);
        capitals = if c.is_uppercase() { capitals + 1 } else { 0 };
    }
    flush(&mut word, &mut words);
    words
}

fn flush(word: &mut String, words: &mut Vec<String>) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}
