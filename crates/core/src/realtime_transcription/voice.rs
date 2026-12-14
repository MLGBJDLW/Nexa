//! Best-effort acoustic grouping when a live provider has no speaker labels.
//! Scope is one recording. Only the unprocessed part of a 40 ms PCM frame,
//! recent voiced features and running centroids live in RAM.

use std::collections::VecDeque;

const FRAME_MS: u64 = 40;
const HISTORY_MS: u64 = 120_000;
const SAMPLES: usize = 320; // 40 ms at 8 kHz
const ORDER: usize = 16;
// Bound the work per final even for pathological inputs. Never recycle a
// centroid's label: the user may already have named that person.
const MAX_CENTERS: usize = 64;

#[derive(Default)]
pub(crate) struct VoiceTracker {
    cursor: u64,
    sample_rate: u32,
    pending: Vec<u8>,
    frames: VecDeque<(u64, Voice)>,
    centers: Vec<Voice>,
    // Non-overlapping intervals, each backed by at least six voiced frames.
    labeled: VecDeque<(u64, u64, usize)>,
}

#[derive(Clone, Copy, Default)]
struct Voice {
    pitch: f32,
    spectrum: [f32; ORDER],
}

impl VoiceTracker {
    /// Absolute PCM offsets make the analysis invariant to packet boundaries
    /// and socket replays. Never mix samples across a gap in the stream.
    pub(crate) fn push(&mut self, start_bytes: u64, pcm: &[u8], sample_rate: u32) {
        if !matches!(sample_rate, 16_000 | 24_000)
            || (self.sample_rate != 0 && self.sample_rate != sample_rate)
        {
            return;
        }
        self.sample_rate = sample_rate;
        if start_bytes > self.cursor {
            self.pending.clear();
            self.cursor = start_bytes;
        }
        let skip = self.cursor - start_bytes;
        if skip >= pcm.len() as u64 {
            return;
        }
        let mut bytes = &pcm[skip as usize..];
        let bytes_per_ms = u64::from(sample_rate) / 500;
        let frame_bytes = (FRAME_MS * bytes_per_ms) as usize;
        while !bytes.is_empty() {
            let n = bytes.len().min(frame_bytes - self.pending.len());
            self.pending.extend_from_slice(&bytes[..n]);
            self.cursor += n as u64;
            bytes = &bytes[n..];
            if self.pending.len() == frame_bytes {
                let at = self.cursor / bytes_per_ms - FRAME_MS / 2;
                while self
                    .frames
                    .front()
                    .is_some_and(|(t, _)| *t + HISTORY_MS <= at)
                {
                    self.frames.pop_front();
                }
                while self
                    .labeled
                    .front()
                    .is_some_and(|(_, end, _)| *end <= at.saturating_sub(HISTORY_MS))
                {
                    self.labeled.pop_front();
                }
                if let Some(voice) = Voice::analyze(&self.pending) {
                    self.frames.push_back((at, voice));
                }
                self.pending.clear();
            }
        }
    }

