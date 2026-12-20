//! Reads the facts in a WAV file's header. Only the chunk headers are read, never
//! the audio itself, so this stays cheap on a network share. It only ever reads.

use crate::AudioFacts;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// The audio facts in the WAV at `path`, or `None` if its header can't be read
/// as a WAV with a format and a data chunk.
pub fn read_facts(path: &Path) -> std::io::Result<Option<AudioFacts>> {
    let file = File::open(path)?;
    let file_len = file.metadata()?.len();
    Ok(parse(&mut BufReader::new(file), file_len))
}

struct Format {
    channels: u16,
    sample_rate: u32,
    block_align: u16,
    bits_per_sample: u16,
}

fn parse(r: &mut (impl Read + Seek), file_len: u64) -> Option<AudioFacts> {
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
            let mut fmt = [0u8; 16];
            r.read_exact(&mut fmt).ok()?;
            format = Some(Format {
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
            let frames = data_len / format.block_align as u64;
            return Some(AudioFacts {
                channels: format.channels,
                bits_per_sample: format.bits_per_sample,
                sample_rate: format.sample_rate,
                frames,
                length_seconds: frames as f64 / format.sample_rate as f64,
            });
        }
        // Chunks are padded to an even length.
        pos += size + (size & 1);
        r.seek(SeekFrom::Start(pos)).ok()?;
    }
}
