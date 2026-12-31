import { createContext, useMemo, type CSSProperties, type ReactNode } from 'react';
import type { DocumentParagraphFormat, DocumentPreviewBlock, DocumentSectionBlock } from '../../lib/api';

export const WordPageContext = createContext({ number: 1, count: 1 });

export function paragraphStyle(format?: DocumentParagraphFormat): CSSProperties | undefined {
  if (!format) return;
  const distance = (v?: number | null) => v == null ? undefined : Math.max(0, Math.min(v / 15, 320));
  const indent = (v?: number | null) => v == null ? undefined : `min(${distance(v)}px, 25%)`;
  const line = format.line && format.line > 0
    ? format.lineRule === 'exact' || format.lineRule === 'atLeast'
      ? `${Math.min(format.line / 20, 160)}pt`
      : Math.min(8, format.line / 240)
    : undefined;
  return {
    marginTop: distance(format.before) ?? 0, marginBottom: distance(format.after) ?? 0,
    marginInlineStart: indent(format.left), marginInlineEnd: indent(format.right),
    textIndent: format.firstLine == null ? undefined
      : `clamp(-25%, ${Math.max(-320, Math.min(320, format.firstLine / 15))}px, 25%)`,
    lineHeight: line,
  };
}

type PagePart = Extract<DocumentPreviewBlock, { type: 'wordPart' }>;

interface Page {
  section: DocumentSectionBlock;
  header?: PagePart;
  footer?: PagePart;
  body: DocumentPreviewBlock[];
}

// OOXML attaches section properties to the last paragraph or the end of
// the body. References (including first/even variants) inherit by section.
// Use saved page boundaries only, so reflow on a phone cannot move anchors.
function wordPages(blocks: DocumentPreviewBlock[]) {
  const pages: Page[] = [];
  const parts = new Map<string, PagePart>();
  for (const part of blocks) if (part.type === 'wordPart') parts.set(part.id, part);
  const inherited = new Map<string, string>();
  let pending: DocumentPreviewBlock[] = [];
  for (const section of blocks) {
    if (section.type === 'wordPart') continue;
    if (section.type !== 'wordSection') { pending.push(section); continue; }
    for (const [key, id] of Object.entries(section.parts)) inherited.set(key, id);
    const newPage = (first: boolean) => {
      const variant = first && section.titlePage ? 'first' : section.evenOdd && pages.length % 2 ? 'even' : 'default';
      const resolve = (key: string) => parts.get(inherited.get(key + ':' + variant) ?? '');
      const page: Page = { section, header: resolve('header'), footer: resolve('footer'), body: [] };
      pages.push(page);
      return page;
    };
    let current = section.continuous && pages.length ? pages[pages.length - 1] : newPage(true);
    for (const block of pending) {
      if (block.type === 'pageBreak') current = newPage(false);
      else current.body.push(block);
    }
    pending = [];
  }
  // Some producers omit the final sectPr. Keep all trailing content visible.
  if (pending.length && pages.length) {
    for (const block of pending) pages[pages.length - 1].body.push(block);
  }
  return pages;
}

export function WordPages({ blocks, pageLabel, render }: {
  blocks: DocumentPreviewBlock[];
  pageLabel: string;
  render: (block: DocumentPreviewBlock, index: number) => ReactNode;
}) {
  const pages = useMemo(() => wordPages(blocks), [blocks]);
  return <div className="space-y-5 [container-type:inline-size]">
    {pages.map(({ section, body, header, footer }, index) => {
      const width = Math.max(320, Math.min((section.width || 12240) / 15, 1680));
      const height = Math.max(240, Math.min((section.height || 15840) / 15, 2160));
      const [top, right, bottom, left] = section.margins ?? [1440, 1440, 1440, 1440];
      const inset = (v: number, limit: number) => `min(${v / 15}px, ${limit}cqw, ${width / 4}px)`;
      return <article key={index} data-preview-page={index + 1} aria-label={pageLabel + ' ' + (index + 1)}
        className="mx-auto flex min-w-0 flex-col bg-white text-[#17191c] shadow-md [overflow-wrap:anywhere] [color-scheme:light]"
        style={{
          maxWidth: width, minHeight: `min(${height}px, ${100 * height / width}cqw)`,
          padding: `${inset(top, 10)} ${inset(right, 9)} ${inset(bottom, 10)} ${inset(left, 9)}`,
          contentVisibility: 'auto', containIntrinsicSize: `auto ${height}px`,
        }}>
        <WordPageContext.Provider value={{number: index + 1, count: pages.length}}>
          {header && <header data-word-part={header.part} className="mb-4">{header.blocks.map(render)}</header>}
          <div data-word-part="word/document.xml" className="min-w-0 grow">{body.map(render)}</div>
          {footer && <footer data-word-part={footer.part} className="mt-4">{footer.blocks.map(render)}</footer>}
        </WordPageContext.Provider>
      </article>;
    })}
  </div>;
}
