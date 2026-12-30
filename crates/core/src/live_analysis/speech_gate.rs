//! Local, streaming speech onset for Nexa Mode. A positive decision permits
//! transcription only. It cannot supply words or authorize an action.
use std::f32::consts::TAU;

#[cfg(all(test, windows))]
mod synthetic;

// Both negotiated PCM rates divide exactly to 8 kHz. Inspect overlapping
// 20 ms windows every 10 ms, independent of microphone packet boundaries.
const HOP: usize = 80;
const N: usize = HOP * 2;
// PCM16 RMS, used only to select the fast onset path. Below this level
// changing harmonic structure can establish speech at much lower volume.
const STRONG: f32 = 1300.;

#[derive(Default)]
pub(super) struct Detector {
    samples: Vec<f32>,
    sum: i32,
    count: u32,
    noise: f32,
    score: u8,
    peak: f32,
    strong_windows: u8,
    reference: Option<[f32; HOP]>,
    windows: u8,
    changing: bool,
}

impl Detector {
    /// None between frame boundaries. A clear vowel can pass in 40 ms.
    /// Quiet or narrow-band speech must vary across at least four windows.
    pub(super) fn push(&mut self, sample: i16, rate: u32, open: bool) -> Option<bool> {
        self.sum += i32::from(sample);
        self.count += 1;
        if self.count < rate / 8_000 {
            return None;
        }
        self.samples.push(self.sum as f32 / self.count as f32);
        self.sum = 0;
        self.count = 0;
        if self.samples.len() < N {
            return None;
        }
        let mean = self.samples.iter().sum::<f32>() / N as f32;
        let mut x = [0.; N];
        let mut power = 0.;
        let mut tail = 0.;
        let mut tail_sum = 0.;
        for (index, &v) in self.samples.iter().enumerate() {
            x[index] = v - mean;
            let sq = x[index] * x[index];
            power += sq;
            if index >= HOP {
                tail += sq;
                tail_sum += x[index];
            }
        }
        self.samples.copy_within(HOP.., 0);
        self.samples.truncate(HOP);
        let rms = (power / N as f32).sqrt();
        // The previous half can have a non-zero mean while the tail is
        // completely silent. Measure the tail relative to its own mean.
        let recent = (tail / HOP as f32 - (tail_sum / HOP as f32).powi(2))
            .max(0.)
            .sqrt();
        let threshold = (self.noise * 2.3).clamp(92., 680.) * if open { 0.72 } else { 1. };
        // A knock followed by ringing is loud but quickly decays. Never
        // bank that onset across silence or another, quieter sound.
        let mut profile = [0.; HOP];
        let evidence =
            if rms >= threshold && recent >= threshold && (open || recent >= self.peak * 0.40) {
                speech_score(&x, open, &mut profile)
            } else {
                None
            };
        let Some((score, period)) = evidence else {
            if !open && rms < threshold {
                self.noise += 0.09 * (rms - self.noise);
            }
            self.reset_evidence();
            return Some(false);
        };
        // A loud motor can pass the pitch check. Reserve the short (40 ms)
        // path for signals with some energy above the first four harmonics.
        // Allow two bins for leakage around the estimated fourth harmonic.
        // Narrower signals can still qualify by changing over time.
        let upper = (4 * N).div_ceil(period) + 2;
        let strong = recent >= STRONG && profile[upper..].iter().sum::<f32>() >= 0.003;
        if open && strong {
            self.reset_evidence();
            return Some(true);
        }
        if strong && self.strong_windows == 0 && self.windows >= 2 {
            // A steady motor must not preload a later single knock.
            self.reset_evidence();
        }
        // A single mixed window (for example when the phase of a motor
        // changes) cannot prime the fast onset for a steady tone.
        self.strong_windows = if strong {
            self.strong_windows.saturating_add(1)
        } else {
            0
        };
        self.peak = self.peak.max(recent);
        self.windows = self.windows.saturating_add(1);
        self.score = self.score.saturating_add(score);
        // Low fan or motor harmonics can pass both a pitch and a multiple-
        // peak check indefinitely. Compare the relative spectrum against
        // the second window, both at onset and in the tail. Otherwise a
        // fan starts counting as speech as soon as the user speaks once
        // and can prevent the transcriber ever receiving a phrase end.
        if self.windows == 2 {
            self.reference = Some(profile);
        }
        if self.strong_windows < 2 {
            // The bins below 500 Hz fluctuate with the frame's position
            // in the motor's cycle. Require changes in its upper harmonics
            // twice, so the trailing edge of a steady sound cannot trigger.
            let change = self.reference.as_ref().is_some_and(|first| {
                first
                    .iter()
                    .zip(profile)
                    .skip(10)
                    .map(|(a, b)| (a - b).abs())
                    .sum::<f32>()
                    >= 0.028
            });
            let repeated = std::mem::replace(&mut self.changing, change) && change;
            if self.windows < 4 || !repeated {
                return Some(false);
            }
        }
        if self.score < 5 {
            return Some(false);
        }
        self.reset_evidence();
        Some(true)
    }

