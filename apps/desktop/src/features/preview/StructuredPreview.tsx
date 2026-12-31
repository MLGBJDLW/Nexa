import { lazy, Suspense, useContext, useState, useMemo, useEffect, useRef, type CSSProperties } from 'react';
import { useTranslation } from '../../i18n';
import type * as api from '../../lib/api';
import { delimitedTable } from './delimited';
import { PreviewImage } from './PreviewImage';
import { isInlineFileReference, localFileReference } from './localFileReference';
import { WordPages, WordPageContext, paragraphStyle } from './WordPages';
import type { PreviewLocation } from './filePreviewContext';
type TranslateFn = ReturnType<typeof useTranslation>['t'];
export function createPreviewLabels(t: TranslateFn) {
  return {
    title: t('preview.title'),
    preview: t('preview.preview'),
    structured: t('preview.structured'),
    edit: t('preview.edit'),
    split: t('preview.split'),
    extracted: t('preview.extracted'),
    readOnly: t('preview.readOnly'),
    editable: t('preview.editable'),
    save: t('preview.save'),
    saved: t('preview.saved'),
    discard: t('preview.discard'),
    reload: t('preview.reload'),
    openExternal: t('preview.openExternal'),
    showFolder: t('preview.showFolder'),
    copyPath: t('preview.copyPath'),
    copied: t('preview.copied'),
    close: t('preview.close'),
    resizePanel: t('preview.resizePanel'),
    loading: t('preview.loading'),
    browserOpenFailed: t('browser.openFailed'),
    empty: t('preview.empty'),
    unsupported: t('preview.unsupported'),
    sheets: t('preview.sheets'),
    rows: t('preview.rows'),
    columns: t('preview.columns'),
    formula: t('preview.formula'),
    truncatedPreview: t('preview.truncatedPreview'),
    conflict: t('preview.conflict'),
    saveFailed: t('preview.saveFailed'),
    loadFailed: t('preview.loadFailed'),
    reindexFailed: t('preview.reindexFailed'),
    dirty: t('preview.dirty'),
    lines: t('preview.lines'),
    pages: t('preview.pages'),
    page: t('preview.page'),
    slide: (number: number) => t('citation.slide', { number }),
    speakerNotes: t('citation.speakerNotes'),
    pageBreak: t('preview.pageBreak'),
    zoomIn: t('preview.zoomIn'),
    zoomOut: t('preview.zoomOut'),
    resetZoom: t('preview.resetZoom'),
    source: t('preview.source'),
    encoding: t('preview.encoding'),
    discardPrompt: t('preview.discardPrompt'),
    agentEdit: t('preview.agentEdit'),
    selected: t('preview.selected'),
    chars: t('preview.chars'),
    lineRange: t('preview.lineRange'),
    agentInstructionPlaceholder: t('preview.agentInstructionPlaceholder'),
    askAgent: t('preview.askAgent'),
    copyRequest: t('preview.copyRequest'),
    requestCopied: t('preview.requestCopied'),
    agentRequestSent: t('preview.agentRequestSent'),
    agentAccessRequired: t('preview.agentAccessRequired'),
    saveBeforeAgent: t('preview.saveBeforeAgent'),
    selectionTooLarge: t('preview.selectionTooLarge'),
    selectionMapFailed: t('preview.selectionMapFailed'),
    quickRewrite: t('preview.quickRewrite'),
    quickShorten: t('preview.quickShorten'),
    quickFix: t('preview.quickFix'),
    quickTranslateZh: t('preview.quickTranslateZh'),
  };
}

export function TextPreview({ content }: { content: string }) {
  const lines = content.split('\n');
  return (
    <pre className="min-h-full overflow-auto px-4 py-3 text-xs leading-5 text-text-secondary">
      {lines.map((line, index) => (
        <div key={index} className="grid grid-cols-[3rem_minmax(0,1fr)] gap-3">
          <span className="select-none text-right text-text-tertiary/70">{index + 1}</span>
          <code className="whitespace-pre-wrap break-words font-mono">{line || ' '}</code>
        </div>
      ))}
    </pre>
  );
}

const RichMarkdownPreview = lazy(() => import('./MarkdownPreview'));