    /// Use finalized ASR intervals on the PCM clock, before adding pauses.
    /// A short reply can match an existing speaker but cannot create one.
    pub(crate) fn speaker(&mut self, start_ms: u64, end_ms: u64) -> Option<String> {
        if start_ms >= end_ms {
            return None;
        }
        if let Some((_, _, index)) = self
            .labeled
            .iter()
            .rev()
            .find(|(a, b, _)| *a == start_ms && *b == end_ms)
        {
            return Some(format!("local-{}", index + 1));
        }
        let start = self.frames.partition_point(|(t, _)| *t < start_ms);
        let end = self.frames.partition_point(|(t, _)| *t < end_ms);
        let count = end - start;
        if count < 6 {
            return None;
        }
        let mut pitches = Vec::with_capacity(count);
        let mut candidate = Voice::default();
        for (_, frame) in self.frames.range(start..end) {
            pitches.push(frame.pitch);
            for (sum, value) in candidate.spectrum.iter_mut().zip(frame.spectrum) {
                *sum += value;
            }
        }
        for value in &mut candidate.spectrum {
            *value /= count as f32;
        }
        pitches.sort_unstable_by(f32::total_cmp);
        // Avoid learning steady hum, or two separated pitch populations in
        // one unsplit sentence. Work in octaves to compare high and low voices.
        let low = pitches[count / 4];
        let middle = &pitches[count / 4..=count * 3 / 4];
        if pitches[count * 3 / 4] - low < 0.01 || middle.windows(2).any(|p| p[1] - p[0] > 0.45) {
            return None;
        }
        // Prefer the lower register to reduce the effect of emphasis and
        // occasional octave errors, without relying on the lowest outlier.
        candidate.pitch = 0.75 * low + 0.25 * pitches[count / 2];

        let mut best = f32::INFINITY;
        let mut second = f32::INFINITY;
        let mut index = 0;
        for (i, center) in self.centers.iter().enumerate() {
            let distance = center.distance(&candidate);
            if distance < best {
                second = best;
                best = distance;
                index = i;
            } else {
                second = second.min(distance);
            }
        }
        let fresh = self
            .labeled
            .back()
            .is_none_or(|(_, end, _)| start_ms >= *end);
        let learn = count >= 14 && fresh;
        // Short estimates vary more. Require more evidence to split off a
        // new voice; only high-confidence matches adjust existing centroids.
        let split = 1.0 + 25.0 / count.max(14) as f32;
        if best > split {
            if !learn || self.centers.len() >= MAX_CENTERS {
                return None;
            }
            index = self.centers.len();
            self.centers.push(candidate);
        } else if best > 0.8 * second || (!learn && best > 1.2) {
            return None;
        } else if learn && best < 1.2 {
            let center = &mut self.centers[index];
            center.pitch += (candidate.pitch - center.pitch) * 0.2;
            for (value, sample) in center.spectrum.iter_mut().zip(candidate.spectrum) {
                *value += (sample - *value) * 0.2;
            }
        }
        if fresh {
            self.labeled.push_back((start_ms, end_ms, index));
        }
        Some(format!("local-{}", index + 1))
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Voice {
    fn distance(&self, other: &Self) -> f32 {
        let timbre: f32 = self
            .spectrum
            .iter()
            .zip(other.spectrum)
            .enumerate()
            .map(|(i, (a, b))| (a - b).powi(2) * (i + 1) as f32)
            .sum();
        ((self.pitch - other.pitch) / 0.55).powi(2) + timbre
    }

    fn analyze(pcm: &[u8]) -> Option<Self> {
        let mut samples = [0.0; SAMPLES];
        let step = pcm.len() / SAMPLES;
        for (value, group) in samples.iter_mut().zip(pcm.chunks_exact(step)) {
            let (words, _) = group.as_chunks::<2>();
            *value = words
                .iter()
                .map(|bytes| i16::from_le_bytes(*bytes) as f32)
                .sum::<f32>()
                / words.len() as f32;
        }
        let mean = samples.iter().sum::<f32>() / SAMPLES as f32;
        for value in &mut samples {
            *value -= mean;
        }
        if dot(&samples, &samples) < SAMPLES as f32 * 80.0 * 80.0 {
            return None;
        }
        // Normalized cross-correlation over 67–400 Hz. A small bias towards
        // shorter periods avoids picking a multiple of the fundamental.
        let reference = &samples[..200];
        let power = dot(reference, reference);
        let mut score = 0.50;
        let mut period = 0;
        for lag in 20..=120 {
            let shifted = &samples[lag..lag + 200];
            let corr = dot(reference, shifted) / (power * dot(shifted, shifted) + 1.).sqrt();
            let adjusted = corr - lag as f32 * 0.001;
            if adjusted > score {
                score = adjusted;
                period = lag;
            }
        }
        if period == 0 {
            return None;
        }
        Some(Self {
            pitch: (8000. / period as f32).log2(),
            spectrum: cepstrum(samples),
        })
    }
}

// Pre-emphasis, Levinson-Durbin linear prediction and LP cepstrum. The
// coefficients describe the vocal tract envelope independently of gain.
fn cepstrum(mut samples: [f32; SAMPLES]) -> [f32; ORDER] {
    for i in (1..SAMPLES).rev() {
        samples[i] -= 0.97 * samples[i - 1];
    }
    samples[0] = 0.;
    let r: [f32; ORDER + 1] = std::array::from_fn(|lag| dot(&samples, &samples[lag..]));
    let mut error = r[0] * 1.001 + 1.;
    let mut lpc = [0.; ORDER + 1];
    for n in 1..=ORDER {
        let sum: f32 = (1..n).map(|k| lpc[k] * r[n - k]).sum();
        let reflection = ((r[n] - sum) / error).clamp(-0.999, 0.999);
        let previous = lpc;
        for i in 1..n {
            lpc[i] -= reflection * previous[n - i];
        }
        lpc[n] = reflection;
        error *= 1. - reflection * reflection;
    }
    let mut c = [0.; ORDER];
    for n in 1..=ORDER {
        let sum: f32 = (1..n).map(|k| k as f32 * c[k - 1] * lpc[n - k]).sum();
        c[n - 1] = lpc[n] + sum / n as f32;
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vowel(rate: u32, hz: f32, gain: f32, harmonics: &[f32]) -> Vec<u8> {
        let mut phase = 0.0;
        (0..rate)
            .flat_map(|n| {
                let t = n as f32 / rate as f32;
                let vibrato = 1.0 + 0.055 * (12.0 * t).sin();
                phase += std::f32::consts::TAU * hz * vibrato / rate as f32;
                let sample: f32 = harmonics
                    .iter()
                    .enumerate()
                    .map(|(i, weight)| weight * ((i + 1) as f32 * phase).sin())
                    .sum();
                ((sample * gain) as i16).to_le_bytes()
            })
            .collect()
    }

    #[test]
    fn delayed_finals_match_their_pcm_and_replay_does_not_duplicate_a_voice() {
        let spectrum = &[1., 0.4, 0.2];
        for rate in [16_000, 24_000] {
            let pcm = [
                vowel(rate, 110., 9_000., spectrum),
                vowel(rate, 210., 5_000., spectrum),
                vowel(rate, 116., 1_500., spectrum),
                // Same pitch as the first speaker but different timbre.
                vowel(rate, 110., 8_000., &[0.2, 0.1, 0.8, 0.4]),
            ]
            .concat();
            let mut tracker = VoiceTracker::default();
            for (i, packet) in pcm.chunks(514).enumerate() {
                tracker.push((i * 514) as u64, packet, rate);
            }
            tracker.push(0, &pcm, rate);
            assert_eq!(tracker.frames.len(), 100);
            assert_eq!(tracker.speaker(0, 1_000).as_deref(), Some("local-1"));
            assert_eq!(tracker.speaker(1_000, 2_000).as_deref(), Some("local-2"));
            assert_eq!(tracker.speaker(2_000, 3_000).as_deref(), Some("local-1"));
            assert_eq!(tracker.speaker(3_000, 4_000).as_deref(), Some("local-3"));
            let pitch = tracker.centers[0].pitch;
            assert_eq!(tracker.speaker(0, 1_000).as_deref(), Some("local-1"));
            assert_eq!(tracker.centers[0].pitch, pitch);
            assert_eq!(tracker.labeled.len(), 4);
            assert_eq!(tracker.speaker(0, 2_000), None);
            tracker.push((HISTORY_MS + 4_000) * u64::from(rate) / 500, &pcm, rate);
            assert_eq!(tracker.frames.len(), 100);
            assert_eq!(tracker.speaker(0, 1_000), None);
            assert_eq!(
                tracker
                    .speaker(HISTORY_MS + 5_000, HISTORY_MS + 6_000)
                    .as_deref(),
                Some("local-2")
            );
        }
    }

    #[test]
    fn silence_noise_and_brief_sounds_do_not_enroll_speakers() {
        let mut tracker = VoiceTracker::default();
        let mut seed = 1_u32;
        let noise: Vec<u8> = (0..32_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        tracker.push(0, &[0; 32_000], 16_000);
        tracker.push(32_000, &noise, 16_000);
        tracker.push(64_000, &vowel(16_000, 170., 9_000., &[1., 0.4]), 16_000);
        assert_eq!(tracker.speaker(0, 2_000), None);
        assert_eq!(tracker.speaker(2_000, 2_400), None);
        assert!(tracker.centers.is_empty());
    }
}
