//! Cabinet impulse responses.
//!
//! The pedal stores a cabinet as a stereo IR: 1024 samples for the left channel
//! followed by 1024 for the right, 32-bit float, at 48 kHz (21.3 ms). This matches
//! `UserCabinetImporter.cpp` in the original editor, whose default IR is a unit
//! impulse at sample 0 and sample 1024.
//!
//! Importing converts any WAV to that shape: decode, split or duplicate channels,
//! resample to 48 kHz with a windowed-sinc filter, truncate to 1024 samples with a
//! short fade-out.

use std::f64::consts::PI;
use std::io::Read;

pub const SAMPLE_RATE: u32 = 48_000;
pub const LEN: usize = 1024;
/// Samples at the end of a truncated IR that get a raised-cosine fade-out.
const FADE: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub struct CabIr {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

#[derive(Debug, thiserror::Error)]
pub enum IrError {
    #[error("could not read WAV: {0}")]
    Wav(#[from] hound::Error),
    #[error("WAV has {0} channels; only mono or stereo IRs are supported")]
    Channels(u16),
    #[error("WAV contains no samples")]
    Empty,
    #[error("could not read AIFF: {0}")]
    Aiff(String),
}

/// What [`import_wav`] did, for showing to the user.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportReport {
    pub source_rate: u32,
    pub source_channels: u16,
    pub source_len: usize,
    pub resampled: bool,
    /// Samples dropped after resampling because the IR was longer than 1024.
    pub truncated: usize,
}

impl CabIr {
    /// Unit impulse on both channels: the pedal's "no cabinet" default.
    pub fn identity() -> Self {
        let mut l = vec![0.0; LEN];
        l[0] = 1.0;
        CabIr {
            left: l.clone(),
            right: l,
        }
    }

    /// From the 2048 words of a cabinet IR segment.
    pub fn from_words(words: &[u32]) -> Option<Self> {
        if words.len() != 2 * LEN {
            return None;
        }
        let f: Vec<f32> = words.iter().map(|&w| f32::from_bits(w)).collect();
        Some(CabIr {
            left: f[..LEN].to_vec(),
            right: f[LEN..].to_vec(),
        })
    }

    pub fn to_words(&self) -> Vec<u32> {
        self.left
            .iter()
            .chain(&self.right)
            .map(|s| s.to_bits())
            .collect()
    }
}

/// Decode a WAV or AIFF file (detected from its header) and convert it to a 48 kHz stereo IR.
pub fn import_audio(bytes: &[u8]) -> Result<(CabIr, ImportReport), IrError> {
    if bytes.len() >= 12
        && &bytes[0..4] == b"FORM"
        && (&bytes[8..12] == b"AIFF" || &bytes[8..12] == b"AIFC")
    {
        let (rate, chans) = parse_aiff(bytes).map_err(IrError::Aiff)?;
        if !(1..=2).contains(&chans.len()) {
            return Err(IrError::Channels(chans.len() as u16));
        }
        if chans[0].is_empty() {
            return Err(IrError::Empty);
        }
        return Ok(from_channels(&chans, rate));
    }
    import_wav(bytes)
}

fn from_channels(chans: &[Vec<f64>], rate: u32) -> (CabIr, ImportReport) {
    let (l, r) = (&chans[0], chans.get(1).unwrap_or(&chans[0]));
    let ((left, tl), (right, _)) = (convert(l, rate), convert(r, rate));
    (
        CabIr { left, right },
        ImportReport {
            source_rate: rate,
            source_channels: chans.len() as u16,
            source_len: l.len(),
            resampled: rate != SAMPLE_RATE,
            truncated: tl,
        },
    )
}

/// Minimal AIFF / AIFF-C reader: big-endian PCM 8–32 bit (`NONE`/`twos`), little-endian
/// PCM (`sowt`) and 32-bit float (`fl32`).
fn parse_aiff(b: &[u8]) -> Result<(u32, Vec<Vec<f64>>), String> {
    let be16 = |o: usize| u16::from_be_bytes([b[o], b[o + 1]]);
    let be32 = |o: usize| u32::from_be_bytes(b[o..o + 4].try_into().unwrap());
    let (mut fmt, mut data) = (None, None);
    let mut o = 12;
    while o + 8 <= b.len() {
        let (id, len) = (&b[o..o + 4], be32(o + 4) as usize);
        let body = o + 8;
        if body + len > b.len() {
            return Err("truncated chunk".into());
        }
        match id {
            b"COMM" => {
                let ch = be16(body) as usize;
                let bits = be16(body + 6) as usize;
                // 80-bit IEEE extended sample rate.
                let exp = (be16(body + 8) & 0x7fff) as i32 - 16383;
                let mant = u64::from_be_bytes(b[body + 10..body + 18].try_into().unwrap());
                let rate = (mant as f64 * 2f64.powi(exp - 63)).round() as u32;
                let comp = if len >= 22 {
                    &b[body + 18..body + 22]
                } else {
                    b"NONE"
                };
                fmt = Some((ch, bits, rate, comp.to_vec()));
            }
            b"SSND" => data = Some(&b[body + 8 + be32(body) as usize..body + len]),
            _ => {}
        }
        o = body + len + (len & 1);
    }
    let (ch, bits, rate, comp) = fmt.ok_or("no COMM chunk")?;
    let data = data.ok_or("no SSND chunk")?;
    if ch == 0 {
        return Err("no channels".into());
    }
    let bps = bits.div_ceil(8);
    let frames = data.len() / (bps * ch);
    let mut out = vec![Vec::with_capacity(frames); ch];
    for f in 0..frames {
        for (c, v) in out.iter_mut().enumerate() {
            let s = &data[(f * ch + c) * bps..][..bps];
            let x = match comp.as_slice() {
                b"fl32" | b"FL32" if bps == 4 => f32::from_be_bytes(s.try_into().unwrap()) as f64,
                b"NONE" | b"twos" | b"sowt" => {
                    let mut be = s.to_vec();
                    if comp == b"sowt" {
                        be.reverse();
                    }
                    let mut i: i64 = if be[0] & 0x80 != 0 { -1 } else { 0 };
                    for byte in be {
                        i = (i << 8) | byte as i64;
                    }
                    i as f64 / (1i64 << (bps * 8 - 1)) as f64
                }
                other => {
                    return Err(format!(
                        "unsupported AIFF-C compression {:?}",
                        String::from_utf8_lossy(other)
                    ));
                }
            };
            v.push(x);
        }
    }
    Ok((rate, out))
}

/// Decode a WAV file and convert it to a 48 kHz stereo 2 × 1024 IR.
pub fn import_wav<R: Read>(r: R) -> Result<(CabIr, ImportReport), IrError> {
    let mut wav = hound::WavReader::new(r)?;
    let spec = wav.spec();
    let ch = spec.channels;
    if !(1..=2).contains(&ch) {
        return Err(IrError::Channels(ch));
    }
    let samples: Vec<f64> = match spec.sample_format {
        hound::SampleFormat::Float => wav
            .samples::<f32>()
            .map(|s| s.map(f64::from))
            .collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f64;
            wav.samples::<i32>()
                .map(|s| s.map(|v| v as f64 * scale))
                .collect::<Result<_, _>>()?
        }
    };
    if samples.is_empty() {
        return Err(IrError::Empty);
    }
    let chans: Vec<Vec<f64>> = (0..ch as usize)
        .map(|c| {
            samples
                .iter()
                .skip(c)
                .step_by(ch as usize)
                .copied()
                .collect()
        })
        .collect();
    Ok(from_channels(&chans, spec.sample_rate))
}

