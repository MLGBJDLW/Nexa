//! Opt-in speech-onset measurements with no real recording, speaker
//! playback or recognition service. All source WAV files are temporary.
use super::{Detector, TAU};
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

fn wave(bytes: &[u8]) -> Vec<f32> {
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    let mut chunks = &bytes[12..];
    while chunks.len() >= 8 {
        let n = u32::from_le_bytes(chunks[4..8].try_into().unwrap()) as usize;
        if &chunks[..4] == b"data" {
            return chunks[8..8 + n]
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]) as f32)
                .collect();
        }
        chunks = &chunks[8 + n + n % 2..];
    }
    panic!("WAV data was missing");
}

#[test]
#[ignore = "Windows .NET speech voices zh-CN and en-US. No audio capture or cloud model."]
fn speech_gate_synthetic_stop_and_correction_matrix() {
    let folder = tempfile::tempdir().unwrap();
    let status = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("synthetic_phrases.ps1"),
        ])
        .creation_flags(0x08000000)
        .env("NEXA_SPEECH_FIXTURE", folder.path())
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let mut stats = Vec::new();
    let mut early = 0;
    let mut total = 0;
    for rate in [16_000usize, 24_000] {
        for id in 0..25 {
            let samples =
                wave(&std::fs::read(folder.path().join(format!("{rate}-{id}.wav"))).unwrap());
            let peak = samples.iter().fold(1.0f32, |peak, v| peak.max(v.abs()));
            let onset = samples.iter().position(|v| v.abs() > 0.025 * peak).unwrap();
            for level in [12_000., 3400., 1800.] {
                for condition in ["clean", "fan", "motor", "typing", "bell"] {
                    let mut gate = Detector::default();
                    let mut seed = 1_230_456_u32;
                    let mut elapsed = None;
                    let mut false_alarm = false;
                    total += 1;
                    for i in 0..(samples.len() + rate * 5 / 4) {
                        let t = i as f32 / rate as f32;
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        let white = seed as i32 as f32 / i32::MAX as f32;
                        let noise = match condition {
                            "fan" => 150. * white + 85. * (TAU * 127. * t).sin(),
                            "motor" => {
                                let p = TAU * 165. * t;
                                180. * (p.sin()
                                    + 0.53 * (2. * p).sin()
                                    + 0.54 * (3. * p).sin()
                                    + 0.23 * (4. * p).sin())
                            }
                            "typing" => white * 4800. * (-310. * (t % 0.11)).exp(),
                            "bell" => {
                                1200.
                                    * (-7. * (t % 0.78)).exp()
                                    * ((TAU * 660. * t).sin() + (TAU * 989. * t).sin())
                            }
                            _ => 0.,
                        };
                        let speech = if i >= rate {
                            samples.get(i - rate).copied().unwrap_or_default() * level / peak
                        } else {
                            0.
                        };
                        if gate.push((speech + noise) as i16, rate as u32, false) == Some(true) {
                            if i < rate {
                                false_alarm = true;
                            } else {
                                elapsed = Some(i.saturating_sub(rate + onset) * 1000 / rate);
                                break;
                            }
                        }
                    }
                    early += usize::from(false_alarm);
                    if let Some(ms) = elapsed {
                        stats.push(ms);
                    } else {
                        eprintln!("No onset for {id} at {rate} Hz, peak {level}, {condition}");
                    }
                }
            }
        }
    }
    stats.sort_unstable();
    let n = stats.len();
    assert_eq!(total, 750);
    assert_eq!(early, 0, "a noise-only interval opened the gate");
    assert!(n > 0);
    eprintln!("Synthetic phrase onsets {n}/{total}. Noise-only lead-ins {early} triggered. Median {} ms, P95 {} ms.",stats[n/2],stats[(n*95).div_ceil(100)-1]);
    assert!(
        n * 100 >= total * 95,
        "check the selected system speech voices and detection thresholds"
    );
}
