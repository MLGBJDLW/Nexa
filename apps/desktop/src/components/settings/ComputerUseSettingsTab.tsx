import { ArrowUpRight, AudioLines, Globe2, MessagesSquare, Mic, PawPrint, Radio, ShieldCheck, Smartphone } from 'lucide-react';
import { Link } from 'react-router';
import { useTranslation } from '../../i18n';
import type { AgentConfig, AppConfig } from '../../types/conversation';
import { ComputerUseGlyph } from '../ComputerUseGlyph';
import { ComputerUseModePicker } from './ComputerUseModePicker';
import { Section } from './SettingsSection';
import { ComputerUsePreferences } from '../../features/computerUse/ComputerUsePreferences';

export function ComputerUseSettingsTab({ config, connections, busy, onSave, chatId }: {
  connections: AgentConfig[];
  config: AppConfig; busy: boolean; onSave: (mode: NonNullable<AppConfig['computerUseMode']>) => Promise<void>; chatId?: string;
}) {
  const { t } = useTranslation();
  const chat = chatId ? `/chat/${encodeURIComponent(chatId)}` : '/chat';
  const fast = config.computerUseMode === 'fast';
  const policy = config.toolApprovalMode === 'deny_all' ? t('settings.toolApprovalDenyAll')
    : config.toolApprovalMode === 'allow_all' ? t('settings.toolApprovalAllowAll') : t('settings.toolApprovalAsk');
  return <Section icon={<ComputerUseGlyph fast={fast}/>}
    title={t('settings.computerUse')} description={t('settings.computerUseHint')} surface="computer-use">
    <ComputerUseModePicker mode={config.computerUseMode} disabled={busy} onChange={mode => void onSave(mode)}/>
    {fast && <>
      <button type="button" onClick={()=>window.dispatchEvent(new Event('nexa:open-computer-use'))}
        className="mt-3 inline-flex min-h-10 items-center gap-2 rounded-lg bg-accent px-4 text-sm font-medium text-white hover:opacity-90">
        <ComputerUseGlyph fast={fast}/>{t('settings.computerUseOpen')}
      </button>
      <ComputerUsePreferences connections={connections} petEnabled={!!config.companion?.enabled}/>
    </>}
    <div className="mt-4 border-y border-border py-3">
      <Link to="/settings?tab=appearance&surface=tool-approvals" className="flex items-center gap-2 rounded-md text-sm font-medium text-text-primary hover:text-accent">
        <ShieldCheck size={16} aria-hidden/>{t('settings.toolApproval')}
        <span className="ml-auto text-xs text-text-secondary">{policy}</span><ArrowUpRight size={14} aria-hidden/>
      </Link>
      <p className="mt-1.5 text-xs leading-5 text-text-secondary">{t('settings.computerUseSafety')}</p>
    </div>
    <nav className="mt-2 grid gap-x-3 sm:grid-cols-2" aria-label={t('settings.computerUse')}>
      {[
        { icon: MessagesSquare, label: t('nav.chat'), to: chat },
        { icon: Globe2, label: t('browser.title'), to: chat, state: { pendingChatAction: 'browser' } },
        { icon: Radio, label: t('live.title'), to: '/live', state: { computerUse: true } },
        { icon: Mic, label: t('settings.speechToText'), to: '/settings?tab=providers&surface=speech-to-text' },
        { icon: AudioLines, label: t('live.duplexModels'), to: '/settings?tab=providers&duplex=setup', state: { duplexChatId: chatId, computerUseChatId: chatId } },
        { icon: PawPrint, label: t('companion.title'), to: '/settings?tab=appearance&surface=companion' },
        { icon: Smartphone, label: t('remote.title'), to: '/remote' },
      ].filter(link => !fast || [Mic, PawPrint, Smartphone].includes(link.icon)).map(({ icon: Icon, label, to, state }) => <Link key={label} to={to} state={state}
        className="flex min-h-11 items-center gap-2 rounded-md px-2 text-sm text-text-secondary hover:bg-surface-2 hover:text-text-primary">
        <Icon size={16} aria-hidden/>{label}<ArrowUpRight className="ml-auto shrink-0 text-text-tertiary" size={14} aria-hidden/>
      </Link>)}
    </nav>
  </Section>;
}