/// Resample one channel to 48 kHz and fit it to [`LEN`] samples.
/// Returns the samples and how many were cut off.
pub fn convert(x: &[f64], rate: u32) -> (Vec<f32>, usize) {
    let y = if rate == SAMPLE_RATE {
        x.to_vec()
    } else {
        resample(x, rate, SAMPLE_RATE)
    };
    let cut = y.len().saturating_sub(LEN);
    let mut out: Vec<f32> = y.iter().take(LEN).map(|&v| v as f32).collect();
    if cut > 0 {
        for i in 0..FADE {
            let g = 0.5 * (1.0 + (PI * (i + 1) as f64 / FADE as f64).cos());
            out[LEN - FADE + i] *= g as f32;
        }
    }
    out.resize(LEN, 0.0);
    (out, cut)
}

/// Band-limited resampling with a Blackman-windowed sinc.
/// When downsampling the cutoff drops to the new Nyquist, so there is no aliasing.
/// Gain is kept so an IR's level does not change with its sample rate.
pub fn resample(x: &[f64], from: u32, to: u32) -> Vec<f64> {
    const ZEROS: f64 = 32.0; // sinc zero crossings each side
    let ratio = to as f64 / from as f64;
    let fc = ratio.min(1.0) * 0.97; // cutoff, relative to input Nyquist
    let half = ZEROS / fc;
    let n_out = (x.len() as f64 * ratio).ceil() as usize;
    (0..n_out)
        .map(|i| {
            let t = i as f64 / ratio; // position in input samples
            let lo = ((t - half).ceil().max(0.0)) as usize;
            let hi = ((t + half).floor() as usize).min(x.len() - 1);
            let mut acc = 0.0;
            for (k, &xk) in x.iter().enumerate().take(hi + 1).skip(lo) {
                let d = t - k as f64;
                let w = 0.42 + 0.5 * (PI * d / half).cos() + 0.08 * (2.0 * PI * d / half).cos();
                acc += xk * fc * sinc(fc * d) * w;
            }
            // An impulse response is a sum, not a level: rescale so the DC gain
            // (sum of taps) is the same at the new rate.
            acc / ratio
        })
        .collect()
}

