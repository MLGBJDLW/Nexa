import { useState } from 'react';
import { BookmarkPlus } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation } from '../../i18n';
import { useFilePreview } from '../preview/filePreviewContext';
import { activeCollection, collectEvidence } from '../../lib/evidenceCollections';
import type { EvidenceRef } from '../../types/evidence';
import { toast } from 'sonner';

interface PassageProps {
  documentId?: string;
  path?: string;
  quote?: string;
  anchor?: { sourceId?: string | null; documentHash?: string; page?: number };
}
export function CollectPassage({ documentId, path, quote, anchor }: PassageProps) {
  const { t } = useTranslation();
  const { openEvidence } = useFilePreview();
  const [busy, setBusy] = useState(false);
  const collect = async () => {
    const selected = quote?.trim() || window.getSelection()?.toString().trim() || '';
    const locate = (text: string) =>
      invoke<EvidenceRef | null>('resolve_collection_passage', {
        documentId: documentId ?? null,
        path: path ?? null,
        anchor: anchor ?? null,
        quote: text,
      });
    setBusy(true);
    try {
      const ref = await locate(selected);
      if (!ref) {
        // A quotation may straddle two indexed chunks. Open the canonical reader
        // so the user can choose the right passage without saving a guess.
        const first = selected && (await locate(''));
        if (first && openEvidence) openEvidence(first);
        else toast.error(t('evidence.unavailable'));
        return;
      }
      const id = activeCollection();
      if (id && selected) {
        await collectEvidence(id, ref);
        toast.success(t('common.success'));
      } else openEvidence?.(ref);
    } catch (cause) {
      toast.error(String(cause));
    } finally {
      setBusy(false);
    }
  };
  return (
    <button
      type="button"
      disabled={busy}
      aria-label={t('evidence.collect')}
      title={t('evidence.collect')}
      className="rounded-md p-2 text-text-secondary hover:bg-surface-2"
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => void collect()}
    >
      <BookmarkPlus size={16} />
    </button>
  );
}
