export const SHORT_STREAM_PRESENTATION_INTERVAL_MS = 50;
export const LONG_STREAM_PRESENTATION_INTERVAL_MS = 250;
export const LONG_STREAM_THRESHOLD_CHARS = 16 * 1024;

/**
 * Markdown parsing is substantially more expensive than applying text deltas.
 * Keep short answers responsive while preventing long answers from scheduling
 * a full parser/highlighter pass on every animation frame.
 */
export function markdownPresentationInterval(contentLength: number): number {
  return contentLength >= LONG_STREAM_THRESHOLD_CHARS
    ? LONG_STREAM_PRESENTATION_INTERVAL_MS
    : SHORT_STREAM_PRESENTATION_INTERVAL_MS;
}

// Bound syntax-highlight DOM across both live and persisted documents.
export const MAX_HIGHLIGHT_DOCUMENT_CHARS = 16 * 1024;
export const MAX_HIGHLIGHT_CODE_CHARS = 8 * 1024;

// Only isolate closed root prose. Reference links and footnotes can be
// resolved by later definitions, and a blank line can occur inside fenced
// code, HTML, lists, quotes or display math. Keep such tails in one document.
const MIN_PROSE_CHUNK_CHARS = 2048;
function independentProse(block: string): boolean {
  // Only accept balanced, single-backtick identifiers. A double backtick
  // or fence can change how later lines are parsed.
  if (block.includes('``')) return false;
  // A direct web link with a simple label cannot be retargeted by a later
  // reference definition. Leave nested labels, escapes and custom citations
  // intact for the document parser. Single currency markers are inline text.
  const prose = block
    .replace(/`[\p{L}\p{N}_.:/-]+`/gu, 'code')
    .replace(/\[(?!\^|(?:cite|doc|file|url|source):)[^\[\]\\`\r\n]*\]\(https?:\/\/[^\s()\[\]<>\\]+\)/gi, 'link')
    .replace(/\$(?=[0-9])/g, 'USD');
  if (/[<\[\\`~$\r]/.test(prose)) return false;
  return prose.split('\n').every(line => /^[ \t]*$/.test(line) || (
    /^(?:[\p{L}\p{N}]|#{1,6} |[*_]{1,2}\p{L})/u.test(line)
    && !/^\d{1,9}[.)](?:[ \t]|$)/.test(line)
  ));
}

export class StreamingMarkdownChunks {
  private content = '';
  private closed: string[] = [];
  private chunkStart = 0;
  private paragraphStart = 0;
  private scanFrom = 0;
  private blocked = false;

  update(content: string): string[] {
    if (!content.startsWith(this.content)) {
      this.closed = [];
      this.chunkStart = this.paragraphStart = this.scanFrom = 0;
      this.blocked = false;
    }
    this.content = content;
    while (!this.blocked && content.length - this.chunkStart >= MIN_PROSE_CHUNK_CHARS) {
      const boundary = content.indexOf('\n\n', this.scanFrom);
      if (boundary < 0) {
        // The next delta may complete a delimiter started by the last byte.
        this.scanFrom = Math.max(this.paragraphStart, content.length - 1);
        break;
      }
      if (!independentProse(content.slice(this.paragraphStart, boundary))) {
        this.blocked = true;
        break;
      }
      this.paragraphStart = this.scanFrom = boundary + 2;
      if (this.paragraphStart - this.chunkStart >= MIN_PROSE_CHUNK_CHARS) {
        const chunk = content.slice(this.chunkStart, this.paragraphStart);
        // A substring can retain the entire answer as it was when the
        // paragraph closed. Detach each completed piece once, so the sum
        // of those retained prefixes cannot grow quadratically.
        this.closed.push(typeof structuredClone === 'function' ? structuredClone(chunk) : chunk);
        this.chunkStart = this.paragraphStart;
      }
    }
    return [...this.closed, content.slice(this.chunkStart)];
  }
}