export function MarkdownPreview({ content }: { content: string }) {
  return (
    <Suspense fallback={<pre className="whitespace-pre-wrap break-words px-5 py-4 text-sm text-text-primary">{content}</pre>}>
      <RichMarkdownPreview content={content} />
    </Suspense>
  );
}

export type PreviewLabels = ReturnType<typeof createPreviewLabels>;

function isSafeCssColor(value: string | null | undefined): string | undefined {
  if (!value) return undefined;
  if (/^#[0-9a-fA-F]{6}$/.test(value)) return value;
  return undefined;
}

function highlightColor(value: string | null | undefined): string | undefined {
  if (!value) return undefined;
  const normalized = value.toLowerCase();
  const named: Record<string, string> = {
    yellow: 'rgba(250, 204, 21, 0.22)',
    green: 'rgba(34, 197, 94, 0.18)',
    cyan: 'rgba(34, 211, 238, 0.18)',
    magenta: 'rgba(217, 70, 239, 0.2)',
    blue: 'rgba(59, 130, 246, 0.18)',
    red: 'rgba(239, 68, 68, 0.18)',
    darkyellow: 'rgba(202, 138, 4, 0.24)',
    darkgreen: 'rgba(22, 101, 52, 0.28)',
    darkcyan: 'rgba(14, 116, 144, 0.28)',
    darkmagenta: 'rgba(134, 25, 143, 0.28)',
    darkblue: 'rgba(30, 64, 175, 0.28)',
    darkred: 'rgba(153, 27, 27, 0.28)',
    lightgray: 'rgba(148, 163, 184, 0.18)',
    darkgray: 'rgba(71, 85, 105, 0.28)',
  };
  return named[normalized] ?? isSafeCssColor(value);
}

function textAlignClass(alignment: string | null | undefined): string {
  switch (alignment) {
    case 'center':
      return 'text-center';
    case 'right':
    case 'end':
      return 'text-right';
    case 'both':
      return 'text-justify';
    default:
      return 'text-left';
  }
}

function runSizeClass(value: string | null | undefined): string {
  switch (value) {
    case 'small':
      return 'text-xs';
    case 'large':
      return 'text-base';
    case 'xlarge':
      return 'text-lg';
    default:
      return '';
  }
}

function DocumentImage({ image, assets }: {
  image: Pick<api.DocumentImageBlock, 'assetId' | 'alt' | 'width'>;
  assets: Map<string, api.PreviewAsset>;
}) {
  const { t } = useTranslation();
  const asset = assets.get(image.assetId);
  // Only render host-extracted files or inline raster data. Office links
  // must never cause an automatic request to an external site or device.
  if (!asset || !(/^data:image\/(?:png|jpeg|gif|webp);base64,/i.test(asset.path)
    || isInlineFileReference(localFileReference(asset.path)))) {
    return <span className="text-xs opacity-70">{image.alt ?? t('preview.unsupported')}</span>;
  }
  return <PreviewImage src={asset.path} alt={image.alt ?? t('preview.preview')}
    width={image.width} className="h-auto max-w-full object-contain" />;
}

function DocumentRuns({
  runs,
  assetMap,
  onOpenWebLink,
}: {
  runs: api.DocumentPreviewRun[];
  assetMap: Map<string, api.PreviewAsset>;
  onOpenWebLink: (url: string, title?: string) => void;
}) {
  const page = useContext(WordPageContext);
  return (
    <>
      {runs.map((run, index) => {
        if (run.inlineImage) return <DocumentImage key={index} assets={assetMap} image={run.inlineImage}/>;
        const href = run.hyperlink && /^https?:\/\//i.test(run.hyperlink) ? run.hyperlink : undefined;
        const vertical = run.verticalAlign === 'superscript' ? 'super' : run.verticalAlign === 'subscript' ? 'sub' : undefined;
        const style: CSSProperties = {
          color: isSafeCssColor(run.color),
          backgroundColor: highlightColor(run.backgroundColor),
          fontFamily: run.fontFamily && /^[\p{L}\p{N} ._-]{1,128}$/u.test(run.fontFamily) ? `"${run.fontFamily}"` : undefined,
          fontSize: run.fontPoints ? `${Math.min(run.fontPoints, 160) * (vertical ? 0.75 : 1)}pt` : undefined,
          verticalAlign: vertical,
          textDecorationLine: run.strike ? (run.underline || href ? 'underline line-through' : 'line-through') : undefined,
        };
        const className = [
          run.bold ? 'font-semibold' : '',
          run.italic ? 'italic' : '',
          run.underline || href ? 'underline underline-offset-2' : '',
          href ? 'text-accent' : '',
          runSizeClass(run.fontSize),
        ]
          .filter(Boolean)
          .join(' ');
        const text = run.pageField === 'PAGE' ? page.number : run.pageField === 'NUMPAGES' ? page.count : run.text || ' ';

        if (href) {
          return (
            <a
              key={`${index}-${run.text}`}
              href={href}
              onClick={(event) => {
                event.preventDefault();
                onOpenWebLink(href, run.text || undefined);
              }}
              className={className}
              style={style}
            >
              {text}
            </a>
          );
        }

        return (
          <span key={`${index}-${run.text}`} className={className} style={style}>
            {text}
          </span>
        );
      })}
    </>
  );
}

interface PdfPassageLines { first: number; last: number }

export function locatePdfPassage(preview: api.StructuredPreview | undefined | null, locator: PreviewLocation['locator']) {
  if (preview?.type !== 'document' || locator?.kind !== 'pdf' || !locator.extractedLineStart || !locator.extractedLineEnd) return null;
  const start = locator.extractedLineStart, end = locator.extractedLineEnd;
  const ranges = new Map<api.DocumentPreviewBlock, PdfPassageLines>();
  let page = 1;
  let hasStart = false, hasEnd = false, clipped = false;
  for (const block of preview.blocks) {
    if (block.type === 'pageBreak') page++;
    if (page > locator.page) break;
    if (page !== locator.page || block.type !== 'paragraph' || block.extractedLineStart == null || block.extractedLineEnd == null) continue;
    const first = Math.max(start, block.extractedLineStart), last = Math.min(end, block.extractedLineEnd);
    if (first > last) continue;
    ranges.set(block, { first, last });
    hasStart ||= first === start;
    hasEnd ||= last === end;
    if (last === block.extractedLineEnd) {
      // A clipped paragraph has an extra display line beyond its numbered source lines.
      const text = block.runs.map(run => run.text).join('');
      clipped ||= text.split('\n').length > block.extractedLineEnd - block.extractedLineStart + 1;
    }
  }
  return { ranges, complete: hasStart && hasEnd && !clipped };
}

function DocumentBlockView({
  block,
  assetMap,
  labels,
  onOpenWebLink,
  pdfLines,
}: {
  block: api.DocumentPreviewBlock;
  assetMap: Map<string, api.PreviewAsset>;
  labels: PreviewLabels;
  onOpenWebLink: (url: string, title?: string) => void;
  pdfLines?: PdfPassageLines;
}) {
  switch (block.type) {
    case 'slide':
      return <section className="space-y-3 py-3">
        <h3 className="text-lg font-semibold">{labels.slide(block.number)}</h3>
        <p className="whitespace-pre-wrap">{block.text}</p>
        {block.notes && <aside className="border-l-2 border-border px-3">
          <h4 className="text-xs font-medium text-text-secondary">{labels.speakerNotes}</h4>
          <p className="whitespace-pre-wrap">{block.notes}</p>
        </aside>}
      </section>;
    case 'heading': {
      const Tag = (`h${Math.min(Math.max(block.level, 1), 6)}`) as
        | 'h1'
        | 'h2'
        | 'h3'
        | 'h4'
        | 'h5'
        | 'h6';
      const headingClass =
        block.level <= 1
          ? 'mt-7 text-2xl font-semibold leading-tight'
          : block.level === 2
            ? 'mt-6 text-xl font-semibold leading-tight'
            : 'mt-5 text-base font-semibold leading-snug';
      return (
        <Tag data-docx-paragraph={block.sourceParagraph} style={paragraphStyle(block.format)} className={`${headingClass} first:mt-0 whitespace-pre-wrap ${textAlignClass(block.alignment)}`}>
          <DocumentRuns runs={block.runs} assetMap={assetMap} onOpenWebLink={onOpenWebLink} />
        </Tag>
      );
    }
    case 'paragraph':
      if (pdfLines && block.extractedLineStart != null) {
        const lines = block.runs.map(run => run.text).join('').split('\n');
        const from = pdfLines.first - block.extractedLineStart, to = pdfLines.last - block.extractedLineStart + 1;
        return <p className="my-3 whitespace-pre-wrap text-sm leading-7">
          {from > 0 && lines.slice(0, from).join('\n') + '\n'}
          <span data-pdf-line={pdfLines.first}>{lines.slice(from, to).join('\n')}</span>
          {to < lines.length && '\n' + lines.slice(to).join('\n')}
        </p>;
      }
      return (
        <p data-docx-paragraph={block.sourceParagraph} style={paragraphStyle(block.format)} className={`my-3 whitespace-pre-wrap text-sm leading-7 ${textAlignClass(block.alignment)}`}>
          <DocumentRuns runs={block.runs} assetMap={assetMap} onOpenWebLink={onOpenWebLink} />
        </p>
      );
    case 'list': {
      const ListTag = block.ordered ? 'ol' : 'ul';
      return (
        <ListTag
          className={`my-3 space-y-1 text-sm leading-7 ${
            block.ordered ? 'list-decimal' : 'list-disc'
          }`}
          style={{ paddingLeft: `${1.5 + block.level * 1.25}rem` }}
        >
          {block.items.map((item, index) => (
            <li key={index} data-docx-paragraph={item.sourceParagraph} style={paragraphStyle(item.format)} className="whitespace-pre-wrap">
              <DocumentRuns runs={item.runs} assetMap={assetMap} onOpenWebLink={onOpenWebLink} />
            </li>
          ))}
        </ListTag>
      );
    }
    case 'table': {
      const total = block.columns?.reduce((sum, w) => sum + w, 0) ?? 0;
      return (
        <div className="my-3 max-w-full overflow-x-auto">
          <table data-docx-table={block.sourceTable} className="w-full border-collapse text-sm"
            style={total ? { tableLayout: 'fixed', minWidth: Math.min((block.columns?.length ?? 0) * 78, 2400) } : undefined}>
            {total > 0 && <colgroup>{block.columns?.map((width, i) =>
              <col key={i} style={{ width: width ? `${100 * width / total}%` : undefined }}/> )}</colgroup>}
            <tbody>
              {block.rows.map((row, rowIndex) => (
                <tr key={rowIndex} data-docx-row={row.sourceRow} className="border-b border-border last:border-b-0">
                  {row.cells.map((cell, cellIndex) => {
                    const Cell = row.header ? 'th' : 'td';
                    return <Cell
                      key={cellIndex}
                      scope={row.header ? (cell.colSpan && cell.colSpan > 1 ? 'colgroup' : 'col') : undefined}
                      colSpan={cell.colSpan} rowSpan={cell.rowSpan}
                      style={{
                        backgroundColor: isSafeCssColor(cell.fill),
                        verticalAlign: cell.verticalAlign === 'center' ? 'middle' : cell.verticalAlign === 'bottom' ? 'bottom' : 'top',
                      }}
                      className="border border-[#b7bec7] px-2 py-1 text-left [overflow-wrap:anywhere] [&>p:first-child]:mt-0 [&>p:last-child]:mb-0"
                    >
                      {cell.blocks.length > 0 ? (
                        cell.blocks.map((child, childIndex) => (
                          <DocumentBlockView
                            key={childIndex}
                            block={child}
                            assetMap={assetMap}
                            labels={labels}
                            onOpenWebLink={onOpenWebLink}
                          />
                        ))
                      ) : (
                        <span className="text-text-tertiary"> </span>
                      )}
                    </Cell>;
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    }
    case 'image': {
      return (
        <figure data-docx-paragraph={block.sourceParagraph} className={`my-2 ${textAlignClass(block.alignment)}`}>
          <DocumentImage image={block} assets={assetMap}/>
        </figure>
      );
    }
    case 'pageBreak':
      return (
        <div className="my-7 flex items-center gap-3 text-[11px] uppercase tracking-wide text-text-tertiary">
          <span className="h-px flex-1 bg-border" />
          <span>{labels.pageBreak}</span>
          <span className="h-px flex-1 bg-border" />
        </div>
      );
    case 'unsupported':
      return (
        <div className="my-3 rounded-md border border-warning/30 bg-warning/10 px-3 py-2 text-xs text-warning">
          {block.message}
        </div>
      );
    default:
      return null;
  }
}

function markEvidenceLocations(primary: HTMLElement[], context: HTMLElement[]) {
  primary[0]?.scrollIntoView({ block: 'center', inline: 'center' });
  const groups = [
    { elements: primary, attribute: 'data-evidence-anchor', classes: ['ring-2', 'ring-accent/50'] },
    { elements: context.filter(element => !primary.includes(element)), attribute: 'data-evidence-context-anchor', classes: ['ring-1', 'ring-accent/30'] },
  ];
  for (const group of groups) for (const element of group.elements) {
    element.setAttribute(group.attribute, 'true');
    element.classList.add(...group.classes);
  }
  return () => { for (const group of groups) for (const element of group.elements) {
    element.removeAttribute(group.attribute);
    element.classList.remove(...group.classes);
  } };
}

function StructuredDocumentPreview({ preview, labels, onMouseUp, onOpenWebLink, locator }: {
  preview: api.DocumentStructuredPreview;
  labels: PreviewLabels;
  onMouseUp: () => void;
  onOpenWebLink: (url: string, title?: string) => void;
  locator?: PreviewLocation['locator'];
  focusText?: string;
}) {
  const { t } = useTranslation();
  const root = useRef<HTMLDivElement>(null);
  const [anchorMissing, setAnchorMissing] = useState(false);
  const assetMap = useMemo(() => new Map(preview.assets.map((asset) => [asset.id, asset])), [preview.assets]);
  const pdfPassage = useMemo(() => locatePdfPassage(preview, locator), [preview, locator]);
  const isWord = useMemo(() => preview.blocks.some(block => block.type === 'wordSection'), [preview.blocks]);
  const blockPages = useMemo(() => {
    let page = 1;
    return preview.blocks.map((block) => { if (block.type === 'slide') page = block.number; else if (block.type === 'pageBreak') page += 1; return page; });
  }, [preview.blocks]);
  useEffect(() => {
    if (!locator || !root.current) { setAnchorMissing(false); return; }
    let target: HTMLElement | undefined | null;
    let context: HTMLElement | null = null;
    if (locator.kind === 'pdf' || locator.kind === 'slide') {
      const page = locator.kind === 'pdf' ? locator.page : locator.slide;
      target = root.current.querySelector<HTMLElement>(`[data-preview-page="${page}"]`);
      if (pdfPassage) {
        const lines = Array.from(root.current.querySelectorAll<HTMLElement>('[data-pdf-line]'));
        setAnchorMissing(!pdfPassage.complete);
        return markEvidenceLocations(lines.length ? lines : target ? [target] : [], []);
      }
    } else if (locator.kind === 'document' && (isWord || locator.part === 'word/document.xml')) {
      const part = isWord ? `[data-word-part="${CSS.escape(locator.part)}"] ` : '';
      if (locator.table) {
        const table = root.current.querySelector<HTMLElement>(`${part}[data-docx-table="${locator.table}"]`);
        target = locator.row ? table?.querySelector<HTMLElement>(`:scope > tbody > [data-docx-row="${locator.row}"]`) : table;
        if (locator.contextRow) context = table?.querySelector<HTMLElement>(`:scope > tbody > [data-docx-row="${locator.contextRow}"]`) ?? null;
      }
      else {
        target = root.current.querySelector<HTMLElement>(`${part}[data-docx-paragraph="${locator.paragraph}"]`);
      }
    }
    setAnchorMissing(!target || (locator.kind === 'document' && Boolean(locator.contextRow) && !context));
    if (!target) return;
    return markEvidenceLocations([target], context ? [context] : []);
  }, [locator, preview, pdfPassage, isWord]);
  return (
    <div ref={root} data-testid="file-preview-structured-document" className="h-full overflow-auto bg-surface-0 px-4 py-5" onMouseUp={onMouseUp}>
      {anchorMissing && <p role="status" className="mb-3 text-xs text-warning">{t('citation.previewLocationMissing')}</p>}
      {isWord ? <WordPages blocks={preview.blocks} pageLabel={labels.page}
        render={(block, index) => <DocumentBlockView key={index} block={block} assetMap={assetMap}
          labels={labels} onOpenWebLink={onOpenWebLink} />} /> :
      <article className="mx-auto min-h-full max-w-[900px] rounded-md border border-border/70 bg-surface-1 px-6 py-6 text-text-primary shadow-[0_18px_45px_rgba(0,0,0,0.18)] sm:px-8 sm:py-7">
        {preview.blocks.map((block, index) => <div key={index} data-preview-page={blockPages[index]}>
          <DocumentBlockView block={block} assetMap={assetMap} labels={labels} onOpenWebLink={onOpenWebLink} pdfLines={pdfPassage?.ranges.get(block)} />
        </div>)}
      </article>}
    </div>
  );
}

const SlideDeck = lazy(() => import('./SlideDeck'));
const WorkbookPreview = lazy(() => import('./WorkbookPreview'));

export function hasDelimitedTable(source: api.FilePreview) {
  return !source.truncated && !!source.content && /\.(csv|tsv)$/i.test(source.displayName);
}

export function DelimitedPreview({ source, text, labels, onMouseUp }: {
  source: api.FilePreview; text: string; labels: PreviewLabels; onMouseUp: () => void;
}) {
  const windowAt = useMemo(() => delimitedTable(text, source.displayName), [text, source.displayName]);
  const first = useMemo(() => windowAt?.(), [windowAt]);
  if (!first || !windowAt) return <div className="h-full overflow-auto" onMouseUp={onMouseUp}><TextPreview content={text}/></div>;
  return <Suspense fallback={<p role="status">{labels.loading}</p>}>
    <WorkbookPreview preview={first} source={source} labels={labels} onMouseUp={onMouseUp}
      loadSheetWindow={async ([, row, column]) => ({ ...source, structuredPreview: windowAt(row, column) })}/>
  </Suspense>;
}

export function StructuredPreviewRenderer({
  preview,
  labels,
  onMouseUp,
  onOpenWebLink,
  locator,
  focusText,
  source,
  loadSheetWindow,
  loadSlide,
}: {
  preview: api.StructuredPreview;
  source?: Pick<api.FilePreview, 'path' | 'hash'>;
  loadSheetWindow?: (window: api.WorkbookWindow) => Promise<api.FilePreview>;
  loadSlide?: (page: number) => Promise<api.FilePreview>;
  labels: PreviewLabels;
  onMouseUp: () => void;
  onOpenWebLink: (url: string, title?: string) => void;
  locator?: PreviewLocation['locator'];
  focusText?: string;
}) {
  if (preview.type === 'workbook') {
    return <Suspense fallback={<p role="status">{labels.loading}</p>}>
      <WorkbookPreview key={source ? JSON.stringify([source.path, source.hash]) : undefined}
        preview={preview} source={source} loadSheetWindow={loadSheetWindow}
        locator={locator} labels={labels} onMouseUp={onMouseUp} />
    </Suspense>;
  }
  if (preview.blocks[0]?.type === 'slide' && preview.blocks[0].slideCount) {
    return <Suspense fallback={<p role="status" className="p-4">{labels.loading}</p>}>
      <SlideDeck key={source ? JSON.stringify([source.path, source.hash, preview.blocks[0].number]) : undefined}
        preview={preview} source={source} labels={labels} locator={locator} loadSlide={loadSlide} onMouseUp={onMouseUp} />
    </Suspense>;
  }
  return (
    <StructuredDocumentPreview
      preview={preview}
      locator={locator}
      focusText={focusText}
      labels={labels}
      onMouseUp={onMouseUp}
      onOpenWebLink={onOpenWebLink}
    />
  );
}
