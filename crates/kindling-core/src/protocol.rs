//! USB HID protocol, reverse engineered from the original editor (version 6.2.0.1).
//! See `notes/protocol.md`.
//!
//! Every message is `[cmd, len, payload[len]]` inside one 64-byte HID report.

use std::time::{Duration, Instant};

use crate::datafile::checksum;

pub const VID: u16 = 0x04d8;
pub const PID: u16 = 0x003f;
pub const REPORT_SIZE: usize = 64;
/// Largest payload in one data chunk (`C3 len data`).
pub const CHUNK: usize = 62;

pub mod cmd {
    pub const PING: u8 = 0xB4;
    pub const VERSION: u8 = 0xB5;
    pub const ACK: u8 = 0xC0;
    pub const NACK: u8 = 0xC1;
    pub const TRANSFER_START: u8 = 0xC2;
    pub const DATA: u8 = 0xC3;
    pub const TRANSFER_END: u8 = 0xC4;
    pub const READ: u8 = 0xC5;
    pub const COMMIT: u8 = 0xC6;
    pub const SET_PARAM: u8 = 0xC7;
    pub const SELECT_PRESET: u8 = 0xC9;
    pub const GET_PRESET: u8 = 0xCA;
    pub const PRESET_REPLY: u8 = 0xCC;
    /// Unsolicited message from the pedal (e.g. a knob turned on the unit).
    pub const NOTIFY: u8 = 0xCE;
    // 0xB1 / 0xB2 are firmware-update start/data. Deliberately not implemented.
}

/// Segment types for [`Device::read_segment`] / [`Device::write_segment`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Seg {
    Globals = 1,
    PresetName = 2,
    PresetParams = 3,
    AmpName = 5,
    AmpData = 6,
    AmpIr = 7,
    AmpExtra = 8,
    UserCabName = 9,
    UserCabIr = 10,
    PresetCabName = 12,
    PresetCabIr = 13,
    CurrentCabName = 14,
    CurrentCabIr = 15,
}

impl Seg {
    pub fn size(self) -> usize {
        match self {
            Seg::Globals => 0x400,
            Seg::PresetName | Seg::AmpName => 0x44,
            Seg::PresetParams | Seg::AmpData | Seg::AmpExtra => 0x1000,
            Seg::PresetCabName | Seg::UserCabName | Seg::CurrentCabName => 0x40,
            Seg::PresetCabIr | Seg::UserCabIr | Seg::CurrentCabIr | Seg::AmpIr => 0x2000,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("HID: {0}")]
    Io(String),
    #[error("timeout waiting for {0}")]
    Timeout(&'static str),
    #[error("pedal sent NACK during {0}")]
    Nack(&'static str),
    #[error("read data failed checksum (pedal said {words} words, got {got} bytes)")]
    Checksum { words: usize, got: usize },
    #[error("unexpected reply {got:02x?} during {during}")]
    Unexpected { during: &'static str, got: Vec<u8> },
}

pub type Result<T> = std::result::Result<T, Error>;

/// Raw 64-byte report pipe. Implemented by hidapi, and by mocks in tests.
pub trait Transport {
    fn write(&mut self, report: &[u8; REPORT_SIZE]) -> Result<()>;
    /// `Ok(None)` on timeout.
    fn read(&mut self, timeout: Duration) -> Result<Option<[u8; REPORT_SIZE]>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Msg {
    pub cmd: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    pub dsp: [u8; 3],
    pub system: [u8; 3],
    /// Hardware subtype byte, None if not reported. See [`Version::model`].
    pub subtype: Option<u8>,
}

/// Hardware family. The original editor picks the DSP firmware by subtype:
/// 1 or 2 get the AF3/AF6 build, anything else the original/AF12 build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    /// Subtype 2. Confirmed on a real AmpliFire 6.
    Af6,
    /// Subtype 1. Assumed AF3: shares the AF6 firmware build.
    Af3,
    /// Subtype 0 or missing: original AmpliFire / AmpliFire 12 build. Not yet seen on hardware.
    Classic,
}

impl std::fmt::Display for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Model::Af6 => "AF6",
            Model::Af3 => "AF3",
            Model::Classic => "AF / AF12",
        })
    }
}

