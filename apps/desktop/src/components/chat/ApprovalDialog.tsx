import { useCallback, useMemo, useRef, useState } from 'react';
import type { ApprovalDecisionValue, ApprovalRequest } from '../../types';
import { approveToolCall } from '../../lib/api';
import { useTranslation } from '../../i18n';
import { useRequestDeadline } from '../../lib/useRequestDeadline';
import { formatUserError } from '../../lib/userError';

interface ApprovalDialogProps {
  embedded?: boolean;
  request: ApprovalRequest | null;
  /** Called after the user clicks a button and the backend confirms. */
  onResolved?: (request: ApprovalRequest, decision: ApprovalDecisionValue) => void;
}

const RISK_COLOR: Record<ApprovalRequest['riskLevel'], string> = {
  low: 'bg-emerald-50 text-emerald-700 border-emerald-200',
  medium: 'bg-amber-50 text-amber-700 border-amber-200',
  high: 'bg-rose-50 text-rose-700 border-rose-200',
};

export function ApprovalDialog({ request, onResolved, embedded }: ApprovalDialogProps) {
  return request ? <PendingApproval key={request.id} embedded={embedded} request={request} onResolved={onResolved} /> : null;
}

function PendingApproval({ request, onResolved, embedded }: ApprovalDialogProps & { request: ApprovalRequest }) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const inFlight = useRef(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const remaining = useRequestDeadline(request.expiresAt);
  const expired = remaining === 0;

  const preview = useMemo(() => request?.argumentsPreview ?? '', [request]);

  const decide = useCallback(
    async (decision: ApprovalDecisionValue) => {
      if (inFlight.current || expired) return;
      inFlight.current = true;
      setBusy(true);
      setSubmitError(null);
      try {
        await approveToolCall(request.id, decision);
        onResolved?.(request, decision);
        // The committed approvalResolved event removes the card. Do not offer
        // another submission while that authoritative acknowledgement arrives.
      } catch (err) {
        setSubmitError(formatUserError(t('chat.approvalSubmitFailed'), err));
        inFlight.current = false;
        setBusy(false);
      }
    },
    [request, expired, onResolved, t],
  );

  const nexaDesktop = request.toolName === 'nexa_desktop';
  const reusableWindowGrant = (request.targetKind === 'desktop_window_task'
    && ['computer_control', 'computer_observe'].includes(request.toolName))
    || (nexaDesktop && ['desktop_session_control', 'desktop_session_view'].includes(request.targetKind));
  const choices = request.choices ?? [];
  const oneShotOnly = choices.length > 0
    || request.targetKind === 'desktop_view_action'
    || request.targetKind === 'desktop_submission'
    || (!reusableWindowGrant && (request.toolName === 'computer_control' || request.targetKind === 'screen_disclosure'));
  const targetIsInternalScope = request.targetKind === 'desktop_action'
    || nexaDesktop
    || request.targetKind === 'screen_disclosure' || request.targetKind === 'external_agent_choice' || reusableWindowGrant;

  return (
    <div
      role="dialog"
      aria-modal={!embedded}
      aria-labelledby="approval-dialog-title"
      className={embedded?'relative max-h-64 overflow-auto':'fixed inset-0 z-50 flex items-center justify-center bg-black/40 backdrop-blur-sm'}
    >
      <div className="w-full max-w-lg rounded-xl bg-white shadow-xl dark:bg-zinc-900 dark:text-zinc-100">
        <div className="flex items-center gap-3 border-b border-zinc-200 px-5 py-4 dark:border-zinc-700">
          <span aria-hidden className="text-2xl">🛠</span>
          <h2 id="approval-dialog-title" className="flex-1 text-lg font-semibold">
            {nexaDesktop ? 'Nexa Mode' : request.toolName}
          </h2>
          <span
            className={`rounded-full border px-2 py-0.5 text-xs font-semibold ${RISK_COLOR[request.riskLevel]}`}
          >
            {request.riskLevel === 'high'
              ? t('chat.approvalRiskHigh')
              : request.riskLevel === 'medium'
                ? t('chat.approvalRiskMedium')
                : t('chat.approvalRiskLow')}
          </span>
        </div>

        <div className="space-y-3 px-5 py-4">
          <p className="text-sm text-zinc-700 dark:text-zinc-300">{request.reason}</p>
          {remaining !== null && <p role={expired ? 'status' : undefined} data-testid="approval-deadline" className="text-xs text-warning">{expired ? t('chat.approvalExpired') : t('chat.approvalExpiresIn', { seconds: String(remaining) })}</p>}
          {submitError && <p role="alert" data-testid="approval-submit-error" className="break-words text-sm text-danger">{submitError}</p>}
          {busy && !expired && <p role="status" className="text-xs text-text-secondary">{t('chat.approvalSubmitting')}</p>}
          {request.targetKind && request.targetValue && !targetIsInternalScope && (
            <div className="rounded-md border border-zinc-200 px-3 py-2 text-xs dark:border-zinc-700">
              <span className="font-medium text-zinc-600 dark:text-zinc-300">{request.targetKind}</span>
              <span className="ml-2 break-all font-mono text-zinc-500 dark:text-zinc-400">{request.targetValue}</span>
            </div>
          )}
          {request.checkpointPreview?.planned && (
            <div className="rounded-md border border-emerald-200 bg-emerald-50 px-3 py-2 text-xs text-emerald-800 dark:border-emerald-800 dark:bg-emerald-950/40 dark:text-emerald-200">
              <div className="font-semibold">{t('chat.approvalCheckpointSavedFirst')}</div>
              <div className="mt-1">{request.checkpointPreview.note}</div>
              {request.checkpointPreview.targetPaths.length > 0 && (
                <ul className="mt-1 list-inside list-disc space-y-0.5">
                  {request.checkpointPreview.targetPaths.map(path => (
                    <li key={path} className="break-all font-mono">{path}</li>
                  ))}
                </ul>
              )}
            </div>
          )}
          <details className="rounded-md border border-zinc-200 dark:border-zinc-700">
            <summary className="cursor-pointer select-none px-3 py-2 text-xs font-medium text-zinc-600 dark:text-zinc-400">
              {t('chat.approvalArguments')}
            </summary>
            <pre className="max-h-64 overflow-auto px-3 py-2 text-xs">
              <code>{preview}</code>
            </pre>
          </details>
        </div>

        <div className="flex flex-wrap items-center justify-end gap-2 border-t border-zinc-200 px-5 py-3 dark:border-zinc-700">
          <button
            type="button"
            disabled={busy || expired}
            onClick={() => decide('deny')}
            className="rounded-md border border-zinc-300 px-3 py-1.5 text-sm font-medium hover:bg-zinc-100 disabled:opacity-60 dark:border-zinc-600 dark:hover:bg-zinc-800"
          >
            {t('chat.approvalDeny')}
          </button>
          {!oneShotOnly && (
            <button
              type="button"
              disabled={busy || expired}
              onClick={() => decide('allow_session')}
              className="rounded-md border border-zinc-300 px-3 py-1.5 text-sm font-medium hover:bg-zinc-100 disabled:opacity-60 dark:border-zinc-600 dark:hover:bg-zinc-800"
            >
              {t('chat.approvalAllowSession')}
            </button>
          )}
          {choices.length > 0 ? choices.map((label, index) => <button
            key={index} type="button" disabled={busy || expired} onClick={() => decide(`select_option:${index}`)}
            className="rounded-md bg-accent px-3 py-1.5 text-sm font-medium text-white disabled:opacity-60"
          >{label}</button>) : <button
            type="button"
            disabled={busy || expired}
            onClick={() => decide('allow_once')}
            className="rounded-md bg-emerald-600 px-3 py-1.5 text-sm font-medium text-white hover:bg-emerald-700 disabled:opacity-60"
          >
            {t('chat.approvalAllowOnce')}
          </button>}
        </div>

        {!oneShotOnly && !reusableWindowGrant && (
        <div className="border-t border-zinc-200 px-5 py-2 text-xs text-zinc-500 dark:border-zinc-700 dark:text-zinc-400">
          <button
            type="button"
            onClick={() => setShowAdvanced(v => !v)}
            className="underline-offset-2 hover:underline"
          >
            {showAdvanced ? t('chat.approvalHideAdvanced') : t('chat.approvalAdvanced')}
          </button>
          {showAdvanced && (
            <div className="mt-2">
              <button
                type="button"
                disabled={busy || expired}
                onClick={() => decide('never')}
                className="rounded-md border border-rose-300 px-2 py-1 text-xs font-medium text-rose-700 hover:bg-rose-50 disabled:opacity-60 dark:border-rose-700 dark:text-rose-300 dark:hover:bg-rose-950"
              >
                {t('chat.approvalNeverAllowTarget')}
              </button>
            </div>
          )}
        </div>
        )}
      </div>
    </div>
  );
}

export default ApprovalDialog;
