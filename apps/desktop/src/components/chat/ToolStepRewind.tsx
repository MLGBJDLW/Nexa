import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import { RotateCcw } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { previewToolStep, rewindToolStep, type ToolStep, type RewindPreview } from '../../lib/api';
import type { Conversation } from '../../types/conversation';
import { Modal } from '../ui/Modal';
import { Button } from '../ui/Button';

const ToolStepContext = createContext<((callId: string) => void) | null>(null);

export function ToolStepScope({ conversationId, turnId, onSelect, children }: {
  conversationId?: string | null;
  turnId?: string | null;
  onSelect: (step: ToolStep) => void;
  children: ReactNode;
}) {
  const select = useCallback((callId: string) => {
    if (conversationId && turnId) onSelect({ conversationId, turnId, callId });
  }, [conversationId, turnId, onSelect]);

  return (
    <ToolStepContext.Provider value={conversationId && turnId ? select : null}>
      {children}
    </ToolStepContext.Provider>
  );
}

export function RewindableTool({ callId, children }: { callId: string; children: ReactNode }) {
  const select = useContext(ToolStepContext);
  const { t } = useTranslation();
  if (!select || !callId) return <>{children}</>;
  return (
    <div className="flex min-w-0 items-start gap-1">
      <div className="min-w-0 flex-1">{children}</div>
      <button
        type="button"
        data-testid="rewind-tool-step"
        aria-label={t('chat.rewindStep')}
        title={t('chat.rewindStep')}
        className="mt-0.5 shrink-0 rounded p-1.5 text-text-tertiary hover:bg-surface-2 hover:text-accent focus-visible:ring-2 focus-visible:ring-accent"
        onClick={() => select(callId)}
      >
        <RotateCcw size={14} />
      </button>
    </div>
  );
}

export function ToolStepRewind({ step, onClose, onBranch }: {
  step: ToolStep;
  onClose: () => void;
  onBranch: (chat: Conversation) => void;
}) {
  const { t } = useTranslation();
  const [preview, setPreview] = useState<RewindPreview | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [revision, setRevision] = useState(0);
  const request = useRef<{ id: string; revision: string; files: boolean } | null>(null);
  const applying = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    let active = true;
    mounted.current = true;
    setPreview(null);
    setError('');
    void previewToolStep(step).then(value => { if (active) setPreview(value); })
      .catch(cause => { if (active) setError(String(cause)); });
    return () => {
      active = false;
      mounted.current = false;
    };
  }, [step, revision]);
  async function apply(files: boolean) {
    if (!preview || applying.current) return;
    applying.current = true;
    setBusy(true);
    setError('');
    try {
      if (request.current?.revision !== preview.revision || request.current.files !== files) {
        request.current = { id: crypto.randomUUID(), revision: preview.revision, files };
      }
      const chat = await rewindToolStep(step, preview.revision, request.current.id, files);
      if (files) {
        window.dispatchEvent(new CustomEvent('nexa:workspace-changed', {
          detail: { conversationId: step.conversationId },
        }));
      }
      if (mounted.current) {
        onClose();
        onBranch(chat);
      }
    } catch (cause) {
      if (mounted.current) setError(String(cause));
    } finally {
      applying.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  return <Modal open onClose={() => { if (!applying.current) onClose(); }} title={t('chat.rewindStep')}>
    <div className="space-y-3 text-sm">
      {preview && <>
        <p>{t('chat.rewindScope')}</p>
        {preview.recordedTrace && <p className="text-xs text-text-secondary">{t('chat.rewindTrace')}</p>}
        <p className="rounded-lg bg-surface-2 px-3 py-2 font-mono text-xs break-words">{preview.tools.join(' · ')}</p>
        {preview.tools.length > 1 && <p className="text-xs text-text-secondary">{t('chat.rewindBatch')}</p>}
        {preview.files.length > 0 && <div><p className="mb-1 font-medium">{t('chat.rewindFiles', { count: preview.files.length })}</p>
          <ul className="max-h-36 overflow-y-auto rounded-lg border border-border p-2 text-xs">{preview.files.map(path => <li className="break-all py-0.5" key={path}>{path}</li>)}</ul></div>}
        <p className="text-xs text-text-secondary">{t('chat.rewindExternal')}</p>
        {preview.untrackedCommands && <p className="text-xs text-warning">{t('chat.rewindUntracked')}</p>}
        {preview.issues.length > 0 && <ul role="alert" className="max-h-32 overflow-auto text-xs text-warning">{preview.issues.map(issue => <li key={issue}>{issue}</li>)}</ul>}
      </>}
      {!preview && !error && <p role="status">{t('common.loading')}</p>}
      {error && <p role="alert" className="break-words text-danger">{error}</p>}
      <div className="flex flex-wrap justify-end gap-2">
        <Button disabled={busy} variant="secondary" onClick={onClose}>{t('chat.cancel')}</Button>
        {error && <Button disabled={busy} variant="secondary" onClick={() => setRevision(value => value + 1)}>{t('common.retry')}</Button>}
        {preview && <Button disabled={busy} variant={preview.files.length && !preview.issues.length ? 'secondary' : 'primary'} onClick={() => void apply(false)}>{t('chat.rewindConversation')}</Button>}
        {preview && preview.files.length > 0 && <Button disabled={busy || preview.issues.length > 0} onClick={() => void apply(true)}>{t('chat.rewindWorkspace')}</Button>}
      </div>
    </div>
  </Modal>;
}
