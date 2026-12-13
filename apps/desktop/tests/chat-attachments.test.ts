import {
  collectPastedImageFiles,
  getAllowedAttachmentMediaType,
  getPastedImageDataUrl,
  REMOTE_ATTACHMENT_BYTES,
  remoteAttachmentsFit,
} from '../src/lib/chatAttachments';
import { DraftAttachment } from '../src/lib/draftAttachments';
import { prepareRemoteAttachments, RemoteAttachmentError } from '../src/lib/remoteAttachments';

type TestFn = () => void | Promise<void>;

const tests: Array<{ name: string; fn: TestFn }> = [];

function test(name: string, fn: TestFn): void {
  tests.push({ name, fn });
}

function assert(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

function assertEqual<T>(actual: T, expected: T, message: string): void {
  if (actual !== expected) {
    throw new Error(`${message}: expected ${String(expected)}, got ${String(actual)}`);
  }
}

function file(name: string, type: string): File {
  return { name, type } as File;
}

function clipboard(overrides: Partial<Pick<DataTransfer, 'files' | 'items' | 'getData'>>): Pick<DataTransfer, 'files' | 'items' | 'getData'> {
  return {
    files: [] as unknown as FileList,
    items: [] as unknown as DataTransferItemList,
    getData: () => '',
    ...overrides,
  };
}

test('allows image attachments by extension when clipboard file has no MIME type', () => {
  const candidates = collectPastedImageFiles(
    clipboard({ files: [file('screenshot.png', '')] as unknown as FileList }),
    () => 123,
  );

  assertEqual(candidates.length, 1, 'candidate count');
  assertEqual(candidates[0].name, 'screenshot.png', 'candidate name');
});

test('allows image clipboard items when item MIME is missing but file extension is supported', () => {
  const candidates = collectPastedImageFiles(
    clipboard({
      items: [{
        kind: 'file',
        type: '',
        getAsFile: () => file('capture.webp', ''),
      }] as unknown as DataTransferItemList,
    }),
    () => 123,
  );

  assertEqual(candidates.length, 1, 'candidate count');
  assertEqual(candidates[0].name, 'capture.webp', 'candidate name');
});

test('extracts pasted plain data URL images', () => {
  const pasted = getPastedImageDataUrl(
    clipboard({
      getData: (format) => format === 'text/plain' ? 'data:image/png;base64,abc123' : '',
    }),
    () => 456,
  );

  assert(pasted, 'data URL image should be detected');
  assertEqual(pasted.name, 'pasted-image-456.png', 'generated name');
  assertEqual(pasted.dataUrl, 'data:image/png;base64,abc123', 'data URL');
});

test('keeps non-image files out of pasted image candidates', () => {
  const candidates = collectPastedImageFiles(
    clipboard({ files: [file('notes.txt', '')] as unknown as FileList }),
    () => 123,
  );

  assertEqual(candidates.length, 0, 'candidate count');
  assertEqual(getAllowedAttachmentMediaType('', 'notes.txt'), 'text/plain', 'text attachment type');
});

test('remote drafts keep originals, names and selection order at the exact native byte limit', async () => {
  const existing = new DraftAttachment(new Blob(['ok']), 'first.txt', 'text/plain');
  const files = [
    new File([new Uint8Array(REMOTE_ATTACHMENT_BYTES - 4)], 'long.PNG'),
    new File(['a'], 'one.txt'),
    new File(['b'], 'two.webp'),
  ];
  const next = await prepareRemoteAttachments([existing], files);
  assertEqual(next.length, 3, 'only newly selected files are returned');
  assertEqual(next[0].mediaType, 'image/png', 'image MIME fallback');
  for (const [i, item] of next.entries()) {
    assertEqual(await item.read(), files[i], 'original file is preserved');
    assertEqual(item.optimized, false, 'original file is not labelled compressed');
  }
  assert(remoteAttachmentsFit([existing, ...next]), 'exactly 8 MiB should fit');
  assert(!remoteAttachmentsFit([existing, ...next], [1]), 'another byte should fail');
  for (const item of [existing, ...next]) item.dispose();
});

test('remote file selection validates the whole batch before allocating an image decoder', async () => {
  const sized = (name: string, size: number) => ({name, type: '', size} as File);
  const large = sized('long.png', REMOTE_ATTACHMENT_BYTES + 1);
  async function rejected(files: File[], key: string, imagesOnly = false) {
    try { await prepareRemoteAttachments([], files, imagesOnly); }
    catch (error) {
      assert(error instanceof RemoteAttachmentError, 'expected a localized attachment error');
      assertEqual(error.key, 'remote.' + key, 'attachment error');
      return;
    }
    throw new Error('selection should have failed');
  }
  await rejected(Array(9).fill(large), 'attachmentLimit');
  await rejected([large, sized('notes.pdf', 1)], 'attachmentUnsupported', true);
  await rejected([large, sized('empty.png', 0)], 'attachmentEmpty');
  await rejected([large, sized('big.pdf', REMOTE_ATTACHMENT_BYTES)], 'attachmentLimit');
  await rejected([sized('animated.gif', REMOTE_ATTACHMENT_BYTES + 1)], 'attachmentLimit');
  await rejected([sized('huge.png', 32 * 1024 * 1024 + 1)], 'attachmentImageLimit');
});

async function run(): Promise<void> {
  for (const { name, fn } of tests) {
    try {
      await fn();
      console.log(`ok - ${name}`);
    } catch (error) {
      console.error(`not ok - ${name}`);
      throw error;
    }
  }
}

void run();
