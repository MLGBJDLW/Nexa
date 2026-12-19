import { useState, useCallback, useEffect } from 'react';
import { Bookmark, GitBranch, RotateCcw, Trash2 } from 'lucide-react';
import { toast } from 'sonner';
import { useTranslation } from '../../i18n';
import * as api from '../../lib/api';
import { useAppCommand } from '../../lib/appCommands';
import { parseAppDate } from '../../lib/dateTime';
import type { CheckpointHistory, Conversation } from '../../types/conversation';
import {
  NexaPopover,
  NexaPopoverContent,
  NexaPopoverTrigger,
} from '../ui/overlay';

/* ------------------------------------------------------------------ */
/*  Types                                                              */
/* ------------------------------------------------------------------ */

interface CheckpointMenuProps {
  conversationId: string;
  /** Called after a checkpoint is successfully restored */
  onRestore: () => void;
  onBranch?: (conversation: Conversation) => void;
}

/* ------------------------------------------------------------------ */
/*  Helpers                                                            */
/* ------------------------------------------------------------------ */

function formatDate(iso: string): string {
  try {
    const d = parseAppDate(iso);
    if (Number.isNaN(d.getTime())) return iso;
    return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
      + ' ' + d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
  } catch {
    return iso;
  }
}

/* ------------------------------------------------------------------ */
/*  Component                                                          */
/* ------------------------------------------------------------------ */