/// Magnitude response of one IR channel at `points` log-spaced frequencies, 20 Hz–20 kHz.
/// Returns `(hz, dB)`; 0 dB = unity gain.
pub fn response_db(ir: &[f32], points: usize) -> Vec<(f32, f32)> {
    (0..points)
        .map(|k| {
            let f = 20.0 * 1000f64.powf(k as f64 / (points - 1).max(1) as f64);
            let w = 2.0 * PI * f / SAMPLE_RATE as f64;
            let (mut re, mut im) = (0.0, 0.0);
            for (n, &v) in ir.iter().enumerate() {
                let a = w * n as f64;
                re += v as f64 * a.cos();
                im -= v as f64 * a.sin();
            }
            (f as f32, (20.0 * re.hypot(im).max(1e-9).log10()) as f32)
        })
        .collect()
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(rate: u32, channels: u16, frames: &[Vec<f32>]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::new(&mut buf, spec).unwrap();
        for f in frames {
            for &s in f {
                w.write_sample(s).unwrap();
            }
        }
        w.finalize().unwrap();
        buf.into_inner()
    }

    fn sine(rate: u32, hz: f64, n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| (2.0 * PI * hz * i as f64 / rate as f64).sin())
            .collect()
    }

    /// Frequency of a sine by counting upward zero crossings.
    fn freq(x: &[f64], rate: u32) -> f64 {
        let ups: Vec<usize> = (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .collect();
        (ups.len() - 1) as f64 * rate as f64 / (ups[ups.len() - 1] - ups[0]) as f64
    }

    #[test]
    fn resampling_keeps_pitch() {
        for from in [44_100, 88_200, 96_000, 192_000, 22_050] {
            let y = resample(&sine(from, 1000.0, from as usize / 10), from, 48_000);
            assert_eq!(y.len(), 4800);
            let f = freq(&y[200..4600], 48_000);
            assert!((f - 1000.0).abs() < 1.0, "{from}: {f}");
        }
    }

    #[test]
    fn downsampling_removes_content_above_new_nyquist() {
        // 30 kHz at 96k cannot exist at 48k and must be filtered out.
        let y = resample(&sine(96_000, 30_000.0, 9600), 96_000, 48_000);
        let rms = (y[300..4500].iter().map(|v| v * v).sum::<f64>() / 4200.0).sqrt();
        assert!(rms < 0.01, "alias rms {rms}");
    }

    #[test]
    fn impulse_keeps_dc_gain() {
        let mut x = vec![0.0; 2000];
        x[100] = 1.0;
        let y = resample(&x, 44_100, 48_000);
        assert!((y.iter().sum::<f64>() - 1.0).abs() < 0.01);
    }

    #[test]
    fn mono_44k_wav_becomes_stereo_48k_1024() {
        let n = 2000;
        let frames: Vec<Vec<f32>> = (0..n)
            .map(|i| vec![if i == 0 { 1.0 } else { 0.0 }])
            .collect();
        let (ir, rep) = import_wav(&wav(44_100, 1, &frames)[..]).unwrap();
        assert_eq!((ir.left.len(), ir.right.len()), (LEN, LEN));
        assert_eq!(ir.left, ir.right);
        assert!(rep.resampled);
        assert_eq!(
            rep.truncated,
            (2000.0f64 * 48_000.0 / 44_100.0).ceil() as usize - LEN
        );
        assert_eq!(*ir.left.last().unwrap(), 0.0, "tail faded to zero");
    }

    #[test]
    fn stereo_48k_wav_is_copied_unchanged() {
        let frames: Vec<Vec<f32>> = (0..LEN)
            .map(|i| vec![i as f32 / 4096.0, -(i as f32) / 4096.0])
            .collect();
        let (ir, rep) = import_wav(&wav(48_000, 2, &frames)[..]).unwrap();
        assert!(!rep.resampled && rep.truncated == 0);
        assert_eq!(ir.left[10], 10.0 / 4096.0);
        assert_eq!(ir.right[10], -10.0 / 4096.0);
    }

    /// 16-bit big-endian AIFF, 44.1 kHz.
    fn aiff(rate_ext: [u8; 10], ch: u16, samples: &[i16]) -> Vec<u8> {
        let mut comm = Vec::new();
        comm.extend(ch.to_be_bytes());
        comm.extend(((samples.len() / ch as usize) as u32).to_be_bytes());
        comm.extend(16u16.to_be_bytes());
        comm.extend(rate_ext);
        let mut ssnd = vec![0u8; 8];
        for s in samples {
            ssnd.extend(s.to_be_bytes());
        }
        let mut body = b"AIFF".to_vec();
        for (id, c) in [(b"COMM", &comm), (b"SSND", &ssnd)] {
            body.extend(id);
            body.extend((c.len() as u32).to_be_bytes());
            body.extend(c);
        }
        let mut f = b"FORM".to_vec();
        f.extend((body.len() as u32).to_be_bytes());
        f.extend(body);
        f
    }

    #[test]
    fn aiff_44k_is_read_and_resampled() {
        // 44100 as 80-bit extended: exponent 0x400E, mantissa 0xAC44 << 48.
        let rate = [0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0];
        let mut s = vec![0i16; 2000];
        s[0] = 16384;
        let (ir, rep) = import_audio(&aiff(rate, 1, &s)).unwrap();
        assert_eq!(
            (rep.source_rate, rep.source_channels, rep.resampled),
            (44_100, 1, true)
        );
        // Impulse of 0.5 at sample 0: the filter's pre-ringing before t=0 is cut, so ~5% of DC is lost.
        assert!((ir.left.iter().map(|&v| v as f64).sum::<f64>() - 0.5).abs() < 0.04);
    }

    #[test]
    fn rejects_surround() {
        let frames = vec![vec![0.0f32; 6]; 10];
        assert!(matches!(
            import_wav(&wav(48_000, 6, &frames)[..]),
            Err(IrError::Channels(6))
        ));
    }

    #[test]
    fn unit_impulse_is_flat_zero_db() {
        let r = response_db(&CabIr::identity().left, 16);
        assert!(r.iter().all(|&(_, db)| db.abs() < 0.01));
        assert!((r[0].0 - 20.0).abs() < 0.01 && (r[15].0 - 20_000.0).abs() < 1.0);
    }

    #[test]
    fn words_round_trip() {
        let ir = CabIr::identity();
        let w = ir.to_words();
        assert_eq!((w[0], w[LEN]), (0x3f80_0000, 0x3f80_0000));
        assert_eq!(CabIr::from_words(&w).unwrap(), ir);
    }
}