    fn reset_evidence(&mut self) {
        self.strong_windows = 0;
        self.peak = 0.;
        self.score = 0;
        self.windows = 0;
        self.reference = None;
        self.changing = false;
    }
}

// Require a repeating low-frequency excitation and multiple frequency
// components. Autocorrelation alone accepts bells at a multiple of their
// period. Level alone also accepts fan noise, clicks and constant DC.
fn speech_score(x: &[f32; N], open: bool, profile: &mut [f32; HOP]) -> Option<(u8, usize)> {
    // Low-frequency rumble can create a spurious pitch. At onset require
    // the same period in a pre-emphasized copy, without filtering ASR audio.
    let difference: [f32; N - 1] = std::array::from_fn(|i| x[i + 1] - 0.86 * x[i]);
    let minimum = if open { 0.30 } else { 0.42 };
    let mut periodicity = 0.0_f32;
    let mut period = 0;
    for lag in 18..=104 {
        let correlation = |samples: &[f32]| {
            let (mut cross, mut energy) = (0., 0.);
            for (&a, &b) in samples.iter().zip(&samples[lag..]) {
                cross += a * b;
                energy += a * a + b * b;
            }
            2. * cross / energy.max(1.)
        };
        let score = correlation(x);
        if score >= minimum && score > periodicity && (open || correlation(&difference) >= 0.39) {
            periodicity = score;
            period = lag;
            if open || score >= 0.60 {
                break;
            }
        }
    }
    if periodicity < minimum {
        return None;
    }
    // Hann-windowed Goertzel powers at 50 Hz spacing. A single tone falls
    // mostly in three neighboring bins even between bin centers.
    static HANN: std::sync::LazyLock<[f32; N]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos())
    });
    static COEFF: std::sync::LazyLock<[f32; HOP]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| 2. * (TAU * i as f32 / N as f32).cos())
    });
    let signal: [f32; N] = std::array::from_fn(|i| x[i] * HANN[i]);
    let mut bins = [0.; HOP];
    for (k, &c) in COEFF.iter().enumerate().skip(1) {
        let (mut a, mut b) = (0., 0.);
        for v in &signal {
            (a, b) = (v + c * a - b, a);
        }
        bins[k] = (a * a + b * b - c * a * b).max(0.);
    }
    let total = bins.iter().sum::<f32>();
    let low = bins[2..=9].iter().sum::<f32>();
    let mid = bins[6..=66].iter().sum::<f32>();
    let peak = |skip: Option<usize>| {
        bins.windows(3)
            .enumerate()
            .filter(|(i, _)| skip.is_none_or(|j| i.abs_diff(j) >= 3))
            .map(|(i, b)| (i, b[0] + b[1] + b[2]))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
    };
    let (center, tone) = peak(None);
    let (_, second) = peak(Some(center));
    // A two-note chime can pass a pitch check too. Require energy outside
    // that pair, and a distinct second spectral peak above diffuse noise.
    if tone >= total * 0.93
        || tone + second >= total * 0.974
        || second < (total - tone) * 0.18
        || low < total * 0.015
        || mid < total * 0.045
    {
        return None;
    }
    if total > 0. {
        for (out, energy) in profile.iter_mut().zip(bins) {
            *out = energy / total;
        }
    }
    let weight = if periodicity >= 0.60 && low >= total * 0.05 {
        2
    } else {
        1
    };
    Some((weight, period))
}

#[cfg(test)]
pub(super) fn voice(rate: u32, ms: usize) -> Vec<u8> {
    // A synthetic voiced syllable with moving pitch, harmonics and formants.
    pcm(rate, ms, |t| {
        let p = TAU * (176. * t + 0.35 * (TAU * 2. * t).sin());
        1700. * (p.sin() + 0.57 * (2. * p).sin() + 0.65 * (4. * p).sin() + 0.20 * (9. * p).sin())
    })
}

#[cfg(test)]
pub(super) fn motor(rate: u32, ms: usize, frequency: f32) -> Vec<u8> {
    pcm(rate, ms, |t| {
        let p = TAU * frequency * t;
        180. * (p.sin() + 0.53 * (2. * p).sin() + 0.54 * (3. * p).sin() + 0.23 * (4. * p).sin())
    })
}

