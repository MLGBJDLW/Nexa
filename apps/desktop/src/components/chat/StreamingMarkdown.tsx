import { memo, useLayoutEffect, useMemo, useRef } from 'react';
import type { Element, Root, RootContent } from 'hast';
import ReactMarkdown from './MathMarkdown';
import { SMALL_TEXT_BATCH, useStreamingPresentation } from '../../lib/useStreamingPresentation';
import { markdownProse } from '../../lib/markdownCodeProtection';
import { useFilePreview } from '../../features/preview/filePreviewContext';

import { useTranslation } from '../../i18n';
import type { CitationCardData } from '../../lib/citationParser';
import { buildEvidenceItemsFromContent } from '../../lib/evidenceItems';
import { MAX_HIGHLIGHT_DOCUMENT_CHARS, StreamingMarkdownChunks } from '../../lib/streaming/markdownPresentation';
import { CitationChip } from './EvidenceCard';
import {
  CitationContext,
  MarkdownRenderStateProvider,
  markdownComponents,
  markdownRemarkPlugins,
  pocketRehypePlugins,
  preprocessChatContent,
  rehypePlugins,
} from './markdownComponents';

export interface MarkdownCitationLookup {
  getCard: (id: string) => CitationCardData | undefined;
}

const EMPTY_CITATION_LOOKUP: MarkdownCitationLookup = {
  getCard: () => undefined,
};

interface MarkdownDocumentProps {
  content: string;
  citationLookup: MarkdownCitationLookup;
  isStreaming: boolean;
  revealTail: boolean;
}

// Only the newest prose leaf needs animated runs. Leave code, math, links
// and earlier blocks in the normal Markdown renderer.
function rehypeStreamingTail() {
  return (root: Root) => {
    let parent: Root | Element = root;
    while (parent.children.length) {
      const child: RootContent = parent.children[parent.children.length - 1];
      if (child.type === 'text' && parent.type === 'element' && child.value.trim()) {
        parent.children[parent.children.length - 1] = {
          type: 'element', tagName: 'nexa-stream-tail', properties: {}, children: [child],
        };
        return;
      }
      if (child.type !== 'element' || !/^(p|li|ul|ol|blockquote|em|strong|del|h[1-6])$/.test(child.tagName)) return;
      parent = child;
    }
  };
}

function StreamingTail({ children = '' }: { children?: string }) {
  const previous = useRef({ text: '', starts: [] as number[] });
  const prior = previous.current;
  const appended = children.length - prior.text.length;
  let starts = prior.starts;
  if (children !== prior.text) {
    // A restored block or a large catch-up batch should be readable immediately.
    starts = appended > 0 && appended <= SMALL_TEXT_BATCH && children.startsWith(prior.text)
      ? [...prior.starts.slice(-5), prior.text.length] : [];
  }
  useLayoutEffect(() => { previous.current = { text: children, starts }; }, [children, starts]);
  return <>{children.slice(0, starts[0] ?? children.length)}{starts.map((start, index) => (
    <span key={start} className="streaming-text-rise">{children.slice(start, starts[index + 1])}</span>
  ))}</>;
}

const livePlugins = [...rehypePlugins, rehypeStreamingTail];
const livePocketPlugins = [...pocketRehypePlugins, rehypeStreamingTail];
const liveComponents: typeof markdownComponents = { ...markdownComponents, 'nexa-stream-tail': StreamingTail };

const MarkdownChunk = memo(function MarkdownChunk({ content, pocket, revealTail }: {
  content: string; pocket: boolean; revealTail: boolean;
}) {
  const processed = useMemo(() => preprocessChatContent(content), [content]);
  const plugins = pocket ? pocketRehypePlugins : rehypePlugins;
  const streamingPlugins = pocket ? livePocketPlugins : livePlugins;
  return (
    <ReactMarkdown remarkPlugins={markdownRemarkPlugins} rehypePlugins={revealTail ? streamingPlugins : plugins}
      components={revealTail ? liveComponents : markdownComponents} urlTransform={url => url}>
      {processed}
    </ReactMarkdown>
  );
});

const MarkdownDocument = memo(function MarkdownDocument({
  content,
  citationLookup,
  isStreaming,
  revealTail,
}: MarkdownDocumentProps) {
  const { t } = useTranslation();
  const { pocketOriginals } = useFilePreview();
  const parser = useRef<StreamingMarkdownChunks | null>(null);
  const chunks = useMemo(() => {
    if (!isStreaming) {
      parser.current = null;
      return [content];
    }
    parser.current ??= new StreamingMarkdownChunks();
    return parser.current.update(content);
  }, [content, isStreaming]);
  // A separator can close a chunk in the same batch as its last visible
  // words. Keep their animation mounted until the next paragraph starts.
  const last = chunks.length - 1;
  const tail = revealTail && last > 0 && !/\S/.test(chunks[last]) ? last - 1 : last;
  const evidenceItems = useMemo(
    () => !content.includes('[cite:') ? [] : buildEvidenceItemsFromContent(
      markdownProse(content),
      citationLookup,
      (index) => t('chat.evidenceSourceLabel', { index: String(index) }),
    ),
    [citationLookup, content, t],
  );

  return (
    <>
      {evidenceItems.length > 0 && (
        <div className="mb-3 rounded-xl border border-border/70 bg-surface-1/70 px-2.5 py-2">
          <div className="mb-1 flex items-center justify-between gap-2">
            <span className="text-[11px] font-medium text-text-secondary">
              {t('chat.answerEvidence')}
            </span>
            <span className="text-[10px] text-text-tertiary">
              {t('chat.answerEvidenceSummary', { count: String(evidenceItems.length) })}
            </span>
          </div>
          <div className="flex flex-wrap gap-1.5">
            {evidenceItems.map((item) => (
              <CitationChip
                key={item.chunkId}
                chunkId={item.chunkId}
                displayText={item.displayText}
                card={item.card}
              />
            ))}
          </div>
        </div>
      )}
      <CitationContext.Provider value={citationLookup}>
        <MarkdownRenderStateProvider isStreaming={isStreaming} plainCode={content.length > MAX_HIGHLIGHT_DOCUMENT_CHARS}>
          <div
            className="prose-chat"
            data-testid="chat-markdown-document"
            data-markdown-source-chars={content.length}
          >
            {chunks.map((chunk, index) => (
              <MarkdownChunk key={index} content={chunk} pocket={Boolean(pocketOriginals)}
                revealTail={revealTail && index === tail} />
            ))}
          </div>
        </MarkdownRenderStateProvider>
      </CitationContext.Provider>
    </>
  );
});

export const StreamingMarkdown = memo(function StreamingMarkdown({
  content,
  isStreaming,
  liveAnswer = false,
  partial = false,
  citationLookup,
  reduceMotion,
}: {
  content: string;
  isStreaming: boolean;
  liveAnswer?: boolean;
  partial?: boolean;
  citationLookup?: MarkdownCitationLookup;
  reduceMotion: boolean;
}) {
  const presented = useStreamingPresentation(content, isStreaming, reduceMotion, liveAnswer && !partial);
  const effectiveCitationLookup = citationLookup ?? EMPTY_CITATION_LOOKUP;

  return (
    <div className="relative">
      <MarkdownDocument
        content={presented}
        citationLookup={effectiveCitationLookup}
        isStreaming={isStreaming || partial}
        revealTail={isStreaming && !reduceMotion}
      />
      {isStreaming && (
        <span className={`streaming-caret-overlay ${reduceMotion ? '' : 'animate-pulse'}`} />
      )}
    </div>
  );
});
