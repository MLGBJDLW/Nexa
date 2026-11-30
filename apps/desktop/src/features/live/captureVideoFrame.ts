export async function captureVideoFrame(
  video: HTMLVideoElement,
  longEdge: number,
  maxBytes: number,
  qualities: number[],
): Promise<Blob | null> {
  if (!video.videoWidth || video.readyState < 2) return null;
  const canvas = document.createElement('canvas');
  const scale = Math.min(1, longEdge / Math.max(video.videoWidth, video.videoHeight));
  canvas.width = Math.round(video.videoWidth * scale); canvas.height = Math.round(video.videoHeight * scale);
  const context = canvas.getContext('2d');
  if (!context) return null;
  context.drawImage(video, 0, 0, canvas.width, canvas.height);
  for (const quality of qualities) {
    const blob = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/jpeg', quality));
    if (!blob || blob.size > maxBytes) continue;
    return blob;
  }
  return null;
}
