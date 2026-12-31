import { NativeError, nativeErrorDetail } from './nativeError';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Download, Loader2, X } from 'lucide-react';
import { FilePreviewContext } from '../preview/filePreviewContext';
import type { PreviewLocation } from '../preview/filePreviewContext';
import type { EvidenceRef, EvidenceContext, DocumentOutline } from '../../types/evidence';
import { EvidenceReader } from '../preview/EvidenceReader';
import { DelimitedPreview, hasDelimitedTable, StructuredPreviewRenderer, createPreviewLabels, locatePdfPassage } from '../preview/StructuredPreview';
import { StreamingMarkdown } from '../../components/chat/StreamingMarkdown';
import { HtmlPreviewFrame } from '../../components/chat/HtmlPreviewFrame';
import type { FilePreview, getEvidenceCard } from '../../lib/api';
import { useTranslation } from '../../i18n';
import type { RemoteChatClient } from './remoteClient';
import { remoteButton } from './remoteUi';

function TextPassage({ content, start, end }: { content: string; start: number; end: number }) {
  const { t } = useTranslation();
  const selected = useRef<HTMLElement>(null);
  const lines = useMemo(() => content.split('\n'), [content]);
  useEffect(() => { selected.current?.scrollIntoView({ block: 'center' }); }, [content, start, end]);
  return <>
    {end > lines.length && <p role="status">{t('citation.previewLocationMissing')}</p>}
    <pre className="whitespace-pre-wrap break-words text-xs">{lines.slice(0, start - 1).join('\n')}{start > 1 && start <= lines.length && '\n'}
      {start <= lines.length && <mark ref={selected} className="bg-accent/15 text-inherit">{lines.slice(start - 1, end).join('\n') || ' '}</mark>}
      {end < lines.length && '\n'}{lines.slice(end).join('\n')}</pre>
  </>;
}