impl Model {
    /// Physical footswitches. `None` when the subtype does not say (original = 3, AF12 = 12).
    pub fn footswitches(self) -> Option<u8> {
        match self {
            Model::Af6 => Some(6),
            Model::Af3 => Some(3),
            Model::Classic => None,
        }
    }
}

impl Version {
    pub fn model(&self) -> Model {
        match self.subtype {
            Some(2) => Model::Af6,
            Some(1) => Model::Af3,
            _ => Model::Classic,
        }
    }
}

pub struct Device<T: Transport> {
    t: T,
    pub timeout: Duration,
    /// Unsolicited `CE` messages seen while waiting for replies.
    pub notifications: Vec<Vec<u8>>,
    /// Log every packet to stderr.
    pub trace: bool,
    /// Hold back flash commits; [`Device::flush`] commits each written type at once,
    /// as the original editor does during a restore. Confirmed to persist over a power cycle.
    pub defer_commits: bool,
    pending: std::collections::BTreeSet<u8>,
    /// Command byte of the last request, to match ACK/NACK echoes.
    last_cmd: u8,
}

impl<T: Transport> Device<T> {
    pub fn new(t: T) -> Self {
        Device {
            t,
            timeout: Duration::from_secs(2),
            notifications: Vec::new(),
            trace: false,
            defer_commits: false,
            pending: Default::default(),
            last_cmd: 0,
        }
    }

    pub fn into_transport(self) -> T {
        self.t
    }

    pub fn send(&mut self, cmd: u8, payload: &[u8]) -> Result<()> {
        assert!(payload.len() <= CHUNK, "payload too big");
        let mut r = [0u8; REPORT_SIZE];
        r[0] = cmd;
        r[1] = payload.len() as u8;
        r[2..2 + payload.len()].copy_from_slice(payload);
        // Throw away anything still queued (e.g. a reply that came after its timeout),
        // so it cannot be taken for the answer to this request.
        while let Some(old) = self.t.read(Duration::ZERO)? {
            if self.trace {
                eprintln!(
                    "  stale {:02x?}",
                    &old[..2 + (old[1] as usize).min(REPORT_SIZE - 2)]
                );
            }
        }
        if self.trace {
            eprintln!("> {:02x?}", &r[..2 + payload.len()]);
        }
        self.last_cmd = cmd;
        self.t.write(&r)
    }

