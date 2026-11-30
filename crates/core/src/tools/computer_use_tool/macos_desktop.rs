//! Read-only, in-process ScreenCaptureKit capture of the main macOS display.
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::{runtime::AnyClass, AnyThread};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_graphics::{
    CGDisplayIsActive, CGDisplayIsAsleep, CGImage, CGMainDisplayID, CGPreflightScreenCaptureAccess,
};
use objc2_foundation::{NSArray, NSDictionary, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
};

use super::{desktop_screenshot_output, CoreError, DesktopScreenshotSource, ToolOutput};
use crate::agent::CancellationToken;

pub(in crate::tools) struct MacDesktop;

const PERMISSION_HELP: &str = "Screen Recording access is required for macOS desktop observation. Allow the host app in System Settings > Privacy & Security > Screen & System Audio Recording (Screen Recording on earlier macOS), then reopen it.";

fn main_display() -> Result<u32, CoreError> {
    if AnyClass::get(c"SCScreenshotManager").is_none() {
        return Err(CoreError::InvalidInput(
            "macOS desktop observation requires macOS 14 or later.".into(),
        ));
    }
    if !CGPreflightScreenCaptureAccess() {
        return Err(CoreError::InvalidInput(PERMISSION_HELP.into()));
    }
    let id = CGMainDisplayID();
    if id == 0 || !CGDisplayIsActive(id) || CGDisplayIsAsleep(id) {
        return Err(CoreError::InvalidInput(
            "macOS has no active, awake main display to observe.".into(),
        ));
    }
    Ok(id)
}

fn check_running(stopped: &CancellationToken) -> Result<(), CoreError> {
    if stopped.is_cancelled() {
        return Err(CoreError::Cancelled("Desktop observation stopped.".into()));
    }
    Ok(())
}

fn check_capture(display: u32, stopped: &CancellationToken) -> Result<(), CoreError> {
    check_running(stopped)?;
    if main_display()? != display {
        return Err(CoreError::Conflict(
            "The main display changed during capture. Request another observation.".into(),
        ));
    }
    Ok(())
}

fn native_error(operation: &str, error: Option<&NSError>) -> CoreError {
    if !CGPreflightScreenCaptureAccess() {
        return CoreError::InvalidInput(PERMISSION_HELP.into());
    }
    let detail = error
        .map(|error| error.localizedDescription().to_string())
        .unwrap_or_else(|| "ScreenCaptureKit returned no content".into());
    CoreError::Agent(format!("macOS {operation} failed: {detail}"))
}

fn overview_size(
    width: isize,
    height: isize,
    pixels_per_point: f32,
) -> Result<(usize, usize), CoreError> {
    if width <= 0 || height <= 0 || !pixels_per_point.is_finite() || pixels_per_point <= 0.0 {
        return Err(CoreError::Agent(
            "ScreenCaptureKit returned invalid display dimensions.".into(),
        ));
    }
    let scale = f64::from(pixels_per_point)
        .min(f64::from(crate::media::MAX_LLM_IMAGE_DIMENSION) / width.max(height) as f64);
    Ok((
        (width as f64 * scale).round().max(1.) as usize,
        (height as f64 * scale).round().max(1.) as usize,
    ))
}

fn jpeg(image: &CGImage, expected: (usize, usize)) -> Result<Vec<u8>, CoreError> {
    if (CGImage::width(Some(image)), CGImage::height(Some(image))) != expected {
        return Err(CoreError::Conflict(
            "The captured frame dimensions changed. Request another observation.".into(),
        ));
    }
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);
    // The empty dictionary uses Apple's JPEG defaults and carries no metadata from a file.
    let data = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::JPEG, &NSDictionary::new())
    }
    .filter(|data| !data.is_empty())
    .ok_or_else(|| CoreError::Agent("Could not encode the macOS screenshot.".into()))?;
    Ok(data.to_vec())
}

type Frame = (usize, usize, Vec<u8>);

