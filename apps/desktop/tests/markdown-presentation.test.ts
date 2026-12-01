import {
  LONG_STREAM_PRESENTATION_INTERVAL_MS,
  LONG_STREAM_THRESHOLD_CHARS,
  SHORT_STREAM_PRESENTATION_INTERVAL_MS,
  markdownPresentationInterval,
  StreamingMarkdownChunks,
} from '../src/lib/streaming/markdownPresentation';

function assertEqual(actual: number, expected: number, message: string): void {
  if (actual !== expected) throw new Error(`${message}: expected ${expected}, received ${actual}`);
}

assertEqual(markdownPresentationInterval(0), SHORT_STREAM_PRESENTATION_INTERVAL_MS, 'empty stream');
assertEqual(
  markdownPresentationInterval(LONG_STREAM_THRESHOLD_CHARS - 1),
  SHORT_STREAM_PRESENTATION_INTERVAL_MS,
  'short stream boundary',
);
assertEqual(
  markdownPresentationInterval(LONG_STREAM_THRESHOLD_CHARS),
  LONG_STREAM_PRESENTATION_INTERVAL_MS,
  'long stream boundary',
);
assertEqual(
  markdownPresentationInterval(4 * LONG_STREAM_THRESHOLD_CHARS),
  LONG_STREAM_PRESENTATION_INTERVAL_MS,
  'large stream',
);

const paragraph = 'Paragraph text. '.repeat(180) + '\n\n';
const parser = new StreamingMarkdownChunks();
const question = '[elsewhere]\n\n[elsewhere]: https://example.com';
const code = '```md\nA blank line below\n\nNot a new paragraph\n```';
for (const tail of [question, code, '> Quoted\n\n> text', '$$\n\nx = 1\n$$', '1. First\n\n   Second']) {
  const chunks = parser.update(paragraph + tail);
  if (chunks[0] !== paragraph || chunks[1] !== tail) throw new Error('rich Markdown must retain its document context');
}
for (const prefix of ['Text containing [a reference]', '<div>', '1. List begins', '~~~md', '$$']) {
  const source = prefix + '\n\n' + paragraph + '[a reference]: https://example.com';
  if (parser.update(source)[0] !== source) throw new Error('unsafe root block was split');
}

const fresh = new StreamingMarkdownChunks();
fresh.update(paragraph.slice(0, -1));
if (fresh.update(paragraph + 'tail')[0] !== paragraph) throw new Error('missed a delimiter split over two deltas');
if (fresh.update('replacement')[0] !== 'replacement') throw new Error('a replacement retained stale blocks');

for (const prefix of ['Total: $12.50', '$20 per month', 'See [the guide](https://example.org/docs).', '\n\n\n']) {
  const stream = new StreamingMarkdownChunks();
  const text = prefix + '\n\n' + paragraph.repeat(28);
  let chunks: string[] = [];
  for (let end = 64; end < text.length; end += 64) stream.update(text.slice(0, end));
  chunks = stream.update(text + 'tail');
  if (chunks.length < 25 || chunks[chunks.length - 1] !== 'tail' || chunks.join('') !== text + 'tail') {
    throw new Error(`ordinary prose retained a completed prefix for ${prefix}`);
  }
}
const crossBlock = 'See [the guide][doc].\n\n' + paragraph.repeat(3) + '[doc]: https://example.org';
if (new StreamingMarkdownChunks().update(crossBlock)[0] !== crossBlock) throw new Error('reference links lost scope');

console.log('markdown presentation contracts passed');
