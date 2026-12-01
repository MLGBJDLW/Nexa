import { invoke, isTauri } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import { encodeScreenCaptureFrame } from './screenCaptureFrame';

export interface DesktopMonitor { id: string; width: number; height: number; primary: boolean }
export interface DesktopWindow { id: string; title: string; appName: string; width: number; height: number }
export interface ScreenCapture { stream: MediaStream; stop(): void }

export function captureNativeJpeg(source: `window:${string}` | `monitor:${string}`): Promise<string> {
  return source.startsWith('window:')
    ? invoke<string>('capture_desktop_window_cmd', { windowId: source.slice(7) })
    : invoke<string>('capture_desktop_monitor_cmd', { monitorId: source.slice(8) });
}

/** One screenshot, returned through the same image attachment path as paste. */
export async function captureScreenSnapshot(signal: AbortSignal, monitorId?: string, windowId?: string): Promise<string> {
  signal.throwIfAborted();
  if (monitorId || windowId) {
    const base64 = await captureNativeJpeg(windowId ? `window:${windowId}` : `monitor:${monitorId}`);
    signal.throwIfAborted();
    return `data:image/jpeg;base64,${base64}`;
  }
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: true, audio: false });
  const stop = () => stream.getTracks().forEach(track => track.stop());
  const video = document.createElement('video');
  signal.addEventListener('abort', stop, { once: true });
  try {
    signal.throwIfAborted();
    video.srcObject = stream;
    video.muted = true;
    video.playsInline = true;
    const ready = new Promise<void>((resolve, reject) => {
      const timeout = setTimeout(() => finish(new Error('Screen capture did not produce an image')), 5000);
      const finish = (error?: unknown) => {
        clearTimeout(timeout);
        video.onloadeddata = null;
        video.onerror = null;
        signal.removeEventListener('abort', aborted);
        if (error) reject(error); else resolve();
      };
      const aborted = () => finish(signal.reason);
      video.onloadeddata = () => finish();
      video.onerror = () => finish(new Error('Screen capture is unavailable'));
      signal.addEventListener('abort', aborted, { once: true });
      void video.play().catch(finish);
    });
    await ready;
    signal.throwIfAborted();
    const frame = encodeScreenCaptureFrame(video, video.videoWidth, video.videoHeight, document.createElement('canvas'));
    if (!frame) throw new Error('Screen capture did not produce a usable image');
    return frame.url;
  } finally {
    signal.removeEventListener('abort', stop);
    stop();
    video.pause();
    video.srcObject = null;
  }
}

export function useDesktopMonitors(enabled = true) {
  const [monitors, setMonitors] = useState<DesktopMonitor[]>([]);
  useEffect(() => {
    let cancelled = false;
    if (enabled && isTauri()) {
      void invoke<DesktopMonitor[]>('list_desktop_monitors_cmd')
        .then(items => { if (!cancelled) setMonitors(Array.isArray(items) ? items : []); })
        .catch(() => { if (!cancelled) setMonitors([]); });
    }
    return () => { cancelled = true; };
  }, [enabled]);
  return monitors;
}

export function useDesktopWindows(enabled = true) {
  const [state, setState] = useState<{ supported: boolean | null; windows: DesktopWindow[] }>({ supported: isTauri() ? null : false, windows: [] });
  useEffect(() => {
    let cancelled = false;
    if (enabled && isTauri()) {
      void invoke<{ supported: boolean; windows: DesktopWindow[] }>('list_desktop_windows_cmd')
        .then(result => { if (!cancelled) setState({ supported: result?.supported === true, windows: Array.isArray(result?.windows) ? result.windows : [] }); })
        .catch(() => { if (!cancelled) setState({ supported: false, windows: [] }); });
    }
    return () => { cancelled = true; };
  }, [enabled]);
  return state;
}

/** The OS owns selection and the track lifetime for display-media capture. */
export async function openScreenCapture(): Promise<ScreenCapture> {
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: { frameRate: 2, displaySurface: 'monitor' }, audio: false });
  return { stream, stop: () => stream.getTracks().forEach(track => track.stop()) };
}
