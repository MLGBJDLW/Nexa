import { Hand, ShieldAlert, CheckCheck } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { useRequestDeadline } from '../../lib/useRequestDeadline';
import type { ApprovalDecisionValue } from '../../types/conversation';

type Request = {
  toolName: string;
  targetKind?: string;
  argumentsPreview: string;
  choices?: string[];
  expiresAt?: string | null;
};
const reasons = {
  submit: 'settings.controlReviewSubmit',
  close: 'settings.controlReviewClose',
  sensitive: 'settings.controlReviewSensitive',
  follow: 'settings.controlReviewFollow',
} as const;
const actions = {
  click: 'browser.actionClick', tap: 'browser.actionClick', click_node: 'browser.actionClick',
  long_click: 'browser.actionClick', type: 'browser.actionType', press: 'browser.actionPress',
  drag: 'browser.actionDrag', input: 'chat.computerUseInput',
} as const;

// Only closed, host-issued categories enter the review. Raw input values,
// URLs and window titles do not belong on the floating display or phone.
function readReview(request: Request) {
  if (request.toolName !== 'desktop_review' || request.choices?.length !== 2) return;
  try {
    const data = JSON.parse(request.argumentsPreview);
    if ((data.stage !== 'before' && data.stage !== 'after')
      || request.targetKind !== 'desktop_' + data.stage + '_review'
      || !Object.prototype.hasOwnProperty.call(reasons,data.reason)
      || !Object.prototype.hasOwnProperty.call(actions,data.action)) return;
    return {
      after:data.stage === 'after',
      reason:reasons[data.reason as keyof typeof reasons],
      action:actions[data.action as keyof typeof actions],
      frame:Number.isSafeInteger(data.frame) && data.frame > 0 ? String(data.frame) : undefined,
    };
  } catch { return; }
}

export function DesktopReview({request, disabled, onDecide}: {
  request:Request;
  disabled?:boolean;
  onDecide:(decision:ApprovalDecisionValue)=>void;
}) {
  const {t} = useTranslation();
  const remaining = useRequestDeadline(request.expiresAt);
  const review = readReview(request);
  const Icon = review?.after ? CheckCheck : ShieldAlert;
  return <section className="space-y-2" data-testid="desktop-review" data-stage={review?.after ? 'after' : 'before'}>
    <div className="flex flex-wrap items-center gap-2">
      <Icon className={review?.after ? 'text-accent' : 'text-warning'} size={18} aria-hidden/>
      <h3 className="text-sm font-semibold">{t(review?.after ? 'settings.controlAfter' : 'settings.controlBefore')}</h3>
      {review && <span className="text-xs text-text-secondary">{t(review.action)}{review.frame && ' · #'+review.frame}</span>}
    </div>
    {review ? <>
      <p className="text-sm">{t(review.reason)}</p>
      <p className="text-xs leading-5 text-text-secondary">{t(review.after ? 'settings.controlAfterHint' : 'settings.controlBeforeHint')}</p>
    </> : <p role="alert" className="text-xs text-danger">{t('settings.controlReviewInvalid')}</p>}
    {remaining !== null && <p className="text-xs text-text-secondary">
      {remaining === 0 ? t('chat.approvalExpired') : t('chat.approvalExpiresIn',{seconds:String(remaining)})}
    </p>}
    <div className="flex flex-wrap justify-end gap-2">
      <button type="button" className="inline-flex min-h-9 items-center gap-1.5 rounded-lg border border-border px-3 py-1.5 text-sm disabled:opacity-50"
        disabled={disabled || remaining === 0} onClick={() => onDecide(review ? 'select_option:1' : 'deny')}>
        <Hand size={15} aria-hidden/>{t('settings.controlTakeOver')}
      </button>
      {review && <button type="button" className="min-h-9 rounded-lg bg-accent px-3 py-1.5 text-sm font-medium text-white disabled:opacity-50"
        disabled={disabled || remaining === 0} onClick={() => onDecide('select_option:0')}>
        {t(review.after ? 'chat.decisionTrayContinue' : 'chat.approvalAllowOnce')}
      </button>}
    </div>
  </section>;
}
