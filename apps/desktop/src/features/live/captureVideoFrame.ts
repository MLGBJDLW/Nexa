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
