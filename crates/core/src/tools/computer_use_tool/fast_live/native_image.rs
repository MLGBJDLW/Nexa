//! Encode the already-masked compositor view locally. WinRT accepts packed RGBA,
//! so the common case needs no full RGB conversion or Rust JPEG DCT pass.
use super::super::fast_frame::{decorate, encode_with_overview, BAND, JPEG_LIMIT, JPEG_QUALITY};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{buffer::ConvertBuffer, RgbImage, Rgba, RgbaImage};
use std::{
    sync::{mpsc, OnceLock},
    time::{Duration, Instant},
};
use windows::{
    Foundation::{PropertyType, PropertyValue},
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapEncoder, BitmapPixelFormat, BitmapPropertySet, BitmapTypedValue,
    },
    Storage::Streams::{DataReader, InMemoryRandomAccessStream},
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

pub(super) struct Runtime;

impl Runtime {
    pub(super) fn enter() -> Option<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.ok()?;
        Some(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

const BUDGET: Duration = Duration::from_millis(110);
type Job = Box<dyn FnOnce() + Send>;

// The Windows codec may be absent, busy, or fail to finish. Keep one native
// job across all cameras. A timeout cannot queue or return a stale result.
fn bounded<T: Send + 'static>(
    budget: Duration,
    run: impl FnOnce(Instant) -> Option<T> + Send + 'static,
) -> Option<T> {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    static CODEC: OnceLock<Option<mpsc::SyncSender<Job>>> = OnceLock::new();
    let expires = Instant::now() + budget;
    let permit = SLOT.try_acquire().ok()?;
    let codec = CODEC
        .get_or_init(|| {
            let (send, jobs) = mpsc::sync_channel::<Job>(1);
            std::thread::Builder::new()
                .name("nexa-desktop-jpeg".into())
                .spawn(move || {
                    let Some(_rt) = Runtime::enter() else { return };
                    while let Ok(job) = jobs.recv() {
                        job();
                    }
                })
                .ok()?;
            Some(send)
        })
        .as_ref()?;
    let (send, result) = mpsc::sync_channel(1);
    codec
        .try_send(Box::new(move || {
            let value = run(expires);
            drop(permit);
            let _ = send.send(value);
        }))
        .ok()?;
    result
        .recv_timeout(expires.saturating_duration_since(Instant::now()))
        .ok()?
}

fn jpeg(view: &RgbaImage, expires: Instant) -> Option<Vec<u8>> {
    let id = BitmapEncoder::JpegEncoderId().ok()?;
    for quality in JPEG_QUALITY {
        if Instant::now() >= expires {
            return None;
        }
        let stream = InMemoryRandomAccessStream::new().ok()?;
        let options = BitmapPropertySet::new().ok()?;
        let quality = PropertyValue::CreateSingle(f32::from(quality) / 100.).ok()?;
        let value = BitmapTypedValue::Create(&quality, PropertyType::Single).ok()?;
        options
            .Insert(windows::core::h!("ImageQuality"), &value)
            .ok()?;
        let encoder = BitmapEncoder::CreateWithEncodingOptionsAsync(id, &stream, &options)
            .ok()?
            .join()
            .ok()?;
        encoder
            .SetPixelData(
                BitmapPixelFormat::Rgba8,
                BitmapAlphaMode::Ignore,
                view.width(),
                view.height(),
                96.,
                96.,
                view.as_raw(),
            )
            .ok()?;
        encoder.FlushAsync().ok()?.join().ok()?;
        let size = stream.Size().ok()?;
        if size > JPEG_LIMIT as u64 {
            continue;
        }
        let input = stream.GetInputStreamAt(0).ok()?;
        let reader = DataReader::CreateDataReader(&input).ok()?;
        if reader.LoadAsync(size as u32).ok()?.join().ok()? != size as u32 {
            return None;
        }
        let mut data = vec![0; size as usize];
        reader.ReadBytes(&mut data).ok()?;
        return (data.starts_with(&[0xff, 0xd8]) && data.ends_with(&[0xff, 0xd9])).then_some(data);
    }
    None
}

fn canvas(
    pixels: &RgbaImage,
    number: u64,
    mode: &str,
    marker: Option<(i32, i32)>,
    overview: Option<&RgbImage>,
) -> Option<RgbaImage> {
    let (width, height) = pixels.dimensions();
    if !(240..=1280).contains(&width) || !(48..=1242).contains(&height) {
        return None;
    }
    let mut view = RgbaImage::new(width, height + BAND);
    let (band, body) = view.split_at_mut(width as usize * BAND as usize * 4);
    band.as_chunks_mut::<4>().0.fill([20, 35, 56, 255]);
    body.copy_from_slice(&pixels.as_raw()[..body.len()]);
    decorate(
        width,
        height,
        number,
        mode,
        marker,
        overview,
        |x, y, color| {
            let [r, g, b] = color.0;
            view.put_pixel(x, y, Rgba([r, g, b, 255]));
        },
    );
    Some(view)
}

pub(super) fn encode(
    pixels: &RgbaImage,
    number: u64,
    mode: &str,
    marker: Option<(i32, i32)>,
    overview: Option<&RgbImage>,
) -> Result<(String, u32), String> {
    if let Some(view) = canvas(pixels, number, mode, marker, overview) {
        if let Some(bytes) = bounded(BUDGET, move |expires| jpeg(&view, expires)) {
            return Ok((STANDARD.encode(bytes), pixels.height()));
        }
    }
    encode_with_overview(&pixels.convert(), number, mode, marker, overview)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> RgbaImage {
        RgbaImage::from_fn(1280, 720, |x, y| {
            Rgba(match (x, y) {
                (_, 0..=48) => [22, 47, 81, 255],
                (0..=215, _) => [245, 245, 248, 255],
                (300..=650, 148..=206) => [184, 44, 26, 255],
                (760..=850, 240..=470) => [0; 4],
                _ if (x / 72) % 5 != 0 && y % 34 <= 1 => [56, 68, 75, 255],
                _ => [255; 4],
            })
        })
    }

    #[test]
    fn fast_desktop_codec_timeout_never_returns_an_old_job() {
        let result = bounded(Duration::ZERO, |_| {
            std::thread::sleep(Duration::from_millis(10));
            Some("stale")
        });
        assert!(result.is_none());
    }

    #[test]
    fn fast_desktop_native_frame_preserves_band_masks_marker_and_view_size() {
        let pixels = fixture();
        let view = canvas(&pixels, 527, "FULL", Some((530, 172)), None).unwrap();
        assert_eq!(view.get_pixel(530, 172 + BAND), pixels.get_pixel(530, 172));
        assert_eq!(view.get_pixel(530, 180 + BAND).0, [255, 250, 250, 255]);
        assert!(canvas(&RgbaImage::new(80, 30), 0, "", None, None).is_none());
        let (bytes, h) = encode(&pixels, 527, "FULL", Some((530, 172)), None).unwrap();
        let data = STANDARD.decode(bytes).unwrap();
        assert!(data.len() <= JPEG_LIMIT);
        let decoded = image::load_from_memory(&data).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (1280, h + BAND));
        assert!(decoded.get_pixel(10, 6)[0] > 210);
        assert!(decoded.get_pixel(805, 360 + BAND).0.iter().all(|c| *c < 10));
        let [r, _, b] = decoded.get_pixel(405, 180 + BAND).0;
        assert!(r > 155 && b < 60);
    }

    #[test]
    #[ignore = "local Windows codec timing on generated, non-private pixels"]
    fn fast_desktop_codec_benchmark() {
        let pixels = fixture();
        let mut old = Vec::new();
        let mut new = Vec::new();
        for n in 0..6 {
            let start = Instant::now();
            let original = encode_with_overview(&pixels.convert(), n, "FULL", None, None).unwrap();
            old.push(start.elapsed().as_micros());
            let start = Instant::now();
            let paint = canvas(&pixels, n, "FULL", None, None).unwrap();
            let data = bounded(Duration::from_secs(1), move |expires| jpeg(&paint, expires))
                .expect("Windows JPEG unavailable");
            let current = STANDARD.encode(data);
            new.push(start.elapsed().as_micros());
            assert!(current.len() <= 256 * 1024);
            if n == 0 {
                eprintln!(
                    "base64 bytes portable={} Windows={}",
                    original.0.len(),
                    current.len()
                );
            }
        }
        eprintln!("1280x720 encode and base64 in us: portable {old:?}, Windows {new:?}");
    }
}
