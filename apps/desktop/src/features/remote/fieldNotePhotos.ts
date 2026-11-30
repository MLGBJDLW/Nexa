import { fromMarkdown } from 'mdast-util-from-markdown';
import type { Nodes } from 'mdast';

type Destination = 'note' | 'phone' | 'computer';
type Photo = { path: string; name: string; mime: string; hash: string };
export type ReadCapturePhoto = (path: string, expectedHash: string) => Promise<string>;
const cameraFile = /^(?:Inbox\/)?(([a-f0-9]{64})-(Photo-\d+\.(jpg|png|webp)))$/;

export function fieldPhotoCapture(url: string): Photo | undefined {
  const match = cameraFile.exec(url);
  if (!match) return;
  const [, filename, hash, name, ext] = match;
  return { path: 'Inbox/' + filename, hash, name, mime: ext === 'jpg' ? 'image/jpeg' : 'image/' + ext };
}

/** Previously saved drafts contain only the Markdown image link written beside the note in Inbox. */
export function fieldNotePhotos(text: string, destination: Destination): { text: string; photos: Photo[] } {
  const photos = new Map<string, Photo>();
  const parts: string[] = [];
  let cursor = 0;
  if (!text.includes('Photo-')) return { text, photos: [] };
  function visit(node: Nodes) {
    if (node.type === 'image' && node.position) {
      let url: string;
      try {
        url = decodeURIComponent(node.url);
      } catch {
        return;
      }
      const photo = fieldPhotoCapture(url);
      const start = node.position.start.offset,
        end = node.position.end.offset;
      if (!photo || start === undefined || end === undefined) return;
      const { path, name } = photo;
      const target = destination === 'note' ? path.slice('Inbox/'.length) : path;
      if (destination === 'computer') photos.set(path, photo);
      if (destination !== 'computer' && url === target) return;
      const alt = (node.alt ?? '').replace(/[\\[\]]/g, '\\$&');
      parts.push(
        text.slice(cursor, start),
        destination === 'computer'
          ? alt
            ? alt + ' (' + name + ')'
            : name
          : '![' + alt + '](' + target + (node.title ? ' ' + JSON.stringify(node.title) : '') + ')',
      );
      cursor = end;
    }
    if ('children' in node) node.children.forEach(visit);
  }
  visit(fromMarkdown(text));
  parts.push(text.slice(cursor));
  return { text: parts.join(''), photos: [...photos.values()] };
}
