//! A single MTA owns the meters. The audio hot path reads one bounded
//! request/response, without enumerating endpoints for each PCM packet.
use std::{
    sync::{mpsc, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use windows::Win32::{
    Media::Audio::{
        eRender, Endpoints::IAudioMeterInformation, IMMDeviceEnumerator, MMDeviceEnumerator,
        DEVICE_STATE_ACTIVE,
    },
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    },
};

type Response = oneshot::Sender<Result<bool, String>>;

fn meters() -> windows::core::Result<Vec<IAudioMeterInformation>> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut meters = Vec::new();
        for i in 0..outputs.GetCount()? {
            let device = outputs.Item(i)?;
            meters.push(device.Activate(CLSCTX_ALL, None)?);
        }
        Ok(meters)
    }
}

fn sample(items: &[IAudioMeterInformation]) -> windows::core::Result<bool> {
    for meter in items {
        if unsafe { meter.GetPeakValue()? } > 0.003 {
            return Ok(true);
        }
    }
    Ok(false)
}

fn monitor(rx: mpsc::Receiver<Response>) {
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    let _apartment = Apartment;
    let mut current: Option<(Instant, Vec<IAudioMeterInformation>)> = None;
    loop {
        let response = match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(r) => r,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                current = None;
                continue;
            }
            Err(_) => break,
        };
        if response.is_closed() {
            continue;
        }
        let mut result = None;
        if let Some((_, items)) = current
            .as_ref()
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(2))
        {
            result = sample(items).ok();
        }
        if result.is_none() {
            current = meters().ok().map(|items| (Instant::now(), items));
            result = current.as_ref().and_then(|(_, items)| sample(items).ok());
        }
        let _ = response.send(result.ok_or_else(|| {
            "Cannot check audio playback. Check the Windows output device and reconnect.".into()
        }));
    }
}

pub(super) async fn active() -> Result<bool, String> {
    static METER: OnceLock<mpsc::SyncSender<Response>> = OnceLock::new();
    let worker = METER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(4);
        let _ = std::thread::Builder::new()
            .name("nexa-playback-meter".into())
            .spawn(move || monitor(rx));
        tx
    });
    let (send, receive) = oneshot::channel();
    worker
        .try_send(send)
        .map_err(|_| "Playback monitor unavailable")?;
    tokio::time::timeout(Duration::from_millis(900), receive)
        .await
        .map_err(|_| "Playback monitor timed out")?
        .map_err(|_| "Playback monitor stopped")?
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore = "requires Windows audio endpoints, reads only playback flags"]
    async fn windows_playback_meter_reuses_native_worker() {
        for _ in 0..25 {
            super::active().await.unwrap();
        }
    }
}
