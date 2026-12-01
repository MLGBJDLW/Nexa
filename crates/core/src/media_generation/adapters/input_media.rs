use super::{http::pinned_public_client, VideoInputAsset};
use crate::{db::Database, error::CoreError};
use futures::StreamExt;
use std::io::Read;
use tokio::io::AsyncWriteExt;

/// Read only approved public media. Neither provider credentials nor caller
/// claims about dimensions, duration, or format enter the probe.
pub(crate) async fn verify_input_media(
    db: &Database,
    provider: &str,
    assets: &mut [VideoInputAsset],
) -> Result<(), CoreError> {
    #[cfg(feature = "video")]
    let config = db.load_video_config()?;
    #[cfg(not(feature = "video"))]
    let _ = db;
    let mut remaining = 512u64 * 1024 * 1024;
    for asset in assets {
        let url = url::Url::parse(&asset.uri)
            .map_err(|_| CoreError::InvalidInput("Invalid public media URL.".into()))?;
        let client = pinned_public_client(provider, &url)
            .await
            .map_err(|e| CoreError::InvalidInput(e.to_string()))?;
        let response = client.get(url).send().await.map_err(|_| {
            CoreError::InvalidInput("Unable to read the public reference media.".into())
        })?;
        if !response.status().is_success()
            || response
                .content_length()
                .is_some_and(|size| size > remaining)
        {
            return Err(CoreError::InvalidInput("Reference media must be downloadable directly and fit within the 512 MiB request limit.".into()));
        }
        let tmp = tempfile::NamedTempFile::new().map_err(|e| CoreError::Internal(e.to_string()))?;
        let mut output = tokio::fs::File::from_std(
            tmp.reopen()
                .map_err(|e| CoreError::Internal(e.to_string()))?,
        );
        let mut length = 0;
        let mut body = response.bytes_stream();
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|_| {
                CoreError::InvalidInput("Reading the reference media was interrupted.".into())
            })?;
            remaining = remaining.checked_sub(chunk.len() as u64).ok_or_else(|| {
                CoreError::InvalidInput("Reference media exceeds the 512 MiB request limit.".into())
            })?;
            output
                .write_all(&chunk)
                .await
                .map_err(|e| CoreError::Internal(e.to_string()))?;
            length += chunk.len() as u64;
        }
        output
            .flush()
            .await
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        drop(output);
        let metadata = VideoInputAsset {
            uri: asset.uri.clone(),
            role: asset.role,
            media_type: asset.media_type.clone(),
            metadata_verified: false,
            byte_length: Some(length),
            width: None,
            height: None,
            duration_ms: None,
            frame_rate: None,
            video_codec: None,
        };
        #[cfg(feature = "video")]
        let config = config.clone();
        *asset = tokio::task::spawn_blocking(move || {
            probe_reference(
                tmp,
                metadata,
                #[cfg(feature = "video")]
                &config,
            )
        })
        .await
        .map_err(|error| CoreError::Internal(error.to_string()))??;
    }
    Ok(())
}

fn probe_reference(
    tmp: tempfile::NamedTempFile,
    mut metadata: VideoInputAsset,
    #[cfg(feature = "video")] config: &crate::video::VideoConfig,
) -> Result<VideoInputAsset, CoreError> {
    let mut header = [0; 64];
    let n = tmp
        .reopen()
        .and_then(|mut file| file.read(&mut header))
        .map_err(|e| CoreError::Internal(e.to_string()))?;
    let bytes = &header[..n];
    let heif_image = matches!(metadata.media_type.as_str(), "image/heic" | "image/heif");
    if metadata.media_type.starts_with("image/") && !heif_image {
        let format = image::guess_format(bytes).map_err(|_| invalid_media())?;
        if metadata.media_type == "image/jpg" {
            metadata.media_type = "image/jpeg".into();
        }
        if format.to_mime_type() != metadata.media_type {
            return Err(invalid_media());
        }
        let file = tmp
            .reopen()
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        let reader = image::ImageReader::with_format(std::io::BufReader::new(file), format);
        let (width, height) = reader.into_dimensions().map_err(|_| invalid_media())?;
        metadata.width = Some(width);
        metadata.height = Some(height);
    } else {
        #[cfg(not(feature = "video"))]
        return Err(CoreError::InvalidInput(
            "This reference format requires a build with media processing support.".into(),
        ));
        #[cfg(feature = "video")]
        {
            let demuxer =
                container_demuxer(&metadata.media_type, bytes).ok_or_else(invalid_media)?;
            let probe = crate::video::probe_media_file(tmp.path(), config, Some(demuxer))?;
            if heif_image && (probe.metadata.width.is_none() || probe.has_audio) {
                return Err(invalid_media());
            }
            if metadata.media_type.starts_with("audio/")
                && (!probe.has_audio || probe.metadata.width.is_some())
            {
                return Err(invalid_media());
            }
            if metadata.media_type.starts_with("video/") && probe.metadata.width.is_none() {
                return Err(invalid_media());
            }
            metadata.width = probe.metadata.width;
            metadata.height = probe.metadata.height;
            metadata.video_codec = probe.metadata.codec.map(|codec| {
                if codec == "mpeg2video" {
                    "mpeg2".into()
                } else {
                    codec
                }
            });
            metadata.frame_rate = probe.metadata.framerate;
            metadata.duration_ms = probe
                .metadata
                .duration_secs
                .map(|seconds| (seconds * 1000.).round() as u64);
        }
    }
    metadata.metadata_verified = true;
    Ok(metadata)
}

