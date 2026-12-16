# AmpliFire USB protocol

Reverse engineered from the original Windows editor (version 6.2.0.1, C++/JUCE) with Ghidra.
The scripts are in `tools/ghidra/`.

Status legend: **confirmed** = checked against the pedal or real data; **static** = read
from decompiled code and not yet seen on the wire.

## USB

- VID `04d8` (Microchip), PID `003f`. Product string "AmpliFire", manufacturer "Atomic Amps".
- HID, vendor usage page `0xFF00`, one 64-byte input report and one 64-byte output report,
  no report IDs, interrupt endpoints `0x81` IN / `0x01` OUT, 1 ms interval. **confirmed**
- The firmware updater uses a separate PIC bootloader HID device (`PICLoaderHIDDevice`).
  Not implemented, on purpose.

## Framing (static)

Every message fits in one report: `[cmd u8][len u8][payload: len bytes]`. Payload max 62.
The original editor writes `len + 2` bytes after the report-ID byte. hidapi on Windows pads
the write to 64, so we always send 64 bytes.

The read thread delivers every incoming report to the protocol. Replies are matched by
command byte. `CE` messages are unsolicited and go to a listener.

## Commands (static)

| Host sends | Pedal replies | Meaning |
|------------|---------------|---------|
| `B4 00` | `C0 01 B4` (ready) / `C1` | Ping / wait-for-ready, 3 s timeout. **confirmed** |
| `B5 00` | `C0 08 B5 sys0 sys1 sys2 dsp0 dsp1 dsp2 subtype` | Versions. This pedal: sys 3.4.1, DSP 6.2.0, subtype 2. **confirmed** |
| `CA 00` | `CC 01 idx` | Current preset index. **confirmed** |
| `C9 01 n` | `C0` / `C1` | Select preset n |
| `C7 08 key_lo key_hi 00 00 f32le` | none | Set a parameter live by its protocol **key** (not its stored id), value in device units. Globals are stored at once; preset params change the current preset until saved. **confirmed** (Contrast, key 148) |
| `C5 05 type idx_lo idx_hi 00 00` | `C2` | Start a segment read |
| `C0 00` | `C3 len data` … then `C4` | Request the next read chunk |
| `C2 00` | `C0 01 C2` | Start a segment write. **confirmed** |
| `C3 len data[≤62]` | `C0 01 C3` | Write chunk. **confirmed** |
| `C4 07 type idx_lo idx_hi words_lo words_hi crc_lo crc_hi` | `C0 01 C4` | End of write. The pedal ends a read with the same message; `crc` is the BSD checksum of the data. **confirmed** (write to user cab 32, read back identical) |
| `C6 03 type idx_lo idx_hi` | `C0 01 C6` | Commit the segment to flash. Up to 60 s. **confirmed** |
| `B1 05 x 12 23 34 45` / `B2 len data` | | Firmware update start/data. **Do not use** |
| (pedal) `CE len …` | | Unsolicited notify, e.g. a change made on the unit |

`C1` = NACK at any step.

## Segment types (sizes from the read/write call sites; 1, 2, 3, 9, 10, 12, 13 confirmed on the pedal)

A read of a slot that does not exist (e.g. user cab 32) gets `C1 01 C5`.

| Type | Size | Index | Content | File segment |
|------|------|-------|---------|--------------|
| 1 | 0x400 | 0 | Globals | `.glo` seg 0 |
| 2 | 0x44 | preset | Preset name | `.pre` seg 1 |
| 3 | 0x1000 | preset | Preset params | `.pre` seg 0 |
| 5 | 0x44 | amp | Amp model name (?) | |
| 6 | 0x1000 | amp | Amp model data (?) | `.amp` seg 0 |
| 7 | 0x2000 | amp | Amp model IR (?) | |
| 8 | 0x1000 | amp | ? | |
| 9 | 0x40 | cab | User cabinet name | `.cab` seg 1 |
| 10 | 0x2000 | cab | User cabinet IR | `.cab` seg 0 |
| 12 | 0x40 | preset | Preset cabinet name | `.pre` seg 3 |
| 13 | 0x2000 | preset | Preset cabinet IR | `.pre` seg 2 |
| 14 | 0x40 | 0 | Current-edit cabinet name | |
| 15 | 0x2000 | 0 | Current-edit cabinet IR | |

## Data encoding (confirmed on the 2016 backup)

- Segments are arrays of little-endian 32-bit words.
- Parameter blocks are `(id u32, value f32)` pairs, ended by `0xffffffff`.
  Param 0 of a preset is the amp model ID as a float (e.g. 669.0 = "Freedman HBE").
- Names: one character per word, NUL-terminated.
- Cabinet IRs: **stereo, 48 kHz, 1024 samples per channel** (21.3 ms). Words 0–1023 are one channel and 1024–2047 the other. The editor's "no cab" default is a unit impulse at 0 and at 1024. Which half is left is still to confirm; a mono import writes the same data to both.
- File checksum: BSD sum. For each byte b of the words in little-endian order,
  `c = rotr16(c, 1) + b`.

ACKs echo the command they acknowledge: `C0 01 <cmd>`.

## Hardware models

Byte 7 of the version reply is the subtype. The original editor uses it to pick the DSP
firmware: subtype 1 or 2 get the AF3/AF6 build (`AtomicAmp_AF6.ldr`); anything else gets the
original AmpliFire / AmpliFire 12 build (`AtomicAmp.ldr`, `AtomicAmp2.ldr`).

