export async function captureVideoFrame(
  video: HTMLVideoElement | HTMLImageElement,
  longEdge: number,
  maxBytes: number,
  qualities: number[],
): Promise<Blob | null> {
  const width = 'videoWidth' in video ? video.videoWidth : video.naturalWidth;
  const height = 'videoHeight' in video ? video.videoHeight : video.naturalHeight;
  if (!width || !height || ('readyState' in video && video.readyState < 2)) return null;
  const canvas = document.createElement('canvas');
  const scale = Math.min(1, longEdge / Math.max(width, height));
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  try {
    const context = canvas.getContext('2d');
    if (!context) return null;
    if ('naturalWidth' in video) {
      // A transparent screenshot may contain dark text. JPEG has no alpha.
      context.fillStyle = '#fff';
      context.fillRect(0, 0, canvas.width, canvas.height);
    }
    context.drawImage(video, 0, 0, canvas.width, canvas.height);
    for (const quality of qualities) {
      const blob = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/jpeg', quality));
      if (blob?.size && blob.size <= maxBytes && blob.type === 'image/jpeg') return blob;
    }
    return null;
  } finally {
    // WebViews can keep large canvases alive until the next major GC.
    canvas.width = canvas.height = 0;
  }
}

/** One capture or send in flight. Keep the previous JPEG only in this session
 * and compare exact bytes so a single changed character still gets through. */
export function liveFrameSender({
  read, send, epoch, screen, onError,
}: {
  read: () => Promise<string | null>;
  send: (data: string) => Promise<unknown>;
  epoch: () => number | null;
  screen: boolean;
  onError: (error: unknown) => void;
}) {
  let inFlight = false;
  let previous: { data: string; at: number; epoch: number } | undefined;
  return async () => {
    const before = epoch();
    if (before === null || inFlight) return;
    inFlight = true;
    try {
      const data = await read();
      if (!data || before !== epoch()) return;
      // Refresh static screens occasionally for a provider with sliding context.
      if (screen && previous?.epoch === before && previous.data === data
        && performance.now() - previous.at < 10_000) return;
      await send(data);
      if (screen && before === epoch()) previous = { data, at: performance.now(), epoch: before };
    } catch (error) {
      if (before === epoch()) onError(error);
    } finally {
      inFlight = false;
    }
  };
}
