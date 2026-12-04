import { lazy, Suspense, useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ArrowUpRight } from 'lucide-react';
import { useTranslation } from '../../desktop/src/i18n';
import { RemoteChat } from '../../desktop/src/features/remote/RemoteChat';
import { Logo } from '../../desktop/src/components/Logo';
import { RemotePreviewProvider } from '../../desktop/src/features/remote/RemotePreviewProvider';
import { UserMarkdownImage } from '../../desktop/src/components/chat/UserMessageText';
import { PhoneFieldPhoto } from './PhoneFieldPhoto';
import { MobileDialog, type MobileChatPresentation } from '../../desktop/src/features/remote/MobileChatShell';
import { LocalClient, type PhoneSettings } from './localClient';

import { localLiveTransport } from './localLiveTransport';
const LiveWorkspace = lazy(() => import('../../desktop/src/features/live/LiveWorkspace').then(m => ({default:m.LiveWorkspace})));

const markReplyRead = (conversationId: string, runId: string) => invoke('mobile_local', {action: 'replyRead', input: {conversationId, runId}});

/** Both targets use the same ordered chat/replay/approval presentation. */
export function LocalChat({ settings, presentation, overlayDraft = '', onOverlayDraftConsumed }: { settings: PhoneSettings | null; presentation: MobileChatPresentation; overlayDraft?: string; onOverlayDraftConsumed?: () => void }) {
  const { t } = useTranslation();
  const [example, setExample] = useState('');
  const identity = JSON.stringify(settings);
  const label = t('remote.mobilePhone');
  const client = useMemo(() => new LocalClient(), [identity, label]);
  const transport = useMemo(() => localLiveTransport(client), [client]);
  const [panel, setPanel] = useState<'live' | null>(null);
  useEffect(() => {
    const close = () => setPanel(null);
    window.addEventListener('nexa:activityStopped', close);
    return () => window.removeEventListener('nexa:activityStopped', close);
  }, []);
  useEffect(() => { void client.start(); return () => client.close(); }, [client]);
  return <RemotePreviewProvider client={client} pocketOriginals><UserMarkdownImage.Provider value={PhoneFieldPhoto}><RemoteChat client={client} liveTransport={transport}
    onObserve={() => setPanel('live')} onConfigureDuplex={presentation.onConfigureDuplex ?? presentation.onConfigure} mobile={{ ...presentation, onReplyRead: markReplyRead }} initialDraft={overlayDraft || example} onDraftConsumed={() => { setExample(''); onOverlayDraftConsumed?.(); }} emptyState={
    <div className="mobile-empty"><div className="mobile-brand"><Logo size={44}/></div><h2>{t('remote.mobilePhoneTitle')}</h2>{settings ? <button className="mobile-example" onClick={() => setExample(t('remote.mobileExample'))}>{t('remote.mobileExample')}<ArrowUpRight size={16}/></button> : <button className="mobile-example" onClick={presentation.onConfigure}>{t('remote.mobileConfigure')}<ArrowUpRight size={16}/></button>}</div>
  }/>
  <MobileDialog open={panel !== null} title={t('live.title')} onClose={() => setPanel(null)}>
    <Suspense fallback={<p>{t('common.loading')}</p>}>
      {panel === 'live' && <LiveWorkspace transport={transport} onSendToChat={text => { setExample(text); setPanel(null); }}/>}
    </Suspense>
  </MobileDialog>
  </UserMarkdownImage.Provider></RemotePreviewProvider>;
}