export function CheckpointMenu({ conversationId, onRestore, onBranch }: CheckpointMenuProps) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  useAppCommand({ id: 'chat.checkpoints', label: 'chat.checkpoints', keywords: '/checkpoints restore branch 检查点', run: () => setOpen(true) });
  const [history, setHistory] = useState<CheckpointHistory | null>(null);
  const [failed, setFailed] = useState(false);
  const [reload, setReload] = useState(0);
  const [confirmingId, setConfirmingId] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  /* ── Load checkpoints when dropdown opens ───────────────────────── */
  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setFailed(false);
    setHistory(null);
    setConfirmingId(null);
    void api.listCheckpoints(conversationId).then(
      (result) => { if (!cancelled) setHistory(result); },
      () => { if (!cancelled) setFailed(true); },
    );
    return () => { cancelled = true; };
  }, [conversationId, open, reload]);

  const closeMenu = useCallback((_restoreFocus = true) => {
    setOpen(false);
  }, []);

  /* ── Restore a checkpoint ───────────────────────────────────────── */
  const handleRestore = useCallback(async (checkpointId: string) => {
    setPending(true);
    try {
      await api.restoreCheckpoint(checkpointId);
      toast.success(t('chat.checkpointRestored'));
      closeMenu();
      onRestore();
    } catch (e) {
      toast.error(String(e));
    } finally {
      setPending(false);
    }
  }, [closeMenu, onRestore, t]);

  /* ── Delete a checkpoint ────────────────────────────────────────── */
  const handleDelete = useCallback(async (checkpointId: string) => {
    setPending(true);
    try {
      await api.deleteCheckpoint(checkpointId);
      setHistory(prev => prev && { ...prev, archives: prev.archives.filter(cp => cp.id !== checkpointId) });
    } catch (e) {
      toast.error(String(e));
    } finally {
      setPending(false);
    }
  }, []);

  const handleBranch = useCallback(async (checkpointId: string) => {
    if (!onBranch) return;
    setPending(true);
    try {
      const result = await api.branchCheckpoint(checkpointId);
      toast.success(t('chat.checkpointBranched'));
      closeMenu(false);
      onBranch(result.conversation);
    } catch (e) {
      toast.error(String(e));
    } finally {
      setPending(false);
    }
  }, [closeMenu, onBranch, t]);

  /* ── Render ─────────────────────────────────────────────────────── */
  return (
    <NexaPopover open={open} onOpenChange={setOpen}>
      {/* Trigger button */}
      <NexaPopoverTrigger asChild>
      <button
        type="button"
        data-testid="checkpoint-menu-trigger"
        aria-expanded={open}
        aria-haspopup="dialog"
        className="
          p-0.5 rounded hover:bg-surface-3 text-muted/60 hover:text-text-secondary
          transition-colors cursor-pointer
        "
        title={t('chat.checkpoints')}
      >
        <Bookmark size={12} />
      </button>
      </NexaPopoverTrigger>

      {/* Dropdown (opens upward since button is near bottom) */}
          <NexaPopoverContent
            data-testid="checkpoint-menu-panel"
            role="dialog"
            aria-modal="false"
            aria-label={t('chat.checkpoints')}
            tabIndex={-1}
            side="top"
            align="end"
            className="
              w-80 max-w-[calc(100vw-1rem)] max-h-80 overflow-y-auto
            "
          >
            {/* Header */}
            <div className="px-3 py-2 border-b border-border">
              <p className="text-xs font-medium text-text-secondary">
                {t('chat.checkpoints')}
              </p>
            </div>

            {/* Content */}
            {failed ? (
              <div role="alert" className="px-3 py-3 text-xs text-text-secondary">
                {t('chat.checkpointLoadFailed')}
                <button type="button" className="ml-2 text-accent hover:underline"
                  onClick={() => setReload(value => value + 1)}>{t('common.retry')}</button>
              </div>
            ) : !history ? (
              <div className="px-3 py-4 text-xs text-text-tertiary text-center">
                {t('common.loading')}
              </div>
            ) : (
              <>
                <p className="px-3 pt-2 text-xs font-medium text-text-secondary">{t('chat.checkpointArchives')}</p>
                {history.archives.length === 0 ? (
                  <div className="px-3 py-4 text-xs text-text-tertiary text-center">
                    {t('chat.noCheckpoints')}
                  </div>
                ) : (
                  <ul className="py-1">
                    {history.archives.map(cp => (
                      <li key={cp.id} className="px-3 py-2 hover:bg-surface-2 transition-colors">
                        {/* Checkpoint info */}
                        <div className="flex items-start justify-between gap-2">
                          <div className="min-w-0 flex-1">
                            <p className="text-xs text-text-primary truncate" title={cp.label}>
                              {cp.label}
                            </p>
                            <p className="text-[10px] text-text-tertiary mt-0.5">
                              {t('chat.messagesShort', { count: cp.messageCount })} · {formatDate(cp.createdAt)}
                            </p>
                            {cp.restoredAt && <p className="text-[10px] text-text-tertiary">{t('chat.checkpointRestored')}</p>}
                          </div>
                          <div className="flex items-center gap-1 shrink-0">
                            {onBranch && (
                              <button
                                type="button"
                                onClick={() => handleBranch(cp.id)}
                                disabled={pending}
                                className="p-1 rounded text-text-tertiary hover:text-accent hover:bg-accent/10 disabled:pointer-events-none disabled:opacity-50 transition-colors cursor-pointer"
                                title={t('chat.branchCheckpoint')}
                                aria-label={t('chat.branchCheckpoint')}
                              >
                                <GitBranch size={12} />
                              </button>
                            )}
                            {!cp.restoredAt && <button
                              type="button"
                              disabled={pending}
                              onClick={() => setConfirmingId(confirmingId === cp.id ? null : cp.id)}
                              className="p-1 rounded text-text-tertiary hover:text-accent hover:bg-accent/10 transition-colors cursor-pointer"
                              title={t('chat.restoreCheckpoint')}
                            >
                              <RotateCcw size={12} />
                            </button>}
                            <button
                              type="button"
                              disabled={pending}
                              onClick={() => handleDelete(cp.id)}
                              className="p-1 rounded text-text-tertiary hover:text-danger hover:bg-danger/10 transition-colors cursor-pointer"
                              title={t('chat.deleteCheckpoint')}
                            >
                              <Trash2 size={12} />
                            </button>
                          </div>
                        </div>

                        {/* Confirm restore */}
                        {confirmingId === cp.id && (
                          <div className="mt-1.5 p-2 bg-surface-2 rounded-md">
                            <p className="text-[10px] text-text-secondary mb-1.5">
                              {t('chat.confirmRestore')}
                            </p>
                            <div className="flex gap-1.5">
                              <button
                                type="button"
                                disabled={pending}
                                onClick={() => handleRestore(cp.id)}
                                className="px-2 py-0.5 rounded text-[10px] font-medium bg-accent text-white hover:bg-accent-hover transition-colors cursor-pointer"
                              >
                                {t('chat.restoreCheckpoint')}
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmingId(null)}
                                className="px-2 py-0.5 rounded text-[10px] font-medium bg-surface-3 text-text-secondary hover:bg-surface-3/80 transition-colors cursor-pointer"
                              >
                                {t('chat.cancel')}
                              </button>
                            </div>
                          </div>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
                {history.compactions.length > 0 && (
                  <section className="border-t border-border px-3 py-2" data-testid="checkpoint-compactions">
                    <p className="text-xs font-medium text-text-secondary">{t('chat.compactionHistory')}</p>
                    <p className="mt-1 text-[11px] text-text-tertiary">{t('chat.compactionHistoryHint')}</p>
                    <ul className="mt-2 space-y-1.5">
                      {history.compactions.map(item => (
                        <li key={item.generation} className="text-[11px] text-text-secondary">
                          <div className="flex items-center justify-between gap-2">
                            <span className="truncate" title={item.model}>{item.model}</span>
                            <time className="shrink-0 text-text-tertiary">{formatDate(item.createdAt)}</time>
                          </div>
                          <span className="tabular-nums">{t('chat.compactionTokens', {
                            before: item.tokensBefore.toLocaleString(), after: item.tokensAfter.toLocaleString(),
                          })}</span>
                        </li>
                      ))}
                    </ul>
                  </section>
                )}
                <p className="border-t border-border px-3 py-2 text-[11px] text-text-tertiary">{t('chat.checkpointRewindHint')}</p>
              </>
            )}
          </NexaPopoverContent>
    </NexaPopover>
  );
}
