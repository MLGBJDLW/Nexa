//! Read one requested WGC frame while its texture is mapped. The staging
//! texture belongs to this capture handler and never crosses window sessions.

use image::RgbaImage;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows_capture::{frame::Frame, settings::ColorFormat};

struct Surface {
    device: ID3D11Device,
    size: (u32, u32),
    texture: ID3D11Texture2D,
}

#[derive(Default)]
pub(super) struct Readback(Option<Surface>);

struct Mapping<'a> {
    context: &'a ID3D11DeviceContext,
    texture: &'a ID3D11Texture2D,
}

impl Drop for Mapping<'_> {
    fn drop(&mut self) {
        // SAFETY: constructed only after a successful Map of subresource zero.
        unsafe { self.context.Unmap(self.texture, 0) };
        #[cfg(test)]
        stats::UNMAPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Readback {
    pub(super) fn copy(&mut self, frame: &Frame<'_>) -> Result<RgbaImage, String> {
        let size = (frame.width(), frame.height());
        let desc = frame.desc();
        if desc.Format.0 != ColorFormat::Rgba8 as i32
            || desc.MipLevels != 1
            || desc.ArraySize != 1
            || desc.SampleDesc.Count != 1
        {
            return Err("Unexpected Windows capture texture format".into());
        }
        if self
            .0
            .as_ref()
            .is_none_or(|s| s.size != size || &s.device != frame.device())
        {
            self.0 = None;
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
                ..*desc
            };
            let mut texture = None;
            // SAFETY: same dimensions and format as the single-sample WGC texture.
            unsafe {
                frame
                    .device()
                    .CreateTexture2D(&staging_desc, None, Some(&mut texture))
            }
            .map_err(|error| format!("Create capture readback: {error}"))?;
            self.0 = Some(Surface {
                device: frame.device().clone(),
                size,
                texture: texture.ok_or("No capture readback texture")?,
            });
            #[cfg(test)]
            stats::CREATED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let texture = &self.0.as_ref().ok_or("Missing capture readback")?.texture;
        let context = frame.device_context();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the callback owns an unmapped readback for this device,
        // matching the source texture. Map synchronizes the GPU copy.
        unsafe {
            context.CopyResource(texture, frame.as_raw_texture());
            context.Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|error| format!("Map capture readback: {error}"))?;
        let _mapping = Mapping { context, texture };
        #[cfg(test)]
        stats::MAPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: the guard holds the mapped texture alive until the last
        // row has been copied. No borrowed data escapes the callback.
        unsafe { copy_rows(mapped, size) }
    }
}

/// # Safety
/// The mapping must cover the RGBA8 texture of the stated dimensions.
unsafe fn copy_rows(
    mapped: D3D11_MAPPED_SUBRESOURCE,
    (width, height): (u32, u32),
) -> Result<RgbaImage, String> {
    let stride = mapped.RowPitch as usize;
    let used = width as usize * 4;
    if mapped.pData.is_null()
        || stride < used
        || stride
            .checked_mul(height as usize)
            .is_none_or(|len| len > isize::MAX as usize)
    {
        return Err("Invalid Windows capture row pitch".into());
    }
    let length = used * height as usize;
    let pixels = if stride == used {
        // SAFETY: every byte belongs to a pixel when the pitch is exact.
        unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), length) }.to_vec()
    } else {
        let mut pixels = Vec::with_capacity(length);
        for y in 0..height as usize {
            // SAFETY: read only the initialized pixels, skipping any driver padding.
            let row = unsafe {
                std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(y * stride), used)
            };
            pixels.extend_from_slice(row);
        }
        pixels
    };
    RgbaImage::from_raw(width, height, pixels).ok_or_else(|| "Invalid capture dimensions".into())
}

#[cfg(test)]
pub(super) mod stats {
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(super) static CREATED: AtomicUsize = AtomicUsize::new(0);
    pub(super) static MAPPED: AtomicUsize = AtomicUsize::new(0);
    pub(super) static UNMAPPED: AtomicUsize = AtomicUsize::new(0);

    pub fn counts() -> [usize; 3] {
        [&CREATED, &MAPPED, &UNMAPPED].map(|counter| counter.load(Ordering::Relaxed))
    }
}
