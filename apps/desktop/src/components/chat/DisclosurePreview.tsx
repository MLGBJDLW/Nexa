import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Modal } from '../ui/Modal';
import { useTranslation } from '../../i18n';

export function DisclosurePreview({
  draft,
  model,
  review,
  onReview,
}: {
  draft: string;
  model?: string;
  review: boolean;
  onReview: (value: boolean) => void;
}) {
  const { t } = useTranslation();
  const [result, setResult] = useState<{ text: string; matches: number } | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const preview = async () => {
    setError('');
    setBusy(true);
    try {
      setResult(await invoke('preview_chat_disclosure', { text: draft }));
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <button
        type="button"
        className="rounded-md px-2 py-1 text-xs hover:bg-surface-2"
        disabled={busy || !draft.trim()}
        onClick={() => void preview()}
      >
        {t('evidence.previewDraft')}
      </button>
      {error && <span role="alert">{error}</span>}
      <Modal open={result !== null} onClose={() => setResult(null)} title={t('evidence.previewDraft')}>
        {result && (
          <div className="space-y-3 text-sm">
            <p className="text-text-secondary">{t('evidence.privacyPreviewScope')}</p>
            <p>
              {model} · {t('evidence.privacyMatches', { count: result.matches })}
            </p>
            <pre className="max-h-[55vh] overflow-auto whitespace-pre-wrap break-words rounded-md bg-surface-1 p-3">
              {result.text}
            </pre>
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={review} onChange={(e) => onReview(e.target.checked)} />
              {t('evidence.reviewRequest')}
            </label>
          </div>
        )}
      </Modal>
    </>
  );
}
