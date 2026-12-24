import { useEffect, useRef } from 'react';
import { OverlayProvider } from '../components/ui/overlay/OverlayProvider';
import { X } from 'lucide-react';
import { useTranslation } from '../i18n';
import { Navigate, useLocation, useNavigate } from 'react-router';
import { LiveWorkspace } from '../features/live/LiveWorkspace';
import { desktopLiveTransport } from '../features/live/desktopLiveTransport';
export function LivePage({inline = false, onClose}: {inline?: boolean; onClose?: () => void}) {
  const {t} = useTranslation();
  const host = useRef<HTMLDivElement>(null);
  const dismiss = useRef(onClose);
  dismiss.current = onClose;
  useEffect(() => {
    if (!inline) return;
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const panel = host.current;
    panel?.showPopover?.();
    panel?.focus();
    function key(event: KeyboardEvent) { if (event.key === 'Escape' && !event.defaultPrevented) dismiss.current?.(); }
    window.addEventListener('keydown', key);
    return () => { window.removeEventListener('keydown', key); previous?.focus(); };
  }, [inline]);
  const navigate = useNavigate();
  const location = useLocation();
  if (location.pathname === '/live' && location.state?.duplex) {
    return <Navigate to="/chat" replace state={{ duplex: location.state.duplex }} />;
  }
  return <div ref={host} popover={inline ? 'manual' : undefined} tabIndex={inline ? -1 : undefined}
    role={inline ? 'region' : undefined} aria-label={inline ? t('live.title') : undefined}
    className={inline ? 'fixed inset-0 m-auto h-fit max-h-[85dvh] w-[min(94vw,58rem)] overflow-auto rounded-xl border border-border bg-surface-0 shadow-xl' : 'contents'}>
    {inline && <button className="sticky top-2 z-10 float-right mr-2 grid size-9 place-items-center rounded-full bg-surface-2" aria-label={t('common.close')} onClick={onClose}><X size={18}/></button>}
    <OverlayProvider local><LiveWorkspace transport={desktopLiveTransport} background={!inline && location.pathname !== '/live'}
    initialObservation={inline || location.state?.computerUse === true}
    onReturn={() => navigate('/live')} onSendToChat={initialMessage => {
      if (inline) {
        window.dispatchEvent(new CustomEvent('nexa:live-handoff', {detail: initialMessage}));
        onClose?.();
      } else navigate('/chat', { state: { initialMessage } });
    }}/></OverlayProvider>
  </div>;
}
