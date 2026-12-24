import { Camera, ChevronRight, Globe2, Radio, Settings2 } from 'lucide-react';
import { useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { useTranslation } from '../../i18n';
import { useAppCommand, useAppCommands } from '../../lib/appCommands';
import type { AppConfig } from '../../types/conversation';
import { ComputerUseGlyph } from '../ComputerUseGlyph';
import { NexaPopover, NexaPopoverContent, NexaPopoverTrigger } from '../ui/overlay/Popover';

export function ComputerUseMenu({ mode, conversationId, onBrowser, inCall }: {
  mode: AppConfig['computerUseMode']; conversationId?: string | null; onBrowser?: () => void; inCall: boolean;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  const handoff = useRef(false);
  const commands = useAppCommands();
  const screen = commands.find(item => item.id === 'chat.screen' && item.enabled);
  const fast = mode === 'fast';
  const title = t('settings.computerUse');
  const modeName = t(fast ? 'settings.computerUseFast' : 'settings.computerUseStandard');
  useAppCommand({ id: 'chat.computerUse', label: 'settings.computerUse',
    keywords: 'computer use fast screen control browser 电脑操作 实时观察 浏览器', run: () => setOpen(true) });
  const actions = [
    { icon: Camera, label: t('settings.computerUseCapture'), run: screen?.run },
    { icon: Radio, label: t('live.title'), run: inCall ? undefined : () => window.dispatchEvent(new Event('nexa:open-live-observation')) },
    { icon: Globe2, label: t('browser.title'), run: onBrowser },
    { icon: Settings2, label: t('settings.title'), run: () => navigate('/settings?tab=computer_use', { state: { computerUseChatId: conversationId } }) },
  ];
  return <NexaPopover open={open} onOpenChange={setOpen}>
    <NexaPopoverTrigger asChild>
      <button type="button" title={`${title} · ${modeName}`} aria-label={title} data-testid="computer-use-toggle"
        className={`relative grid size-9 shrink-0 place-items-center rounded-md border transition-colors hover:bg-surface-3 ${fast ? 'border-accent/40 bg-accent/10 text-accent' : 'border-border/50 bg-surface-2/70 text-text-tertiary hover:text-text-primary'}`}>
        <ComputerUseGlyph fast={fast}/>
      </button>
    </NexaPopoverTrigger>
    <NexaPopoverContent side="bottom" align="end" aria-label={title} inert={!open} aria-hidden={!open}
      onCloseAutoFocus={event => {
        // An outgoing menu can stay mounted through its exit animation.
        // Do not steal focus back from the capture picker or Live panel.
        if (handoff.current) event.preventDefault();
        handoff.current = false;
      }}
      className="w-[min(19rem,calc(100vw-1.5rem))] rounded-xl border border-border bg-surface-1 p-1.5 text-text-primary shadow-xl">
      <div className="border-b border-border px-2.5 pb-2 pt-1.5">
        <div className="flex items-center justify-between gap-3 text-sm font-semibold">{title}<span className="text-xs font-medium text-accent">{modeName}</span></div>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t(fast ? 'settings.computerUseCost' : 'settings.computerUseStandardHint')}</p>
      </div>
      {actions.map(({ icon: Icon, label, run }) => <button key={label} type="button" disabled={!run}
        onClick={() => { handoff.current = true; setOpen(false); run?.(); }}
        className="flex min-h-10 w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left text-sm hover:bg-surface-2 disabled:opacity-45">
        <Icon size={15} className="shrink-0 text-text-secondary" aria-hidden/>{label}
        <ChevronRight size={14} className="ml-auto shrink-0 text-text-tertiary" aria-hidden/>
      </button>)}
    </NexaPopoverContent>
  </NexaPopover>;
}