export function RemotePreviewProvider({ client, children, pocketOriginals = false }: { client: RemoteChatClient; children: ReactNode; pocketOriginals?: boolean }) {
  const { t } = useTranslation();
  const [path, setPath] = useState('');
  const [preview, setPreview] = useState<FilePreview | null>(null);
  const [media, setMedia] = useState('');
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  const [evidenceRef, setEvidenceRef] = useState<EvidenceRef | null>(null);
  const [previewLocation, setPreviewLocation] = useState<PreviewLocation | null>(null);
  const generation = useRef(0);
  const activePath = useRef('');
  const closePreview = useCallback(() => {
    generation.current++; activePath.current = '';
    setPath(''); setPreview(null); setMedia(''); setError(''); setLoading(false); setPreviewLocation(null); setEvidenceRef(null);
  }, []);
  useEffect(() => pocketOriginals ? client.subscribe(({event}) => {
    if (event === 'privacy:revoked' || (event === 'mobile:pocket-changed' && activePath.current.startsWith('pocket://'))) closePreview();
  }) : undefined, [client, closePreview, pocketOriginals]);
  useEffect(() => () => { generation.current++; }, []);
  const labels = useMemo(() => createPreviewLabels(t), [t]);
  const resolveFileUrl = useCallback((path: string) => client.rpc<string>('files.data', { path }), [client]);
  const createHtmlPreview = useCallback(async (html: string) => {
    if (client.createHtmlPreview) return client.createHtmlPreview(html);
    const path = await client.rpc<string>('preview.html', { html });
    return { url: new URL(path, client.state.endpoint!.url).href,
      release: () => { void client.rpc('preview.release', { id: path.split('/').pop() }).catch(() => {}); } };
  }, [client]);
  const openWebLink = useCallback((url: string) => {
    try { if (/^https?:$/.test(new URL(url).protocol)) window.open(url, '_blank', 'noopener,noreferrer'); } catch { /* Unsupported protocols never execute. */ }
  }, []);
  const openFilePreview = useCallback((path: string, position?: PreviewLocation) => {
    if (path.startsWith('pocket://') && !pocketOriginals) return;
    const mine = ++generation.current;
    activePath.current = path;
    setPath(path); setPreview(null); setMedia(''); setError(''); setLoading(true);
    const params = { path, ...(position?.expectedHash ? { verifyContentHash: true } : {}) };
    const locator = position?.locator;
    const anchor = locator?.kind === 'text' ? { startLine: locator.lineStart }
      : locator?.kind === 'slide' ? { focusSlide: locator.slide } : undefined;
    const request = anchor ? client.rpc<FilePreview>('files.preview', { ...params, ...anchor }).catch(error => {
      if (!Object.keys(anchor).some(field => String(error).includes(field))) throw error;
      return client.rpc<FilePreview>('files.preview', params);
    }) : client.rpc<FilePreview>('files.preview', params);
    void request.then(async next => {
      if (mine !== generation.current) return;
      const changed = Boolean(position?.expectedHash && position.expectedHash !== next.hash);
      if (path.startsWith('pocket://') && (next.path !== path || changed)) throw new Error('The offline original was revoked.');
      if (changed) next.warning = t('citation.fileChanged');
      setPreviewLocation(changed ? null : position ?? null);
      setPreview(next);
      const anchoredPdf = !changed && locatePdfPassage(next.structuredPreview, position?.locator)?.complete;
      if (['image', 'audio', 'video'].includes(next.kind) || (next.extension === '.pdf' && !anchoredPdf)) {
        const data = !changed && position?.expectedHash
          ? await client.rpc<string>('files.data', { path: next.path, expectedHash: position.expectedHash }).catch(error => {
            if (path.startsWith('pocket://') || !String(error).includes('expectedHash')) throw error;
            if (mine === generation.current) {
              setPreviewLocation(null);
              setPreview({ ...next, warning: t('citation.previewLocationMissing') });
            }
            return resolveFileUrl(next.path);
          }) : await resolveFileUrl(next.path);
        if (mine === generation.current) setMedia(data);
      }
    }).catch(error => { if (mine === generation.current) setError(nativeErrorDetail(error)); })
      .finally(() => { if (mine === generation.current) setLoading(false); });
  }, [client, resolveFileUrl, t, pocketOriginals]);
  const context = useMemo(() => ({ openFilePreview, openWebLink, createHtmlPreview, resolveFileUrl, remote:true, pocketOriginals, openEvidence: setEvidenceRef,
    loadEvidence:(chunkId: string, reference?: EvidenceRef) => client.rpc<Awaited<ReturnType<typeof getEvidenceCard>>>('evidence.get', { chunkId, reference }),
    loadEvidenceContext:(reference: EvidenceRef) => client.rpc<EvidenceContext>('evidence.context', { reference }),
    loadDocumentOutline:(reference: EvidenceRef, afterIndex?: number | null) => client.rpc<DocumentOutline>('evidence.outline', { reference, afterIndex }),
  }), [client, openFilePreview, openWebLink, createHtmlPreview, resolveFileUrl, pocketOriginals]);
  async function download() {
    if (!preview) return;
    try {
      if (client.exportFile) { await client.exportFile(preview.path); return; }
      const data = media || await resolveFileUrl(preview.path);
      const blob = await (await fetch(data)).blob(); const url = URL.createObjectURL(blob);
      const link = document.createElement('a'); link.href = url; link.download = preview.displayName; link.click();
      setTimeout(() => URL.revokeObjectURL(url), 30_000);
    } catch (error) { setError(nativeErrorDetail(error)); }
  }
  return <FilePreviewContext.Provider value={context}>{children}
    {path && <div className="fixed inset-0 z-50 flex flex-col bg-surface-0" role="dialog" aria-modal="true" aria-label={t('preview.title')}>
      <header className="flex shrink-0 items-center gap-2 border-b border-border p-3"><strong className="min-w-0 flex-1 truncate text-sm">{preview?.displayName || path}</strong>
        {!path.startsWith('pocket://') && <button className={remoteButton} onClick={() => void download()} disabled={!preview} aria-label={t('remote.download')}><Download size={16} /></button>}
        <button data-android-dismiss className={remoteButton} autoFocus onClick={closePreview} aria-label={t('common.close')}><X size={18} /></button>
      </header>
      <div className="min-h-0 flex-1 overflow-auto p-4">
        {loading && <Loader2 className="animate-spin" />}{error && <div role="alert" className="mb-4 text-sm text-danger">{client.nativeSpeech ? <NativeError detail={error}/> : error}</div>}
        {preview?.warning && <p className="mb-3 text-xs text-text-secondary">{preview.warning}</p>}
        {preview && (preview.content != null && previewLocation?.locator?.kind === 'text'
          ? <TextPassage content={preview.content} start={previewLocation.locator.lineStart - (preview.firstLine ?? 1) + 1} end={previewLocation.locator.lineEnd - (preview.firstLine ?? 1) + 1} />
          : path.startsWith('pocket://') && preview.content != null ? <pre className="whitespace-pre-wrap break-words text-xs">{preview.content}</pre>
          : ['.html', '.htm'].includes(preview.extension) && preview.content != null ? <HtmlPreviewFrame source={preview.content} />
          : preview.kind === 'image' && media ? <img src={media} alt={preview.displayName} className="mx-auto max-h-full max-w-full object-contain" />
          : preview.kind === 'audio' && media ? <audio src={media} controls onLoadedMetadata={(event) => { if (previewLocation?.locator?.kind === 'media') event.currentTarget.currentTime = previewLocation.locator.startMs / 1000; }} className="w-full" />
          : preview.kind === 'video' && media ? <video src={media} controls playsInline onLoadedMetadata={(event) => { if (previewLocation?.locator?.kind === 'media') event.currentTarget.currentTime = previewLocation.locator.startMs / 1000; }} className="max-w-full" />
          : preview.extension === '.pdf' && media ? <iframe src={`${media}${previewLocation?.locator?.kind === 'pdf' ? `#page=${previewLocation.locator.page}` : ''}`} sandbox="" title={preview.displayName} className="h-full min-h-[70vh] w-full border-0" />
          : hasDelimitedTable(preview) ? <DelimitedPreview key={preview.path} source={preview} text={preview.content ?? ''} labels={labels} onMouseUp={() => {}} />
          : preview.structuredPreview ? <StructuredPreviewRenderer preview={preview.structuredPreview} source={preview}
            loadSlide={focusSlide => client.rpc<FilePreview>('files.preview', {path: preview.path, verifyContentHash: true, focusSlide})}
            loadSheetWindow={sheetWindow => client.rpc<FilePreview>('files.preview', {path: preview.path, verifyContentHash: true, sheetWindow})}
            locator={previewLocation?.locator} focusText={previewLocation?.focusText} labels={labels} onMouseUp={() => {}} onOpenWebLink={openWebLink} />
          : preview.content != null ? <StreamingMarkdown content={preview.extension === '.md' || preview.extension === '.markdown' ? preview.content : `\n\`\`\`\`${preview.language || ''}\n${preview.content}\n\`\`\`\``} isStreaming={false} reduceMotion /> : <p>{t('preview.unsupported')}</p>)}
      </div>
    </div>}
    {evidenceRef && <EvidenceReader key={`${evidenceRef.blockId}:${evidenceRef.revision}`} reference={evidenceRef} onClose={() => setEvidenceRef(null)} />}
  </FilePreviewContext.Provider>;
}
