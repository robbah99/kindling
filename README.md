# Kindling

An open-source editor for the **Atomic Amps AmpliFire** guitar amp modeler: AmpliFire 6,
AmpliFire 12, AF3 and the original AmpliFire.

This project brings the pedal to current systems: a fast native desktop app plus a
command-line tool, built on a fully documented USB protocol.

> **Unofficial.** Not affiliated with or endorsed by Atomic Amps or Studio Devil.
> "AmpliFire" and "Atomic Amps" are trademarks of their owners. Use at your own risk and
> keep backups (the app makes them easy).

![Edit screen](assets/screenshots/edit.png)

## Features

**Edit**
- The whole signal chain at a glance: PRE (mono) → amp → cabinet → POST (stereo).
- Click a block to edit it, double-click to switch it on or off.
- Drag blocks to any position the pedal allows (PRE/POST, Boost order, FX loop position),
  with drop markers that show exactly where the block will land.
- Every parameter with its real name, range and unit; amp knobs; live changes on the pedal.
- A list of changes since the last save, per-parameter revert, and A/B compare between the
  saved and the edited preset.

**Stage view**
- One button turns the window into a big, simple view for playing live: the preset as a
  large dropdown (empty presets left out) with previous/next, big on/off tiles for every
  effect, the amp knobs and the main knob of each active effect.
- Arrow keys or Page Up/Down change preset, F11 is full screen, Ctrl+S saves.

**Presets**
- Instant preset switching: presets are cached on your computer and checked against the
  pedal in the background.
- Save, save as, rename, reorder, clear (right-click a preset), import and export `.pre` files
  (compatible with the original editor).

**Cabinets**
- Frequency response of the preset's cabinet compared with a user slot or a new IR.
- Import impulse responses from WAV or AIFF at any sample rate; they are converted to the
  pedal's format (48 kHz, 2 × 1024 samples).
- Import and export `.cab` files.

**Controls and globals**
- Footswitch modes and A/B presets (6 or 12 switches depending on the model), expression
  pedal ranges, MIDI CC assignments.
- Output levels and modes, MIDI, tempo, tuner and display settings, global gate, FX loop.

**Backup and restore**
- Full backups in the original editor's `.abu` format.
- Restore any mix of presets, user cabinets and globals. Whatever gets overwritten is saved
  to a safety backup first, and globals from a different model are refused.

| Stage view | Cabinets |
|---|---|
| ![Stage view](assets/screenshots/stage.png) | ![Cabinets](assets/screenshots/cabinets.png) |
| **Controls** | **Globals** |
| ![Controls](assets/screenshots/controls.png) | ![Globals](assets/screenshots/globals.png) |
| **Backup & restore** | |
| ![Backup](assets/screenshots/backup.png) | |

Not supported: firmware updates. The pedal's tuner cannot be started or read over USB;
start it on the pedal (hold SAVE for one second).

## Supported hardware

| Model | Status |
|---|---|
| AmpliFire 6 | Tested (DSP 6.2.0, system 3.4.1) |
| AmpliFire 12 | Expected to work, not yet tested on hardware |
| AF3, original AmpliFire | Expected to work, not yet tested on hardware |

The pedal connects as a standard USB HID device, so no drivers are needed.

## Install

Download the file for your system from the
[latest release](https://github.com/robbah99/kindling/releases/latest). No drivers
are needed: the pedal is a standard USB device.

The programs are not code-signed, so each system asks once before the first start (see
below). `kindling` is the app; `kindling-cli` is the command-line tool.

### Windows

1. Download `kindling-windows-x86_64.zip` and unzip it.
2. Run `kindling.exe`.
3. The first time, Windows may show "Windows protected your PC". Click **More info**, then
   **Run anyway**.

### macOS (Apple Silicon)

1. Download `kindling-macos-arm64.tar.gz` and open it.
2. The first time, right-click `kindling` and choose **Open** (macOS blocks
   unsigned programs on a normal double-click). Or, in Terminal:
   `xattr -d com.apple.quarantine kindling`

### Linux (x86-64)

```sh
tar xzf kindling-linux-x86_64.tar.gz
cd kindling-linux-x86_64
./install.sh
```

`install.sh` puts the programs in `~/.local/bin`, adds a menu entry, and offers to install a
USB rule (needs sudo once) so you can use the pedal without root. Unplug and replug the
pedal afterwards. To add only the USB rule: `./install.sh --rule-only`.

### Build from source

With [Rust](https://rustup.rs) installed (on Linux also `libudev-dev`, or `systemd-devel` on
Fedora):

```sh
git clone https://github.com/robbah99/kindling.git
cd kindling
cargo build --release
```

The programs are in `target/release/`. On Linux, `packaging/linux/install.sh` builds and
installs everything, including the USB rule.

## Command line

`kindling-cli` can do everything the app does, which is handy for scripting and diagnostics.

```sh
kindling-cli info                                  # model, firmware, current preset
kindling-cli presets                               # list preset names
kindling-cli preset 3                              # all parameters of preset 3
kindling-cli set "Main Level" -3                   # set any parameter by name
kindling-cli set Amp/Gain 6.5                      # Group/Name when a name is ambiguous
kindling-cli globals                               # all global settings
kindling-cli backup my-pedal.abu                   # full backup
kindling-cli restore my-pedal.abu --presets 1-10 --cabs all --yes
kindling-cli import-ir my-cab.wav --slot 10 --name "My cab"
kindling-cli export-preset 3 lead.pre
kindling-cli import-preset lead.pre --slot 20 --yes
```

Commands that write to the pedal only do so with `--yes`; without it they show what would
change. Run `kindling-cli --help` for the full list.

## How it works

The original editor was reverse-engineered with Ghidra to recover the USB protocol, the
data formats and the full parameter map (387 parameters with names, ranges and units).
Everything is documented in [notes/protocol.md](notes/protocol.md); the scripts used are
in [tools/](tools/).

```
crates/kindling-core   USB protocol, data formats, parameter map, IR conversion, restore
crates/kindling-cli    the `kindling-cli` command
crates/kindling-gui    the `kindling` desktop app (egui)
```

## Development

```sh
cargo test --workspace
cargo run -p kindling-gui --release
```

Some tests use the factory preset set from the original editor's download, which is not
redistributed here; they are skipped when it is missing (see `crates/kindling-core/tests/backup.rs`).

For screenshots and debugging, the app reads a few environment variables:
`KINDLING_TAB` (edit, cabinets, controls, globals, backup), `KINDLING_PRESET` (1-128),
`KINDLING_SIZE` (for example `1900x1150`) and `KINDLING_SCREENSHOT` (save a PNG, then quit).

## License

[MIT](LICENSE)
