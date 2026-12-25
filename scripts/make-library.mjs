// Write a small fake Library of tiny valid WAVs, laid out like the real one:
// vendor / Pack / WAV / hit folders, a "- 16bit" sibling Pack holding Versions,
// a "- Legacy" Pack, DAW-copy folders the skip list drops, non-WAV files, and a
// Multisample, one named by MIDI number, and a few Series of numbered hits. Also exports makeCard, a fake M8 Card. For checking the running app; see docs/agents/running-the-app.md.
//
//   node scripts/make-library.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const MONO_16 = { bits: 16, channels: 1, rate: 44100 };
const STEREO_24 = { bits: 24, channels: 2, rate: 48000 };

/** Bytes of a PCM WAV a few frames long. */
function wav({ bits, channels, rate }, frames = 8) {
  const align = (channels * bits) / 8;
  const data = Buffer.alloc(frames * align, 0x11);
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + data.length, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20); // PCM
  head.writeUInt16LE(channels, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate * align, 28);
  head.writeUInt16LE(align, 32);
  head.writeUInt16LE(bits, 34);
  head.write("data", 36);
  head.writeUInt32LE(data.length, 40);
  return Buffer.concat([head, data]);
}

const NOTES = ["0_Square_ARP_C-2", "24_Square_ARP_C0", "60_Square_ARP_C3", "102_Square_ARP_F#6"];

const MIDI_NUMBERS = Array.from({ length: 61 }, (_, i) => i + 24);

const HITS = [..."AB"].flatMap((decay) => Array.from({ length: 12 }, (_, i) => `BD A 808 Decay ${decay} ${i + 1}`));

/** Relative path -> file bytes. */
const FILES = {
  "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav": wav(STEREO_24),
  "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav": wav(STEREO_24),
  "Vendor/808 From Mars/WAV/Snares/Snare 01.wav": wav(STEREO_24),
  "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV": wav(MONO_16),
  "Vendor/808 From Mars/WAV/Misc/Thing.wav": wav(MONO_16),
  ...Object.fromEntries(HITS.map((n) => [`Vendor/808 From Mars/WAV/Kicks/${n}.wav`, wav(STEREO_24)])),
  "Vendor/808 From Mars/Maschine/Kick 01.wav": wav(STEREO_24),
  "Vendor/808 From Mars/AIFF/Kick 01.aif": Buffer.from("FORM....AIFF"),
  "Vendor/808 From Mars/Project.als": Buffer.from("ableton project"),
  "Vendor/808 From Mars - 16bit/WAV/Kicks/Kick 01.wav": wav(MONO_16),
  "Vendor/808 From Mars - 16bit/WAV/Hats/Closed/CH 01.WAV": wav(MONO_16),
  "Vendor/808 From Mars - Legacy/WAV/Kick 01.wav": wav(MONO_16),
  "Vendor/SID From Mars/WAV/Leads/Lead 01.wav": wav(MONO_16),
  "Vendor/SID From Mars/WAV/Bass/Sub 01.wav": wav(MONO_16),
  ...Object.fromEntries(NOTES.map((n) => [`Vendor/Synth From Mars/WAV/Instruments/Square/${n}.wav`, wav(STEREO_24)])),
  ...Object.fromEntries(
    MIDI_NUMBERS.map((n) => [`Vendor/Micro From Mars/WAV/MicroMoog 1/SFM-MicroMoog1-${n}.wav`, wav(STEREO_24)]),
  ),
};

export function makeLibrary(root) {
  for (const [rel, bytes] of Object.entries(FILES)) {
    const file = join(root, rel);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, bytes);
  }
}

/** What a used M8 Card holds outside `/LIB`, plus a `/LIB` that has drifted
 * from its record file: one recorded file gone (missing) and one put there by
 * hand (unrecognised), so the Card view shows both flags. */
const CARD_FILES = {
  "Songs/Techno Jam.m8s": Buffer.from("M8VERSION song"),
  "Instruments/Acid Bass.m8i": Buffer.from("M8VERSION instrument"),
  "Samples/Mine/kick.wav": wav(MONO_16),
  "LIB/Old Kit/KICK/my kick.wav": wav(MONO_16),
  "LIB/sample-library.json": Buffer.from(
    JSON.stringify({
      files: [
        {
          card_path: "/LIB/Old Kit/KICK/Old Kick.wav",
          sample_id: "Vendor/Gone Pack/Kicks/Old Kick.wav",
          version_path: "Vendor/Gone Pack/Kicks/Old Kick.wav",
          size: 60,
          uploaded_at: 1797724800,
        },
      ],
    }),
  ),
};

/** Write a fake M8 Card: songs, instruments, hand-placed samples and a drifted `/LIB`. */
export function makeCard(root) {
  for (const [rel, bytes] of Object.entries(CARD_FILES)) {
    const file = join(root, rel);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, bytes);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = process.argv[2];
  if (!root) {
    console.error("usage: node scripts/make-library.mjs <folder>");
    process.exit(1);
  }
  makeLibrary(root);
  console.log(`Fake Library written to ${root}`);
}