fn capture_main(
    content: &SCShareableContent,
    display: u32,
    stopped: CancellationToken,
    result: Sender<Result<Frame, CoreError>>,
) -> Result<(), CoreError> {
    check_capture(display, &stopped)?;
    // These are immutable objects supplied by ScreenCaptureKit to this callback.
    // No application/window metadata is copied out of the framework.
    let displays = unsafe { content.displays() };
    let screen = (0..displays.count())
        .map(|index| displays.objectAtIndex(index))
        .find(|screen| unsafe { screen.displayID() == display })
        .ok_or_else(|| {
            CoreError::InvalidInput(
                "The macOS main display is not available to ScreenCaptureKit.".into(),
            )
        })?;
    let filter = unsafe {
        SCContentFilter::initWithDisplay_excludingWindows(
            SCContentFilter::alloc(),
            &screen,
            &NSArray::new(),
        )
    };
    let size = unsafe { overview_size(screen.width(), screen.height(), filter.pointPixelScale())? };
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth(size.0);
        config.setHeight(size.1);
        config.setShowsCursor(false);
    }
    let callback_stop = stopped.clone();
    let completion = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        // Both pointers are borrowed only for Apple's invocation of the block.
        let frame = check_capture(display, &callback_stop).and_then(|()| unsafe {
            if !error.is_null() || image.is_null() {
                return Err(native_error("capture", error.as_ref()));
            }
            jpeg(&*image, size).map(|bytes| (size.0, size.1, bytes))
        });
        let _ = result.send(frame);
    });
    check_capture(display, &stopped)?;
    // Apple copies the completion block for this one-shot operation.
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &config,
            Some(&completion),
        )
    };
    Ok(())
}

impl MacDesktop {
    pub(in crate::tools) fn connect() -> Result<Self, CoreError> {
        // Inventory must never prompt for screen recording or fetch any pixels.
        main_display().map(|_| Self)
    }
}

impl DesktopScreenshotSource for MacDesktop {
    fn capture(&self, stopped: &CancellationToken) -> Result<ToolOutput, CoreError> {
        check_running(stopped)?;
        let display = main_display()?;
        let pending = stopped.child_token();
        let _cancel_callbacks = pending.clone().drop_guard();
        let (sender, receiver) = mpsc::channel();
        let callback_stop = pending.clone();
        let content = RcBlock::new(
            move |content: *mut SCShareableContent, error: *mut NSError| {
                // Use callback-owned pointers synchronously. Only a JPEG or an error crosses threads.
                let started = unsafe {
                    if !error.is_null() || content.is_null() {
                        Err(native_error("display enumeration", error.as_ref()))
                    } else {
                        capture_main(&*content, display, callback_stop.clone(), sender.clone())
                    }
                };
                if let Err(error) = started {
                    let _ = sender.send(Err(error));
                }
            },
        );
        check_capture(display, &pending)?;
        unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(false, true, &content)
        };
        drop(content);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            check_running(&pending)?;
            match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok(frame) => {
                    let (width, height, jpeg) = frame?;
                    check_capture(display, &pending)?;
                    let mut output = desktop_screenshot_output(
                        format!("Captured the main macOS display in one {width} x {height} image."),
                        width as u32,
                        height as u32,
                        jpeg,
                        Some(1),
                    );
                    if let Some(data) = output.data.as_mut() {
                        data["displayScope"] = "main_display".into();
                    }
                    return Ok(output);
                }
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => continue,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(CoreError::Agent(
                        "ScreenCaptureKit timed out waiting for the main display.".into(),
                    ))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(CoreError::Agent(
                        "ScreenCaptureKit ended without providing a frame.".into(),
                    ))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retina_and_portrait_captures_fit_the_model_image_envelope() {
        assert_eq!(overview_size(1920, 1080, 2.).unwrap(), (1568, 882));
        assert_eq!(overview_size(600, 900, 2.).unwrap(), (1045, 1568));
        assert_eq!(overview_size(400, 300, 2.).unwrap(), (800, 600));
        assert!(overview_size(0, 800, 1.).is_err());
    }

    #[test]
    fn cancellation_precedes_display_access() {
        let stopped = CancellationToken::new();
        stopped.cancel();
        assert!(matches!(
            MacDesktop.capture(&stopped),
            Err(CoreError::Cancelled(_))
        ));
    }

    #[test]
    fn missing_screen_recording_access_explains_how_to_enable_it() {
        if AnyClass::get(c"SCScreenshotManager").is_some() && !CGPreflightScreenCaptureAccess() {
            assert!(
                matches!(MacDesktop::connect(), Err(CoreError::InvalidInput(message)) if message == PERMISSION_HELP)
            );
        }
    }

    #[test]
    #[ignore = "captures the current main Mac display; requires an interactive session with Screen Recording permission"]
    fn granted_main_display_produces_one_read_only_frame() {
        let output = MacDesktop::connect()
            .unwrap()
            .capture(&CancellationToken::new())
            .unwrap();
        let data = output.data.unwrap();
        assert_eq!(data["displayScope"], "main_display");
        assert_eq!(data["monitorCount"], 1);
        assert_eq!(data["observationOnly"], true);
        assert!(data.get("observationId").is_none());
        assert_eq!(output.attachments.len(), 1);
        assert_eq!(output.attachments[0].mime_type, "image/jpeg");
    }
}
