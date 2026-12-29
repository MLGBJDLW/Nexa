// A pull on an existing OS-picker grant can carry one Annex B access unit.
// There is no media server, extra peer connection or background capture.
import { MAX_SCREEN_CAPTURE_BASE64 } from '../../lib/screenCaptureFrame';

export const SCREEN_AVC = 'avc1.42E01F';
export interface AvcFrame {
  codec: typeof SCREEN_AVC;
  base64: string;
  width: number;
  height: number;
  keyFrame: boolean;
}

function encodeBytes(chunk: EncodedVideoChunk) {
  if (chunk.byteLength === 0 || chunk.byteLength > MAX_SCREEN_CAPTURE_BASE64 * 3 / 4) throw new Error();
  const bytes = new Uint8Array(chunk.byteLength);
  chunk.copyTo(bytes);
  let binary = '';
  for (let i = 0; i < bytes.length; i += 8192) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 8192));
  }
  return btoa(binary);
}

// The normal UI has only one pull in flight. A late codec callback must
// never resolve another request after a reset, replacement or timeout.
class Pending<T> {
  private finish?: (value?: T) => void;
  wait(submit: () => void): Promise<T | undefined> {
    this.deliver();
    return new Promise(resolve => {
      const timer = setTimeout(() => this.deliver(), 1500);
      this.finish = value => {
        clearTimeout(timer);
        this.finish = undefined;
        resolve(value);
      };
      try { submit(); } catch { this.deliver(); }
    });
  }
  deliver(value?: T) { this.finish?.(value); }
}

export class PickerEncoder {
  private encoder?: VideoEncoder;
  private readonly canvas = document.createElement('canvas');
  private readonly pending = new Pending<EncodedVideoChunk>();
  private sequence = 0;
  private disabled = false;

  reset() {
    this.pending.deliver();
    if (this.encoder && this.encoder.state !== 'closed') this.encoder.close();
    this.encoder = undefined;
    this.canvas.width = this.canvas.height = 0;
  }

  async encode(video: HTMLVideoElement | HTMLCanvasElement, continuation: boolean): Promise<AvcFrame | undefined> {
    if (this.disabled || typeof VideoEncoder === 'undefined' || typeof VideoFrame === 'undefined') return;
    const w = video instanceof HTMLVideoElement ? video.videoWidth : video.width;
    const h = video instanceof HTMLVideoElement ? video.videoHeight : video.height;
    if (w < 2 || h < 2) return;
    const scale = Math.min(1, 1280 / Math.max(w,h), 720 / Math.min(w,h));
    const width = Math.floor(w * scale / 2) * 2, height = Math.floor(h * scale / 2) * 2;
    if (width < 2 || height < 2) return;
    try {
      if (!this.encoder || this.encoder.state !== 'configured' || this.canvas.width !== width || this.canvas.height !== height) {
        this.reset();
        this.canvas.width = width;
        this.canvas.height = height;
        const encoder: VideoEncoder = new VideoEncoder({
          output: chunk => { if (this.encoder === encoder) this.pending.deliver(chunk); },
          error: () => { if (this.encoder === encoder) this.pending.deliver(); },
        });
        this.encoder = encoder;
        this.sequence = 0;
        // Match ordinary AVC capability negotiation. Chromium can reject
        // prefer-hardware on a software-only host even with a working
        // encoder. Allow the browser to choose the available implementation.
        encoder.configure({codec: SCREEN_AVC, width, height, framerate: 2, bitrate: 1_600_000,
          latencyMode: 'realtime', avc: {format: 'annexb'}});
      }
      const encoder = this.encoder;
      const keyFrame = !continuation || this.sequence % 8 === 0;
      const timestamp = this.sequence++ * 500_000;
      this.canvas.getContext('2d')!.drawImage(video, 0, 0, width, height);
      const chunk = await this.pending.wait(() => {
        const frame = new VideoFrame(this.canvas, {timestamp});
        try { encoder.encode(frame, {keyFrame}); } finally { frame.close(); }
      });
      if (this.encoder !== encoder) return;
      if (!chunk || chunk.timestamp !== timestamp || (keyFrame && chunk.type !== 'key')) throw new Error();
      return {base64: encodeBytes(chunk), width, height, keyFrame: chunk.type === 'key', codec: SCREEN_AVC};
    } catch {
      this.disabled = true;
      this.reset();
      return;
    }
  }
}

export class ScreenDecoder {
  private decoder?: VideoDecoder;
  private readonly pending = new Pending<HTMLCanvasElement>();
  private supported?: Promise<boolean>;
  private session?: string;
  private sequence = 0;
  private width = 0;
  private height = 0;
  private disabled = false;

  async offer() {
    if (this.disabled || typeof VideoDecoder === 'undefined' || typeof EncodedVideoChunk === 'undefined') return;
    this.supported ??= VideoDecoder.isConfigSupported({codec: SCREEN_AVC, optimizeForLatency:true})
      .then(result => !!result.supported).catch(() => false);
    return await this.supported ? SCREEN_AVC : undefined;
  }

  reset() {
    this.pending.deliver();
    if (this.decoder && this.decoder.state !== 'closed') this.decoder.close();
    this.decoder = undefined;
    this.session = undefined;
  }

  async decode(session: string, unit: AvcFrame) {
    try {
      const {width, height, base64, keyFrame} = unit;
      if (!session || this.disabled || unit.codec !== SCREEN_AVC || typeof keyFrame !== 'boolean' ||
          !Number.isInteger(width) || !Number.isInteger(height) || width < 2 || height < 2 ||
          width % 2 || height % 2 || Math.max(width,height) > 1280 || Math.min(width,height) > 720 ||
          typeof base64 !== 'string' || !base64 || base64.length > MAX_SCREEN_CAPTURE_BASE64) throw new Error();
      if (!this.decoder || this.decoder.state !== 'configured' || session !== this.session ||
          width !== this.width || height !== this.height) {
        this.reset();
        if (!keyFrame) throw new Error();
        const decoder: VideoDecoder = new VideoDecoder({
          output: frame => {
            try {
              if (this.decoder !== decoder || frame.timestamp !== this.sequence * 500_000) return;
              if (width !== frame.displayWidth || height !== frame.displayHeight) throw new Error();
              const canvas = document.createElement('canvas');
              canvas.width = width;
              canvas.height = height;
              canvas.getContext('2d')!.drawImage(frame,0,0);
              this.pending.deliver(canvas);
            } catch { this.pending.deliver(); } finally { frame.close(); }
          },
          error: () => { if (this.decoder === decoder) this.pending.deliver(); },
        });
        this.decoder = decoder;
        this.width = width;
        this.height = height;
        this.session = session;
        this.sequence = 0;
        decoder.configure({codec: SCREEN_AVC, optimizeForLatency: true});
      }
      const decoder = this.decoder;
      const data = Uint8Array.from(atob(base64), c => c.charCodeAt(0));
      const timestamp = ++this.sequence * 500_000;
      const canvas = await this.pending.wait(() => decoder.decode(new EncodedVideoChunk({
        data, type: keyFrame ? 'key' : 'delta', timestamp,
      })));
      if (this.decoder !== decoder) return;
      if (!canvas) throw new Error();
      return canvas;
    } catch {
      // A decoder may advertise support but reject a driver profile.
      // Retire the offer. The next normal pull requests a still image.
      this.disabled = true;
      this.reset();
      return;
    }
  }
}
