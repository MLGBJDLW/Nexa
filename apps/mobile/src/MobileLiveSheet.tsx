import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { MobileDialog } from '../../desktop/src/features/remote/MobileChatShell';
import type { LiveTransport } from '../../desktop/src/features/live/liveTransport';
import { useTranslation } from '../../desktop/src/i18n';

const LiveWorkspace = lazy(() => import('../../desktop/src/features/live/LiveWorkspace').then(m => ({ default: m.LiveWorkspace })));

export function MobileLiveSheet({ open, initialObservation, transport, onClose, onDraft }: {
  initialObservation?: boolean;
  open: boolean; transport: LiveTransport; onClose: () => void; onDraft: (text: string) => void;
}) {
  const { t } = useTranslation();
  const capture = useRef<{active: boolean; canLeave?: boolean; native?: boolean; stop: () => Promise<void>} | null>(null);
  const [confirm, setConfirm] = useState(false);
  useEffect(() => { if (!open) setConfirm(false); }, [open]);
  useEffect(() => {
    if (!open || !transport.phoneMeetings) return;
    // Keep service-backed audio on screen for unlock. A video or ordinary
    // observation still belongs to the page and stops when the activity exits.
    const hide = () => { if (!capture.current?.native) onClose(); };
    window.addEventListener('nexa:activityStopped', hide);
    return () => window.removeEventListener('nexa:activityStopped', hide);
  }, [open, transport, onClose]);
  const close = () => {
    if (capture.current?.active) setConfirm(true);
    else onClose();
  };
  return <MobileDialog open={open} title="Nexa Live" onClose={close}>
    {open && <Suspense fallback={<p>{t('common.loading')}</p>}>
      <LiveWorkspace transport={transport} captureRef={capture} initialObservation={initialObservation}
        onSendToChat={text => { onDraft(text); onClose(); }} />
      <MobileDialog open={confirm} title={t('live.stop')} onClose={() => setConfirm(false)}>
        <div className="flex flex-wrap justify-end gap-3">
          <button type="button" className="min-h-11 rounded-xl border border-border px-4" onClick={() => setConfirm(false)}>{t('common.cancel')}</button>
          {capture.current?.canLeave && <button type="button" className="min-h-11 rounded-xl border border-accent/40 px-4 text-accent"
            onClick={() => { setConfirm(false); onClose(); }}>{t('live.phoneMinimize')}</button>}
          <button type="button" className="min-h-11 rounded-xl border border-danger/40 px-4 text-danger"
            onClick={() => { setConfirm(false); void capture.current?.stop(); }}>{t('live.stop')}</button>
        </div>
      </MobileDialog>
    </Suspense>}
  </MobileDialog>;
}