| Subtype | Model | Footswitches | Status |
|---------|-------|--------------|--------|
| 2 | AmpliFire 6 | 6 | **confirmed** |
| 1 | AF3 (assumed) | 3 | static |
| 0 | AmpliFire / AmpliFire 12 | 3 or 12 | static; tell apart from the globals |

## IR import (old editor, static)

`UserCabinetImporter.cpp` accepts WAV and AIFF: PCM 8/16/20/24/32-bit or float, mono or stereo,
at 44.1, 48, 88.2, 96, 176.4 or 192 kHz. It resamples to 48 kHz when needed, truncates to 1024
samples with a window, and zero-pads shorter IRs. The new importer (`kindling_core::ir`)
accepts WAV at any rate.

## Amp model IDs (from the embedded `.amp` files)

10 Plexi, 12 Brit 800, 13 Hot Brit, 20 D Luxe, 21 '59 Bman, 23 US Clean, 24 65 Clean,
30 Top Boost, 40 Rumble, 41 Marc IV Lead, 42 Marc IV EQ, 43 Rumble Brite, 668 Freedman BE,
669 Freedman HBE, 70 Kornfield, 72 Recto, 73 5051, 74 SLO, 80 Arkhan, 90 SV Tee,
990–993 Power EL34 / 6L6 / EL84 / KT88.

## Restore (confirmed)

The original editor restores in this order: amp models (only from a firmware archive),
presets (params 3, name 2, and cab IR 13 + cab name 12 when the preset has one),
user cabinets (IR 10, name 9), globals (1). During a restore it holds back flash commits
and ends with one `C6 03 type FF FF` per written type ("Flushing writes"). The pedal ACKs
these, and the data survives a power cycle (tested on preset slot 13).

There is no factory-reset command. "Restore to factory defaults" in the old editor only
appears for a firmware archive (`.afu`) that contains factory presets, cabinets or globals.
`AF-Final-Prod-Backup-12-2-16.abu` (in `oldapp/`, and as test data) looks like Atomic's
production preset set; its globals come from an older unit (no ids 108–110), so restore
only its presets and cabinets on an AmpliFire 6.

## Parameter map (confirmed)

`tools/extract_params.py` pulls the editor's static table (387 rows × 96 bytes in `.rdata`)
into `crates/kindling-core/data/params.json`. Each row gives:

- `key`: protocol id for `C7`. Unique.
- `id` and `scope`: where the value is stored. Scope 1 = preset params segment (type 3),
  scope 2 = globals segment (type 1). Preset and global ids overlap (Amp Level and Main Level
  are both id 8), so always pair id with scope.
- Name (12-char LCD text), min/max/default in device units, option labels
  (`labels[value - min]`), unit code, UI group, display scale and step.

Checked against a real AmpliFire 6: all 273 preset ids and all 109 stored global ids are in
the table, and every global value is inside its range. The one global id the pedal does not
store is 111 (CC Pitchshifter).

Display: unit `Hz` with scale 0.001 is kHz, `s` with scale 1000 is ms, 0..1 ratios with
scale 100 are %, unit code 6 is a compression ratio, 9 is cents.

Cabinet param (preset id 11): -3 None, -2 Filter only, -1 Matched, 0+ a cabinet id.
Value -4 appears in presets with an embedded IR, so it probably means "from preset"
(unverified).

## Speed (confirmed, AF6 on Linux, `kindling-cli bench`)

| Operation | Per USB round trip |
|---|---|
| Ping (`B4`) | 2 ms |
| Preset name read (68 B) | 10 ms |
| Preset settings read (4 KB) | 24 ms |
| Cabinet IR read (8 KB) | 25 ms |

The USB link itself is fast (2 ms); the rest is the pedal preparing each 62-byte chunk, more
for large blocks. A Windows-style reader that always keeps a read pending gives identical
numbers, and Wine (Windows HID stack) is not faster. Reads cannot be shortened: the two
trailing bytes of `C5` must be zero. So: settings + name ≈ 1.8 s per preset, cab IR ≈ 3.4 s,
all names ≈ 5.2 s; Kindling caches presets to avoid repeating this.

## Changes made on the unit (confirmed)

The pedal sends nothing on its own when a knob is turned or the preset changes on the unit,
even after the ping/version handshake (tested with `kindling-cli listen`). The original editor's
`CE` handler is an empty stub, so `CE` is probably unused. Editors detect preset changes by
polling `CA` (current preset); edits made with the knobs on the unit cannot be read back,
because the pedal does not expose its edit buffer (only the current cabinet, types 14/15).

## Tuner (confirmed: not reachable over USB)

The tuner is a front-panel mode of the DSP firmware (`   TUNER    `, `>>>%4.1f <<<` display
strings in `AtomicAmp_AF6.ldr`, stored one character per 32-bit word). The original editor
has no tuner command, the DSP's own parameter table (439 names) has no tuner on/off, and the
pedal sends nothing over USB while the tuner runs (tested with `kindling-cli listen`). Only
Tuner Ref and Tuner Silent (globals) can be set. An undocumented command cannot be ruled
out without disassembling the DSP code; blind probing is unsafe (flash erase/format
routines exist).

## Still open

- Which half of a stereo cab IR is left.
- Footswitch count/layout on AF12 (globals hold FS1–9, 0, +, − slots: 12 in total).
- Amp segments 5–8 and whether restore needs them.
