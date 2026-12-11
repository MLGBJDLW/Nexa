import { useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ArrowUpRight, Radio } from 'lucide-react';
import { useTranslation } from '../../desktop/src/i18n';
import { RemoteChat } from '../../desktop/src/features/remote/RemoteChat';
import { Logo } from '../../desktop/src/components/Logo';
import { RemotePreviewProvider } from '../../desktop/src/features/remote/RemotePreviewProvider';
import { UserMarkdownImage } from '../../desktop/src/components/chat/UserMessageText';
import { PhoneFieldPhoto } from './PhoneFieldPhoto';
import { type MobileChatPresentation } from '../../desktop/src/features/remote/MobileChatShell';
import { LocalClient, type PhoneSettings } from './localClient';

import { localLiveTransport } from './localLiveTransport';
import { MobileLiveSheet } from './MobileLiveSheet';

const markReplyRead = (conversationId: string, runId: string) => invoke('mobile_local', {action: 'replyRead', input: {conversationId, runId}});

/** Both targets use the same ordered chat/replay/approval presentation. */
export function LocalChat({ openMeeting, onMeetingOpened, settings, presentation, overlayDraft = '', onOverlayDraftConsumed }: { openMeeting?: boolean; onMeetingOpened?: () => void; settings: PhoneSettings | null; presentation: MobileChatPresentation; overlayDraft?: string; onOverlayDraftConsumed?: () => void }) {
  const { t } = useTranslation();
  const [example, setExample] = useState('');
  const identity = JSON.stringify(settings);
  const label = t('remote.mobilePhone');
  const client = useMemo(() => new LocalClient(), [identity, label]);
  const transport = useMemo(() => localLiveTransport(client), [client]);
  const [panel, setPanel] = useState<'live' | null>(null);
  type Indicator = 'active' | 'stopped' | 'error' | null;
  const [indicator, setIndicator] = useState<Indicator>(null);
  useEffect(() => {
    if (openMeeting) { setPanel('live'); onMeetingOpened?.(); }
  }, [openMeeting, onMeetingOpened]);
  useEffect(() => {
    if (panel) return;
    let done = false;
    let timer: ReturnType<typeof setTimeout>;
    let reading = false;
    const refresh = async () => {
      clearTimeout(timer);
      if (reading || document.hidden || done) return;
      reading = true;
      const state = await invoke<Indicator>('mobile_meeting', {action:'indicator', input:{}}).catch(() => undefined);
      reading = false;
      if (done) return;
      if (state !== undefined) setIndicator(state);
      if ((state === 'active' || state === undefined) && !document.hidden) timer = setTimeout(refresh, 3000);
    };
    void refresh();
    document.addEventListener('visibilitychange', refresh);
    return () => { done = true; clearTimeout(timer); document.removeEventListener('visibilitychange', refresh); };
  }, [panel]);
  useEffect(() => { void client.start(); return () => client.close(); }, [client]);
  return <RemotePreviewProvider client={client} pocketOriginals><UserMarkdownImage.Provider value={PhoneFieldPhoto}><RemoteChat client={client} liveTransport={transport}
    onObserve={() => setPanel('live')} onConfigureDuplex={presentation.onConfigureDuplex ?? presentation.onConfigure} mobile={{ ...presentation, onReplyRead: markReplyRead }} initialDraft={overlayDraft || example} onDraftConsumed={() => { setExample(''); onOverlayDraftConsumed?.(); }} emptyState={
    <div className="mobile-empty"><div className="mobile-brand"><Logo size={44}/></div><h2>{t('remote.mobilePhoneTitle')}</h2>{settings ? <button className="mobile-example" onClick={() => setExample(t('remote.mobileExample'))}>{t('remote.mobileExample')}<ArrowUpRight size={16}/></button> : <button className="mobile-example" onClick={presentation.onConfigure}>{t('remote.mobileConfigure')}<ArrowUpRight size={16}/></button>}</div>
  }/>
  {indicator && !panel && <button type="button" className={'fixed left-1/2 z-20 flex min-h-11 max-w-[85vw] -translate-x-1/2 items-center gap-2 rounded-full px-4 text-sm font-medium text-white shadow-lg ' + (indicator === 'error' ? 'bg-danger' : 'bg-accent')}
    style={{top:'calc(var(--safe-top, 0px) + 52px)'}} onClick={() => setPanel('live')}>
    <Radio aria-hidden size={16}/><span role="status">{indicator === 'active' ? t('live.meetingBackground') :
      t('live.meeting') + ' · ' + t(indicator === 'error' ? 'common.error' : 'live.stopped')}</span></button>}
  <MobileLiveSheet open={panel === 'live'} transport={transport} onClose={() => setPanel(null)} onDraft={setExample}/>
  </UserMarkdownImage.Provider></RemotePreviewProvider>;
}
