import { useLayoutEffect, useRef, useSyncExternalStore, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { ChevronUp, Layers3 } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { MobileDialog } from '../remote/MobileChatShell';
import './fleet.css';

const narrowScreen = () => matchMedia('(max-width: 767px)');
const subscribe = (notify: () => void) => {
  const query = narrowScreen();
  query.addEventListener('change', notify);
  return () => query.removeEventListener('change', notify);
};
export const useNarrowDock = () => useSyncExternalStore(subscribe, () => narrowScreen().matches);

export function ChatWorkspaceDock({ host, title, onClose, children, focusOnOpen = true, worker = false }: {
  host: HTMLElement; title: string; onClose: () => void; children: ReactNode; focusOnOpen?: boolean; worker?: boolean;
}) {
  const { t } = useTranslation();
  const narrow = useNarrowDock();
  const closeButton = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (narrow || !focusOnOpen) return;
    const previous = document.activeElement;
    closeButton.current?.focus({preventScroll:true});
    return () => { if (previous instanceof HTMLElement && previous.isConnected) previous.focus({preventScroll:true}); };
  }, [narrow, focusOnOpen]);
  return createPortal(narrow
    ? <MobileDialog title={title} onClose={onClose}><div className="chat-dock-body">{children}</div></MobileDialog>
    : <section data-testid={worker ? 'chat-worker-capsule' : 'fleet-dock'} data-theme-surface="overlay" aria-label={title} className="chat-workspace-capsule pointer-events-auto absolute right-0 top-0 flex max-h-full w-[min(30rem,100%)] flex-col overflow-hidden rounded-2xl border border-border/70 bg-surface-1 shadow-lg"
        onKeyDown={event => { if (!event.defaultPrevented && event.key === 'Escape') { event.stopPropagation(); onClose(); } }}>
        {!worker && <header className="flex min-h-10 shrink-0 items-center justify-between border-b border-border px-3">
          <h2 className="flex items-center gap-2 text-sm font-semibold"><Layers3 size={16} className="text-accent"/>{title}</h2>
          <button ref={closeButton} type="button" className="rounded-md p-2 hover:bg-surface-2" aria-label={t('common.close')} onClick={onClose}><ChevronUp size={16}/></button>
        </header>}<div className="min-h-0 overflow-y-auto">{children}</div>
      </section>, host);
}
