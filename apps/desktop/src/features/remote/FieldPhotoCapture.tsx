import { useEffect, useRef, useState } from 'react';
import { useTranslation } from '../../i18n';
import { captureVideoFrame } from '../live/captureVideoFrame';

export function FieldPhotoCapture({onPhoto, disabled}: {onPhoto(file: File): Promise<void>; disabled: boolean}) {
  const { t } = useTranslation();
  const video = useRef<HTMLVideoElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const [open, setOpen] = useState(false);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState('');
  useEffect(() => {
    if (!open) return;
    let disposed = false;
    let requesting = false;
    let stream: MediaStream | undefined;
    const stop = () => {
      stream?.getTracks().forEach(track => track.stop());
      stream = undefined;
    };
    async function start() {
      if (disposed || requesting || stream || document.hidden) return;
      requesting = true;
      try {
        stream = await navigator.mediaDevices.getUserMedia({
          video: { facingMode: { ideal: 'environment' }, width: { ideal: 1920 } },
          audio: false,
        });
        if (disposed || document.hidden || !video.current) { stop(); return; }
        video.current.srcObject = stream;
        await video.current.play();
      } catch {
        if (!disposed) { setError(t('remote.screenUnavailable')); setOpen(false); }
      } finally {
        requesting = false;
      }
    }
    const visibility = () => {
      // Android's first camera permission prompt temporarily hides the WebView.
      if (document.hidden) {
        if (stream) { stop(); setOpen(false); }
      } else {
        void start();
      }
    };
    document.addEventListener('visibilitychange', visibility);
    void start();
    return () => { disposed = true; stop(); document.removeEventListener('visibilitychange', visibility); };
  }, [open, t]);
  async function shutter() {
    if (!video.current || !ready) return;
    setReady(false);
    try {
      const photo = await captureVideoFrame(video.current, 1920, 8 * 1024 * 1024, [0.9, 0.7]);
      if (!photo) throw new Error();
      setOpen(false);
      await onPhoto(new File([photo], 'photo.jpg', {type: 'image/jpeg'}));
    } catch { setError(t('remote.screenUnavailable')); setOpen(false); }
  }
  return <div className="mobile-field-camera">
    {open && <video muted playsInline ref={video} onLoadedData={() => setReady(true)} />}
    <button type="button" disabled={disabled || (open && !ready)} onClick={() => {
      setError('');
      if (open) void shutter(); else { setReady(false); setOpen(true); }
    }}>{t(open ? 'remote.takePhoto' : 'live.camera')}</button>
    {open ? <button type="button" onClick={() => setOpen(false)}>{t('common.cancel')}</button>
      : <button type="button" disabled={disabled} onClick={() => picker.current?.click()}>{t('chat.attachImage')}</button>}
    <input ref={picker} type="file" hidden accept="image/jpeg,image/png,image/webp" onChange={event => {
      const file = event.target.files?.[0]; event.target.value = ''; if (file) void onPhoto(file);
    }}/>
    {error && <p role="alert">{error}</p>}
  </div>;
}