#[cfg(test)]
pub(super) fn pcm(rate: u32, ms: usize, mut value: impl FnMut(f32) -> f32) -> Vec<u8> {
    (0..rate as usize * ms / 1000)
        .flat_map(|i| (value(i as f32 / rate as f32) as i16).to_le_bytes())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::voice_input::contains_speech;
    use super::*;

    #[test]
    fn rejects_impulses_bells_steady_hum_and_broadband_noise() {
        for rate in [16_000, 24_000] {
            for freq in [60., 175., 440., 523.25, 882., 1760., 3520.] {
                let tone = pcm(rate, 750, |t| 8000. * (TAU * freq * t).sin());
                assert!(!contains_speech(&tone, rate), "{rate} Hz, tone {freq}");
            }
            assert!(!contains_speech(&vec![8; 6400], rate));
            let clink = pcm(rate, 800, |t| {
                let t = t % 0.16;
                12000.
                    * (-t * 21.).exp()
                    * ((TAU * 1197. * t).sin() + 0.65 * (TAU * 2309. * t).sin())
            });
            assert!(!contains_speech(&clink, rate));
            let ding = pcm(rate, 650, |t| {
                6500. * (-t * 6.).exp() * ((TAU * 329. * t).sin() + (TAU * 659. * t).sin())
            });
            assert!(!contains_speech(&ding, rate));
            let mut seed = 13_u32;
            let noise = pcm(rate, 2200, |t| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let fan = (seed as i32 as f32 / i32::MAX as f32) * 1350.;
                let impulse = if t % 0.085 < 0.002 { 19500. } else { 0. };
                fan + impulse
            });
            assert!(!contains_speech(&noise, rate));
            let mut rumble = 0.;
            let low_noise = pcm(rate, 1200, |_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                rumble = 0.985 * rumble + 1200. * (seed as i32 as f32 / i32::MAX as f32);
                rumble
            });
            assert!(!contains_speech(&low_noise, rate));
        }
    }

    #[test]
    fn speech_gate_rejects_low_level_motor_harmonics_without_masking_a_short_word() {
        for rate in [16_000, 24_000] {
            for hz in [110., 125., 165., 180., 200., 220., 330., 400.] {
                let mut stream = motor(rate, 325, hz);
                stream.extend(vec![0; rate as usize / 4]);
                assert!(!contains_speech(&stream, rate), "motor {rate}/{hz}");
                stream.extend(voice(rate, 50));
                assert!(contains_speech(&stream, rate), "short stop {rate}/{hz}");
            }
            let mut soft = voice(rate, 90);
            for pair in soft.chunks_exact_mut(2) {
                pair.copy_from_slice(&(i16::from_le_bytes([pair[0], pair[1]]) / 7).to_le_bytes());
            }
            assert!(contains_speech(&soft, rate));
        }
    }

    #[test]
    fn speech_gate_steady_harmonics_neither_open_nor_prolong_a_phrase() {
        for rate in [16_000, 24_000] {
            for hz in [110., 125., 165., 200., 330., 400., 425.] {
                for level in [180., 600., 1000., 1200., 1600., 4500.] {
                    let mut seed = 9u32;
                    let hum = pcm(rate, 920, |t| {
                        let p = TAU * hz * t;
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        level
                            * (p.sin()
                                + 0.53 * (2. * p).sin()
                                + 0.54 * (3. * p).sin()
                                + 0.23 * (4. * p).sin()
                                + 0.04 * (seed as i32 as f32 / i32::MAX as f32))
                    });
                    for open in [false, true] {
                        let mut gate = Detector::default();
                        assert!(
                            !hum.as_chunks::<2>().0.iter().any(|w| gate.push(
                                i16::from_le_bytes(*w),
                                rate,
                                open
                            ) == Some(true)),
                            "rate={rate}, hz={hz}, level={level}, open={open}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn speech_gate_a_single_motor_phase_jump_cannot_reopen_the_microphone() {
        for rate in [16_000, 24_000] {
            for hz in [110., 165., 220., 400.] {
                let mut gate = Detector::default();
                let block = pcm(rate, 540, |t| {
                    let p = TAU * hz * t;
                    4500.
                        * (p.sin()
                            + 0.53 * (2. * p).sin()
                            + 0.54 * (3. * p).sin()
                            + 0.23 * (4. * p).sin())
                });
                for part in [&block, &block] {
                    // The second block restarts at phase zero. Only one
                    // analysis window overlaps the discontinuity.
                    for word in part.as_chunks::<2>().0 {
                        assert_ne!(
                            gate.push(i16::from_le_bytes(*word), rate, false),
                            Some(true),
                            "{rate} / {hz}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn brief_speech_and_speech_over_a_chime_pass_without_a_long_hold() {
        for rate in [16_000, 24_000] {
            assert!(contains_speech(&voice(rate, 40), rate));
            let mut mixed = voice(rate, 90);
            for (i, pair) in mixed.chunks_exact_mut(2).enumerate() {
                let tone = (TAU * 1318. * i as f32 / rate as f32).sin() * 950.;
                let speech = i16::from_le_bytes([pair[0], pair[1]]);
                pair.copy_from_slice(&(speech + tone as i16).to_le_bytes());
            }
            assert!(contains_speech(&mixed, rate));
        }
    }
}