fn invalid_media() -> CoreError {
    CoreError::InvalidInput(
        "Reference media does not match a supported binary media format.".into(),
    )
}

#[cfg(feature = "video")]
fn container_demuxer(mime: &str, bytes: &[u8]) -> Option<&'static str> {
    use crate::media_generation::asset_store::validate_media_signature;
    // Use the asset store's signature checks for its canonical MIME types.
    let (signature, demuxer) = match mime {
        "image/heic" | "image/heif" => {
            // Match the HEIF still-image major brand rather than an arbitrary MP4 container.
            return (bytes.get(4..8) == Some(b"ftyp")
                && bytes
                    .get(8..12)
                    .is_some_and(|brand| matches!(brand, b"heic" | b"heix" | b"mif1")))
            .then_some("mov");
        }
        "video/mp4" | "audio/mp4" | "video/quicktime" => (mime, "mov"),
        "audio/x-m4a" => ("audio/mp4", "mov"),
        "video/webm" | "audio/webm" => (mime, "matroska"),
        "video/x-matroska" => ("video/webm", "matroska"),
        "video/3gpp" => {
            return (bytes.get(4..8) == Some(b"ftyp") && bytes.get(8..11) == Some(b"3gp"))
                .then_some("mov")
        }
        "video/x-msvideo" => {
            return (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"AVI "))
                .then_some("avi")
        }
        "video/x-flv" => return bytes.starts_with(b"FLV").then_some("flv"),
        "video/mpeg" if bytes.starts_with(&[0, 0, 1, 0xba]) => return Some("mpeg"),
        "video/mpeg" if bytes.starts_with(&[0, 0, 1, 0xb3]) => return Some("mpegvideo"),
        "video/ogg" | "audio/ogg" => ("audio/ogg", "ogg"),
        "audio/wav" | "audio/wave" | "audio/x-wav" => ("audio/wav", "wav"),
        "audio/mpeg" | "audio/mp3" => ("audio/mpeg", "mp3"),
        "audio/aac" | "audio/x-aac" => {
            return (bytes.first() == Some(&0xff) && bytes.get(1).is_some_and(|b| b & 0xf6 == 0xf0))
                .then_some("aac")
        }
        "audio/flac" | "audio/x-flac" => ("audio/flac", "flac"),
        _ => return None,
    };
    validate_media_signature(bytes, signature)
        .ok()
        .map(|()| demuxer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_generation::adapters::VideoInputRole;
    #[test]
    fn reference_image_metadata_comes_from_the_local_file() {
        let file = tempfile::NamedTempFile::new().unwrap();
        image::RgbImage::from_pixel(17, 21, image::Rgb([1, 2, 3]))
            .save_with_format(file.path(), image::ImageFormat::Png)
            .unwrap();
        let metadata = VideoInputAsset {
            uri: "https://media.example/image".into(),
            role: VideoInputRole::FirstFrame,
            media_type: "image/png".into(),
            metadata_verified: false,
            byte_length: None,
            width: Some(999),
            height: None,
            duration_ms: None,
            frame_rate: None,
            video_codec: None,
        };
        let verified = probe_reference(
            file,
            metadata,
            #[cfg(feature = "video")]
            &crate::video::VideoConfig::default(),
        )
        .unwrap();
        assert_eq!((verified.width, verified.height), (Some(17), Some(21)));
        assert!(verified.metadata_verified);
    }
}
