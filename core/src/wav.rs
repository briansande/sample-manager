//! Reads WAV files: the facts in the header (only the chunk headers are read,
//! so this stays cheap on a network share) and, when asked, the audio itself to
//! draw a waveform. It only ever reads.

use crate::{AudioFacts, Peak};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// The audio facts in the WAV at `path`, or `None` if its header can't be read
/// as a WAV with a format and a data chunk.
pub fn read_facts(path: &Path) -> std::io::Result<Option<AudioFacts>> {
    let file = File::open(path)?;
    let file_len = file.metadata()?.len();
    Ok(
        locate_audio(&mut BufReader::new(file), file_len).map(|audio| {
            let format = audio.format;
            AudioFacts {
                channels: format.channels,
                bits_per_sample: format.bits_per_sample,
                sample_rate: format.sample_rate,
                frames: audio.frames,
                length_seconds: audio.frames as f64 / format.sample_rate as f64,
            }
        }),
    )
}

/// The waveform of the WAV at `path` as at most `points` peaks, each the lowest
/// and highest sample (over every channel) in an equal stretch of the audio,
/// from -1.0 to 1.0. Empty if the header or the sample encoding can't be read.
pub fn read_peaks(path: &Path, points: usize) -> std::io::Result<Vec<Peak>> {
    let file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut r = BufReader::with_capacity(1 << 16, file);
    let Some(audio) = locate_audio(&mut r, file_len) else {
        return Ok(Vec::new());
    };
    let Some(decode) = decoder(&audio.format) else {
        return Ok(Vec::new());
    };
    let frames = audio.frames;
    let buckets = (points as u64).min(frames) as usize;
    let mut peaks = vec![
        Peak {
            min: f32::INFINITY,
            max: f32::NEG_INFINITY,
        };
        buckets
    ];
    let channels = audio.format.channels as usize;
    let bytes_per_sample = audio.format.block_align as usize / channels;
    let mut frame = vec![0u8; audio.format.block_align as usize];
    r.seek(SeekFrom::Start(audio.data_start))?;
    for i in 0..frames {
        if r.read_exact(&mut frame).is_err() {
            break;
        }
        let peak = &mut peaks[(i as u128 * buckets as u128 / frames as u128) as usize];
        for sample in frame.chunks_exact(bytes_per_sample).take(channels) {
            let v = decode(sample);
            peak.min = peak.min.min(v);
            peak.max = peak.max.max(v);
        }
    }
    // A stretch the file ended before reaching stays flat at silence.
    for peak in &mut peaks {
        if peak.min > peak.max {
            *peak = Peak { min: 0.0, max: 0.0 };
        }
    }
    Ok(peaks)
}

/// A WAV's whole audio.
pub(crate) struct Sound {
    pub sample_rate: u32,
    channels: u16,
    /// Interleaved by channel, from -1.0 to 1.0.
    pub samples: Vec<f32>,
}

impl Sound {
    /// With one channel copied to every new one, or those beyond `channels` dropped.
    pub fn with_channels(self, channels: u16) -> Sound {
        if self.channels == channels {
            return self;
        }
        let own = self.channels as usize;
        let samples = self
            .samples
            .chunks_exact(own)
            .flat_map(|frame| (0..channels as usize).map(move |c| frame[c.min(own - 1)]))
            .collect();
        Sound {
            channels,
            samples,
            ..self
        }
    }
}

/// The audio of the WAV at `path`, or `None` if its header or sample encoding
/// can't be read.
pub(crate) fn read_sound(path: &Path) -> std::io::Result<Option<Sound>> {
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let Some(audio) = locate_audio(&mut BufReader::new(&file), file_len) else {
        return Ok(None);
    };
    let Some(decode) = decoder(&audio.format) else {
        return Ok(None);
    };
    let format = audio.format;
    let mut bytes = vec![0u8; (audio.frames * u64::from(format.block_align)) as usize];
    file.seek(SeekFrom::Start(audio.data_start))?;
    file.read_exact(&mut bytes)?;
    let bytes_per_sample = (format.block_align / format.channels) as usize;
    Ok(Some(Sound {
        sample_rate: format.sample_rate,
        channels: format.channels,
        samples: bytes.chunks_exact(bytes_per_sample).map(decode).collect(),
    }))
}

const FORMAT_PCM: u16 = 1;
const FORMAT_FLOAT: u16 = 3;
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;

struct Format {
    /// PCM or float; an extensible header's sub-format is already resolved.
    tag: u16,
    channels: u16,
    sample_rate: u32,
    block_align: u16,
    bits_per_sample: u16,
}

/// Where a WAV's audio sits and how it is encoded.
struct Audio {
    format: Format,
    data_start: u64,
    frames: u64,
}

/// How to turn one encoded sample into a value from -1.0 to 1.0, if the format
/// is one this can read.
fn decoder(format: &Format) -> Option<fn(&[u8]) -> f32> {
    let bytes = format.block_align / format.channels;
    let decode: fn(&[u8]) -> f32 = match (format.tag, format.bits_per_sample, bytes) {
        (FORMAT_PCM, 8, 1) => |b| (b[0] as f32 - 128.0) / 128.0,
        (FORMAT_PCM, 9..=16, 2) => |b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
        (FORMAT_PCM, 17..=24, 3) => {
            |b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0
        }
        (FORMAT_PCM, 25..=32, 4) => {
            |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0
        }
        (FORMAT_FLOAT, 32, 4) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).clamp(-1.0, 1.0),
        (FORMAT_FLOAT, 64, 8) => {
            |b| (f64::from_le_bytes(b[..8].try_into().unwrap()) as f32).clamp(-1.0, 1.0)
        }
        _ => return None,
    };
    Some(decode)
}

fn locate_audio(r: &mut (impl Read + Seek), file_len: u64) -> Option<Audio> {
    let mut riff = [0u8; 12];
    r.read_exact(&mut riff).ok()?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return None;
    }
    let mut format = None;
    let mut pos = 12u64;
    loop {
        let mut header = [0u8; 8];
        r.read_exact(&mut header).ok()?;
        let id = &header[0..4];
        let size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as u64;
        pos += 8;
        if id == b"fmt " {
            if size < 16 {
                return None;
            }
            let mut fmt = [0u8; 26];
            let read = (size as usize).min(fmt.len());
            r.read_exact(&mut fmt[..read]).ok()?;
            let mut tag = u16::from_le_bytes([fmt[0], fmt[1]]);
            if tag == FORMAT_EXTENSIBLE && read >= 26 {
                // The sub-format GUID starts with the plain format tag.
                tag = u16::from_le_bytes([fmt[24], fmt[25]]);
            }
            format = Some(Format {
                tag,
                channels: u16::from_le_bytes([fmt[2], fmt[3]]),
                sample_rate: u32::from_le_bytes(fmt[4..8].try_into().unwrap()),
                block_align: u16::from_le_bytes([fmt[12], fmt[13]]),
                bits_per_sample: u16::from_le_bytes([fmt[14], fmt[15]]),
            });
        } else if id == b"data" {
            let format = format?;
            if format.channels == 0 || format.sample_rate == 0 || format.block_align == 0 {
                return None;
            }
            // A data size past the end of the file (truncated, or a streaming
            // writer's placeholder) counts only the bytes actually there.
            let data_len = size.min(file_len.saturating_sub(pos));
            return Some(Audio {
                frames: data_len / format.block_align as u64,
                data_start: pos,
                format,
            });
        }
        // Chunks are padded to an even length.
        pos += size + (size & 1);
        r.seek(SeekFrom::Start(pos)).ok()?;
    }
}
