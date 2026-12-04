import { useLayoutEffect, useRef, useSyncExternalStore, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { Layers3, X } from 'lucide-react';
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

export function ChatWorkspaceDock({ host, title, onClose, children, focusOnOpen = true }: {
  host: HTMLElement; title: string; onClose: () => void; children: ReactNode; focusOnOpen?: boolean;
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
    : <aside data-testid="fleet-dock" aria-label={title} className="flex h-full w-[clamp(20rem,32vw,35rem)] shrink-0 flex-col border-l border-border bg-surface-0"
        onKeyDown={event => { if (!event.defaultPrevented && event.key === 'Escape') { event.stopPropagation(); onClose(); } }}>
        <header className="flex h-12 shrink-0 items-center justify-between border-b border-border px-4">
          <h2 className="flex items-center gap-2 text-sm font-semibold"><Layers3 size={16} className="text-accent"/>{title}</h2>
          <button ref={closeButton} type="button" className="rounded-md p-2 hover:bg-surface-2" aria-label={t('common.close')} onClick={onClose}><X size={16}/></button>
        </header><div className="min-h-0 flex-1 overflow-y-auto">{children}</div>
      </aside>, host);
}
