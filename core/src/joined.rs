//! Builds the one WAV a joined Multisample is on the Card: its notes from C0 to
//! C5 one after another, each starting at a cue marker, for the M8 to slice
//! (SLICE set to FILE). A note the Multisample lacks is repitched from the
//! nearest one it has.
//!
//! It starts at C0 because the M8 plays the first slice on its lowest note,
//! which sounds as C0, so every slice plays at its true pitch.

use crate::wav::{self, Sound};
use crate::AudioFacts;
use std::f64::consts::PI;
use std::io::{Error, ErrorKind, Result, Seek, SeekFrom, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

/// C0 to C5, in semitones above C-2.
const PITCHES: RangeInclusive<i32> = 24..=84;
/// The notes held, as the end of a Card name says it.
pub(crate) const RANGE_NAME: &str = "C0-C5";

/// Bytes of everything in the file but the audio, its padding included.
const OVERHEAD: u64 = 12 + 24 + 8 + 1 + 12 + 24 * 61;

/// A note to build from: its pitch, and what stands for its audio.
pub(crate) struct Note<T> {
    pub pitch: i32,
    pub audio: T,
}

/// The note to play at `pitch`, the lower one on a tie. `notes` is never empty.
fn nearest<T>(notes: &[Note<T>], pitch: i32) -> &Note<T> {
    notes
        .iter()
        .min_by_key(|n| ((n.pitch - pitch).abs(), n.pitch))
        .expect("a Multisample has notes")
}

/// How much faster than recorded a note plays to sound at `pitch`.
fn speed(from: i32, pitch: i32) -> f64 {
    2f64.powf(f64::from(pitch - from) / 12.0)
}

/// About how large the file will be, given the size of each note's own file.
pub(crate) fn estimated_size(notes: &[Note<u64>]) -> u64 {
    let audio: f64 = PITCHES
        .map(|pitch| {
            let note = nearest(notes, pitch);
            note.audio as f64 / speed(note.pitch, pitch)
        })
        .sum();
    audio.ceil() as u64 + OVERHEAD
}

/// Write the joined file of `notes`. It has the highest sample rate and most
/// channels among them, and 24 bits unless all have 16 or fewer.
pub(crate) fn write(notes: &[Note<PathBuf>], out: &mut (impl Write + Seek)) -> Result<()> {
    let mut used: Vec<(i32, &Note<PathBuf>)> = Vec::new();
    let mut facts: Vec<AudioFacts> = Vec::new();
    for pitch in PITCHES {
        let note = nearest(notes, pitch);
        if used.last().is_none_or(|(_, last)| last.audio != note.audio) {
            facts.push(wav::read_facts(&note.audio)?.ok_or_else(|| unreadable(&note.audio))?);
        }
        used.push((pitch, note));
    }
    let rate = facts.iter().map(|f| f.sample_rate).max().unwrap_or(44_100);
    let channels = facts.iter().map(|f| f.channels).max().unwrap_or(1).min(2);
    let bits: u16 = if facts.iter().all(|f| f.bits_per_sample <= 16) {
        16
    } else {
        24
    };
    let block_align = channels * bits / 8;

    out.write_all(b"RIFF\0\0\0\0WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?;
    out.write_all(&channels.to_le_bytes())?;
    out.write_all(&rate.to_le_bytes())?;
    out.write_all(&(rate * u32::from(block_align)).to_le_bytes())?;
    out.write_all(&block_align.to_le_bytes())?;
    out.write_all(&bits.to_le_bytes())?;
    out.write_all(b"data\0\0\0\0")?;

    let mut starts: Vec<u64> = Vec::new();
    let mut frames = 0u64;
    let mut loaded: Option<(&Path, Sound)> = None;
    for (pitch, note) in used {
        let path = note.audio.as_path();
        if loaded.as_ref().is_none_or(|(p, _)| *p != path) {
            let sound = wav::read_sound(path)?.ok_or_else(|| unreadable(path))?;
            loaded = Some((path, sound.with_channels(channels)));
        }
        let (_, sound) = loaded.as_ref().expect("loaded above");
        let step = speed(note.pitch, pitch) * f64::from(sound.sample_rate) / f64::from(rate);
        let audio = if step == 1.0 {
            encode(&sound.samples, bits)
        } else {
            encode(&resample(&sound.samples, channels as usize, step), bits)
        };
        out.write_all(&audio)?;
        starts.push(frames);
        frames += audio.len() as u64 / u64::from(block_align);
    }

    let data_len = frames * u64::from(block_align);
    if data_len % 2 == 1 {
        out.write_all(&[0])?;
    }
    write_cues(&starts, out)?;
    let end = out.stream_position()?;
    let too_large = |_| Error::new(ErrorKind::InvalidData, "too large for one WAV file");
    let riff_len = u32::try_from(end - 8).map_err(too_large)?;
    out.seek(SeekFrom::Start(4))?;
    out.write_all(&riff_len.to_le_bytes())?;
    out.seek(SeekFrom::Start(40))?;
    out.write_all(&(data_len as u32).to_le_bytes())?;
    out.seek(SeekFrom::Start(end))?;
    Ok(())
}

fn unreadable(path: &Path) -> Error {
    let reason = format!("{} cannot be read as a WAV file", path.display());
    Error::new(ErrorKind::InvalidData, reason)
}

fn write_cues(starts: &[u64], out: &mut impl Write) -> Result<()> {
    out.write_all(b"cue ")?;
    out.write_all(&(4 + 24 * starts.len() as u32).to_le_bytes())?;
    out.write_all(&(starts.len() as u32).to_le_bytes())?;
    for (i, start) in starts.iter().enumerate() {
        let start = (*start as u32).to_le_bytes();
        out.write_all(&(i as u32 + 1).to_le_bytes())?;
        out.write_all(&start)?;
        out.write_all(b"data\0\0\0\0\0\0\0\0")?;
        out.write_all(&start)?;
    }
    Ok(())
}

fn encode(samples: &[f32], bits: u16) -> Vec<u8> {
    let full = f64::from(1u32 << (bits - 1));
    let bytes = bits as usize / 8;
    let mut out = Vec::with_capacity(samples.len() * bytes);
    for s in samples {
        let v = (f64::from(*s) * full).round().clamp(-full, full - 1.0) as i32;
        out.extend_from_slice(&v.to_le_bytes()[..bytes]);
    }
    out
}

/// Zero crossings of the resampling filter on each side, and table entries for each.
const CROSSINGS: usize = 16;
const TABLE_STEPS: usize = 512;

/// Interleaved `samples` played `step` times as fast, through a windowed sinc
/// filter that also keeps what would alias out.
fn resample(samples: &[f32], channels: usize, step: f64) -> Vec<f32> {
    let table: Vec<f32> = (0..=CROSSINGS * TABLE_STEPS + 1)
        .map(|i| {
            let x = i as f64 / TABLE_STEPS as f64;
            let sinc = if i == 0 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let window = (PI * x / (2 * CROSSINGS) as f64).cos().max(0.0).powi(2);
            (sinc * window) as f32
        })
        .collect();
    let frames = samples.len() / channels;
    let cutoff = (1.0 / step).min(1.0);
    let reach = CROSSINGS as f64 / cutoff;
    let out_frames = (frames as f64 / step).ceil() as usize;
    let mut out = vec![0f32; out_frames * channels];
    for (n, frame) in out.chunks_exact_mut(channels).enumerate() {
        let centre = n as f64 * step;
        let first = (centre - reach).ceil().max(0.0) as usize;
        let last = ((centre + reach).floor() as usize).min(frames.saturating_sub(1));
        for i in first..=last {
            let at = (i as f64 - centre).abs() * cutoff * TABLE_STEPS as f64;
            let below = at as usize;
            let part = (at - below as f64) as f32;
            let weight = table[below] + (table[below + 1] - table[below]) * part;
            for (c, sum) in frame.iter_mut().enumerate() {
                *sum += samples[i * channels + c] * weight;
            }
        }
        for sum in frame {
            *sum *= cutoff as f32;
        }
    }
    out
}