    /// Wait for a reply whose command is in `want`. Notifications are queued.
    /// ACK/NACK echo the command they answer (`C0 01 <cmd>`); one that answers a different
    /// command is stale and skipped, as is any other message that was not asked for.
    pub fn recv(&mut self, want: &[u8], during: &'static str, timeout: Duration) -> Result<Msg> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Some(r) = self.t.read(left)? else {
                return Err(Error::Timeout(during));
            };
            let len = (r[1] as usize).min(REPORT_SIZE - 2);
            let msg = Msg {
                cmd: r[0],
                payload: r[2..2 + len].to_vec(),
            };
            if self.trace {
                eprintln!("< {:02x?}", &r[..2 + len]);
            }
            let echo_ok = !matches!(msg.cmd, cmd::ACK | cmd::NACK)
                || msg.payload.first().is_none_or(|&c| c == self.last_cmd);
            if msg.cmd == cmd::NOTIFY {
                self.notifications.push(msg.payload);
            } else if !echo_ok {
                if self.trace {
                    eprintln!(
                        "  skipped: answers {:02x}, not {:02x}",
                        msg.payload[0], self.last_cmd
                    );
                }
            } else if want.contains(&msg.cmd) {
                return Ok(msg);
            } else if msg.cmd == cmd::NACK {
                return Err(Error::Nack(during));
            } else if self.trace {
                eprintln!("  skipped unexpected reply during {during}");
            }
        }
    }

    fn expect_ack(&mut self, during: &'static str, timeout: Duration) -> Result<()> {
        self.recv(&[cmd::ACK], during, timeout).map(|_| ())
    }

    /// Wait up to `timeout` for any message from the pedal (e.g. an unsolicited `CE`).
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<Msg>> {
        let Some(r) = self.t.read(timeout)? else {
            return Ok(None);
        };
        let len = (r[1] as usize).min(REPORT_SIZE - 2);
        Ok(Some(Msg {
            cmd: r[0],
            payload: r[2..2 + len].to_vec(),
        }))
    }

    /// `B4` – true when the DSP is up and ready.
    pub fn ping(&mut self) -> Result<bool> {
        self.send(cmd::PING, &[])?;
        match self.recv(&[cmd::ACK, cmd::NACK], "ping", Duration::from_secs(3)) {
            Ok(m) => Ok(m.cmd == cmd::ACK),
            Err(Error::Nack(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// `B5` → `C0 len B5 sys[3] dsp[3] [subtype]`.
    pub fn version(&mut self) -> Result<Version> {
        self.send(cmd::VERSION, &[])?;
        let m = self.recv(&[cmd::ACK], "version", self.timeout)?;
        let p = &m.payload;
        if p.len() < 7 || p[0] != cmd::VERSION {
            return Err(Error::Unexpected {
                during: "version",
                got: p.clone(),
            });
        }
        Ok(Version {
            system: [p[1], p[2], p[3]],
            dsp: [p[4], p[5], p[6]],
            subtype: p.get(7).copied(),
        })
    }

    /// `CA` → `CC _ index`.
    pub fn current_preset(&mut self) -> Result<u8> {
        self.send(cmd::GET_PRESET, &[])?;
        let m = self.recv(&[cmd::PRESET_REPLY], "get preset", self.timeout)?;
        m.payload.first().copied().ok_or(Error::Unexpected {
            during: "get preset",
            got: m.payload,
        })
    }

    /// `C9 01 n` – switch the pedal to preset `n` (0-127).
    pub fn select_preset(&mut self, n: u8) -> Result<()> {
        self.send(cmd::SELECT_PRESET, &[n])?;
        self.expect_ack("select preset", self.timeout)
    }

    /// `C7 08 id16 00 00 f32` – live parameter change on the current preset.
    /// The original editor does not wait for a reply.
    pub fn set_param(&mut self, id: u16, value: f32) -> Result<()> {
        let mut p = [0u8; 8];
        p[0..2].copy_from_slice(&id.to_le_bytes());
        p[4..8].copy_from_slice(&value.to_le_bytes());
        self.send(cmd::SET_PARAM, &p)
    }

    /// Read one data segment. Bytes are returned exactly as sent by the pedal.
    pub fn read_segment(&mut self, seg: Seg, index: u16) -> Result<Vec<u8>> {
        let i = index.to_le_bytes();
        self.send(cmd::READ, &[seg as u8, i[0], i[1], 0, 0])?;
        self.recv(&[cmd::TRANSFER_START], "read start", self.timeout)?;
        let mut out = Vec::with_capacity(seg.size());
        loop {
            self.send(cmd::ACK, &[])?;
            let m = self.recv(&[cmd::DATA, cmd::TRANSFER_END], "read data", self.timeout)?;
            if m.cmd == cmd::TRANSFER_END {
                // C4 07 type idx16 words16 checksum16
                let p = &m.payload;
                if p.len() >= 7 {
                    let words = u16::from_le_bytes([p[3], p[4]]) as usize;
                    let crc = u16::from_le_bytes([p[5], p[6]]);
                    if words * 4 != out.len() || crc != checksum(&bytes_to_words(&out)) {
                        return Err(Error::Checksum {
                            words,
                            got: out.len(),
                        });
                    }
                }
                return Ok(out);
            }
            out.extend_from_slice(&m.payload);
        }
    }

    /// Write one data segment, then commit it to flash.
    pub fn write_segment(&mut self, seg: Seg, index: u16, data: &[u8]) -> Result<()> {
        assert_eq!(data.len() % 4, 0, "segment data must be whole words");
        self.send(cmd::TRANSFER_START, &[])?;
        self.expect_ack("write start", self.timeout)?;
        for c in data.chunks(CHUNK) {
            self.send(cmd::DATA, c)?;
            self.expect_ack("write data", self.timeout)?;
        }
        let words: Vec<u32> = data
            .chunks_exact(4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
            .collect();
        let (i, n, crc) = (
            index.to_le_bytes(),
            (words.len() as u16).to_le_bytes(),
            checksum(&words).to_le_bytes(),
        );
        self.send(
            cmd::TRANSFER_END,
            &[seg as u8, i[0], i[1], n[0], n[1], crc[0], crc[1]],
        )?;
        self.expect_ack("write end", self.timeout)?;
        if self.defer_commits {
            self.pending.insert(seg as u8);
            return Ok(());
        }
        self.send(cmd::COMMIT, &[seg as u8, i[0], i[1]])?;
        self.expect_ack("commit", Duration::from_secs(60))
    }

    /// Commit every segment type written while [`Device::defer_commits`] was set:
    /// `C6 03 type FF FF` (index 0xffff = all), as the original editor's "Flushing writes".
    pub fn flush(&mut self) -> Result<()> {
        while let Some(t) = self.pending.pop_first() {
            self.send(cmd::COMMIT, &[t, 0xff, 0xff])?;
            self.expect_ack("commit", Duration::from_secs(60))?;
        }
        Ok(())
    }
}

/// Little-endian bytes to 32-bit words.
pub fn bytes_to_words(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect()
}

pub fn words_to_bytes(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[cfg(feature = "hid")]
pub mod hid {
    use super::*;

    /// The open pedal, plus a lock file that keeps a second Kindling program
    /// (GUI or CLI) from talking to it at the same time: interleaved requests corrupt both.
    pub struct HidTransport(hidapi::HidDevice, #[allow(dead_code)] std::fs::File);

    /// Take the single-program lock and open the pedal.
    fn open_locked() -> Result<(hidapi::HidApi, hidapi::HidDevice, std::fs::File)> {
        let path = std::env::temp_dir().join("kindling-usb.lock");
        let lock = std::fs::File::create(&path)
            .map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        if lock.try_lock().is_err() {
            return Err(Error::Io("the pedal is in use by another Kindling program (app or command line); close it first".into()));
        }
        let api = hidapi::HidApi::new().map_err(|e| Error::Io(e.to_string()))?;
        let hint = if cfg!(target_os = "linux") {
            "is the pedal plugged in and the USB rule installed?"
        } else {
            "is the pedal plugged in and switched on?"
        };
        let dev = api
            .open(VID, PID)
            .map_err(|e| Error::Io(format!("{e} ({hint})")))?;
        Ok((api, dev, lock))
    }

    fn write_report(dev: &hidapi::HidDevice, report: &[u8; REPORT_SIZE]) -> Result<()> {
        // Leading 0 = report ID (the device uses none).
        let mut buf = [0u8; REPORT_SIZE + 1];
        buf[1..].copy_from_slice(report);
        dev.write(&buf)
            .map(|_| ())
            .map_err(|e| Error::Io(e.to_string()))
    }

    impl HidTransport {
        pub fn open() -> Result<Self> {
            let (_, dev, lock) = open_locked()?;
            Ok(HidTransport(dev, lock))
        }
    }

    impl Transport for HidTransport {
        fn write(&mut self, report: &[u8; REPORT_SIZE]) -> Result<()> {
            write_report(&self.0, report)
        }

        fn read(&mut self, timeout: Duration) -> Result<Option<[u8; REPORT_SIZE]>> {
            let mut buf = [0u8; REPORT_SIZE];
            let n = self
                .0
                .read_timeout(&mut buf, timeout.as_millis() as i32)
                .map_err(|e| Error::Io(e.to_string()))?;
            Ok((n > 0).then_some(buf))
        }
    }
}
