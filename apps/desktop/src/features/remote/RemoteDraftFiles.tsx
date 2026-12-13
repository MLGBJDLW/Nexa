import { FileText, Loader2, X } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { DraftImage } from '../../components/chat/DraftImage';
import { useTranslation } from '../../i18n';
import type { DraftAttachment } from '../../lib/draftAttachments';
import { prepareRemoteAttachments, RemoteAttachmentError } from '../../lib/remoteAttachments';

type Selection = { pending: true; name: string } | { pending: false; error: string };

/** The picker can close, or its conversation can be parked, while a photo is being encoded. */
export function useRemoteAttachmentPicker(owner: string, imagesOnly: boolean | undefined) {
  const { t } = useTranslation();
  const [selections, setSelections] = useState(new Map<string, Selection>());
  const active = useRef(new Map<string, symbol>());
  useEffect(() => () => active.current.clear(), []);
  function update(selection?: Selection, id = owner) {
    setSelections(previous => {
      if (!selection && !previous.has(id)) return previous;
      const next = new Map(previous);
      if (selection) next.set(id, selection);
      else next.delete(id);
      return next;
    });
  }
  async function add(files: File[], existing: DraftAttachment[], append: (items: DraftAttachment[]) => void) {
    if (!files.length || active.current.has(owner)) return;
    const token = Symbol();
    active.current.set(owner, token);
    update({ pending: true, name: files[0].name });
    try {
      const items = await prepareRemoteAttachments(existing, files, imagesOnly);
      if (active.current.get(owner) !== token) {
        for (const item of items) item.dispose();
        return;
      }
      append(items);
      update();
    } catch (error) {
      if (active.current.get(owner) === token) update({ pending: false, error: error instanceof RemoteAttachmentError
        ? t(error.key, { name: error.fileName }) : t('remote.attachmentImageFailed', { name: files[0].name }) });
    } finally {
      if (active.current.get(owner) === token) active.current.delete(owner);
    }
  }
  function cancel(id: string) {
    active.current.delete(id);
    update(undefined, id);
  }
  return { selection: selections.get(owner), add, cancel, dismiss: () => update(), busy: () => active.current.has(owner) };
}

function fileSize(size: number) {
  if (size < 1024) return size + ' B';
  return size < 1024 * 1024 ? Math.ceil(size / 1024) + ' KiB' : (size / 1024 / 1024).toFixed(1) + ' MiB';
}

export function RemoteDraftFiles({ items, selection, disabled, onRemove, onDismiss }: {
  items: DraftAttachment[];
  selection?: Selection;
  disabled: boolean;
  onRemove: (file: DraftAttachment) => void;
  onDismiss: () => void;
}) {
  const { t } = useTranslation();
  const strip = useRef<HTMLDivElement>(null);
  const last = items[items.length - 1];
  useLayoutEffect(() => {
    const node = strip.current;
    if (node && last) node.scrollLeft = node.scrollWidth;
  }, [last, selection?.pending]);
  if (!items.length && !selection) return null;
  return <div className="remote-draft-files" data-testid="remote-draft-files">
    <div className="remote-draft-strip" ref={strip} aria-live="polite" aria-relevant="additions removals">
      {items.map(item => <div key={item.id} className="remote-draft-file">
        {item.mediaType.startsWith('image/')
          ? <DraftImage attachment={item} zoomable alt={item.originalName} decoding="async" />
          : <span className="remote-draft-icon"><FileText size={21} aria-hidden /></span>}
        <span className="remote-draft-name" title={item.originalName}>
          <bdi>{item.originalName}</bdi>
          <small>{item.optimized && t('remote.attachmentOptimized') + ' · '}{fileSize(item.size)}</small>
        </span>
        <button type="button" aria-label={t('chat.removeAttachment')} aria-description={item.originalName}
          disabled={disabled} onClick={() => onRemove(item)}><X size={16} /></button>
      </div>)}
      {selection?.pending && <div className="remote-draft-file" role="status">
        <Loader2 size={18} className="animate-spin" aria-hidden />
        <span className="remote-draft-name"><bdi>{selection.name}</bdi><small>{t('remote.attachmentPreparing')}</small></span>
      </div>}
    </div>
    {selection && !selection.pending && <div className="remote-attachment-error" role="alert">
      <span>{selection.error}</span>
      <button type="button" aria-label={t('common.close')} onClick={onDismiss}><X size={16} /></button>
    </div>}
  </div>;
}
