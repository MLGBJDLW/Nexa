import { captureVideoFrame } from '../features/live/captureVideoFrame';
import { getAllowedAttachmentMediaType, REMOTE_ATTACHMENT_BYTES, REMOTE_ATTACHMENT_COUNT } from './chatAttachments';
import { DraftAttachment } from './draftAttachments';

const imageTypes = new Set(['image/png', 'image/jpeg', 'image/webp']);
const maxSourceBytes = 32 * 1024 * 1024;
const maxSourcePixels = 48_000_000;

type AttachmentErrorKey = 'remote.attachmentLimit' | 'remote.attachmentUnsupported' | 'remote.attachmentEmpty'
  | 'remote.attachmentImageLimit' | 'remote.attachmentImageFailed';

export class RemoteAttachmentError extends Error {
  constructor(readonly key: AttachmentErrorKey, readonly fileName = '') {
    super(key);
  }
}

/** Leave originals intact when they fit. Only the copy sent to chat or saved into a note is optimized. */
export async function prepareRemoteImage(file: File, budget = REMOTE_ATTACHMENT_BYTES): Promise<File> {
  const type = getAllowedAttachmentMediaType(file.type, file.name);
  if (!type || !imageTypes.has(type)) throw new RemoteAttachmentError('remote.attachmentUnsupported', file.name);
  if (!file.size) throw new RemoteAttachmentError('remote.attachmentEmpty', file.name);
  if (file.size <= budget) return file;
  if (file.size > maxSourceBytes) throw new RemoteAttachmentError('remote.attachmentImageLimit', file.name);

  const url = URL.createObjectURL(file);
  const image = new Image();
  try {
    image.decoding = 'async';
    await new Promise<void>((resolve, reject) => {
      image.onload = () => resolve();
      image.onerror = reject;
      image.src = url;
    });
    const { naturalWidth: width, naturalHeight: height } = image;
    if (!width || !height) throw new RemoteAttachmentError('remote.attachmentImageFailed', file.name);
    if (width * height > maxSourcePixels) throw new RemoteAttachmentError('remote.attachmentImageLimit', file.name);

    // Limit the canvas by area so long screenshots retain their text width.
    // Try JPEG quality first, then smaller canvases for tight multi-file budgets.
    const edge = Math.min(16_384, Math.max(width, height) * Math.min(1, Math.sqrt(12_000_000 / (width * height))));
    for (const scale of [1, 0.7, 0.5, 0.35]) {
      const blob = await captureVideoFrame(image, edge * scale, budget, [0.92, 0.8]);
      if (!blob) continue;
      const name = file.name.replace(/\.[^.]+$/, '') + '.jpg';
      return new File([blob], name, {type: blob.type, lastModified: file.lastModified});
    }
    throw new RemoteAttachmentError('remote.attachmentLimit', file.name);
  } catch (error) {
    if (error instanceof RemoteAttachmentError) throw error;
    throw new RemoteAttachmentError('remote.attachmentImageFailed', file.name);
  } finally {
    URL.revokeObjectURL(url);
    image.removeAttribute('src');
  }
}

/** Prepare a single selection atomically without changing any existing draft files. */
export async function prepareRemoteAttachments(
  attachments: readonly DraftAttachment[], files: readonly File[], imagesOnly = false,
): Promise<DraftAttachment[]> {
  if (attachments.length + files.length > REMOTE_ATTACHMENT_COUNT) throw new RemoteAttachmentError('remote.attachmentLimit');
  let remaining = REMOTE_ATTACHMENT_BYTES - attachments.reduce((sum, item) => sum + item.size, 0);
  const selection = files.map(file => {
    const type = getAllowedAttachmentMediaType(file.type, file.name);
    if (!type || (imagesOnly && !type.startsWith('image/'))) throw new RemoteAttachmentError('remote.attachmentUnsupported', file.name);
    if (!file.size) throw new RemoteAttachmentError('remote.attachmentEmpty', file.name);
    if (!imageTypes.has(type)) remaining -= file.size;
    return { file, type };
  });
  // Reserve documents and GIFs first. Small originals keep their bytes and the
  // remaining images share the available space. Decode only one image at a time.
  const images = selection.filter(item => imageTypes.has(item.type)).sort((a, b) => a.file.size - b.file.size);
  if (remaining < images.length) throw new RemoteAttachmentError('remote.attachmentLimit');
  for (const [index, item] of images.entries()) {
    const budget = Math.floor(remaining / (images.length - index));
    if (item.file.size > budget) {
      item.file = await prepareRemoteImage(item.file, budget);
      item.type = item.file.type;
    }
    remaining -= item.file.size;
  }
  return selection.map(({file, type}, i) => new DraftAttachment(file, file.name, type, file !== files[i]));
}
