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

import { localLiveTransport, phoneDuplexScope } from './localLiveTransport';
import { legacyDuplexPreference, type DuplexSelection } from '../../desktop/src/features/live/duplexPreference';
import type { LiveConnection } from '../../desktop/src/features/live/liveTransport';
const LiveWorkspace = lazy(() => import('../../desktop/src/features/live/LiveWorkspace').then(m => ({default:m.LiveWorkspace})));
const DuplexModelSetup = lazy(() => import('../../desktop/src/features/live/DuplexModelSetup').then(m => ({default:m.DuplexModelSetup})));

const markReplyRead = (conversationId: string, runId: string) => invoke('mobile_local', {action: 'replyRead', input: {conversationId, runId}});

/** Both targets use the same ordered chat/replay/approval presentation. */
export function LocalChat({ settings, presentation, overlayDraft = '', onOverlayDraftConsumed }: { settings: PhoneSettings | null; presentation: MobileChatPresentation; overlayDraft?: string; onOverlayDraftConsumed?: () => void }) {
  const { t } = useTranslation();
  const [example, setExample] = useState('');
  const identity = JSON.stringify(settings);
  const label = t('remote.mobilePhone');
  const client = useMemo(() => new LocalClient(), [identity, label]);
  const transport = useMemo(() => localLiveTransport(client), [client]);
  const [panel, setPanel] = useState<'live' | 'duplex' | null>(null);
  const [connections, setConnections] = useState<LiveConnection[]>([]);
  const [error, setError] = useState('');
  const [selection, setSelection] = useState(() => legacyDuplexPreference(phoneDuplexScope));
  useEffect(() => {
    if (panel !== 'duplex') return;
    let current = true;
    setError('');
    void transport.connections().then(items => { if (current) setConnections(items); })
      .catch(error => { if (current) setError(String(error)); });
    return () => { current = false; };
  }, [transport, panel]);
  useEffect(() => {
    const close = () => setPanel(null);
    window.addEventListener('nexa:activityStopped', close);
    return () => window.removeEventListener('nexa:activityStopped', close);
  }, []);
  function save(choice: DuplexSelection) {
    try {
      localStorage.setItem('nexa.chat.duplex:' + phoneDuplexScope, JSON.stringify(choice));
      setSelection(choice); setPanel(null);
      window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
    } catch (error) { setError(String(error)); }
  }
  useEffect(() => { void client.start(); return () => client.close(); }, [client]);
  return <RemotePreviewProvider client={client} pocketOriginals><UserMarkdownImage.Provider value={PhoneFieldPhoto}><RemoteChat client={client} liveTransport={transport}
    onObserve={() => setPanel('live')} onConfigureDuplex={() => setPanel('duplex')} mobile={{ ...presentation, onReplyRead: markReplyRead }} initialDraft={overlayDraft || example} onDraftConsumed={() => { setExample(''); onOverlayDraftConsumed?.(); }} emptyState={
    <div className="mobile-empty"><div className="mobile-brand"><Logo size={44}/></div><h2>{t('remote.mobilePhoneTitle')}</h2>{settings ? <button className="mobile-example" onClick={() => setExample(t('remote.mobileExample'))}>{t('remote.mobileExample')}<ArrowUpRight size={16}/></button> : <button className="mobile-example" onClick={presentation.onConfigure}>{t('remote.mobileConfigure')}<ArrowUpRight size={16}/></button>}</div>
  }/>
  <MobileDialog open={panel !== null} title={t(panel === 'live' ? 'live.title' : 'live.voiceSettings')} onClose={() => setPanel(null)}>
    <Suspense fallback={<p>{t('common.loading')}</p>}>
      {panel === 'live' && <LiveWorkspace transport={transport} onSendToChat={text => { setExample(text); setPanel(null); }}/>}
      {panel === 'duplex' && <DuplexModelSetup initiallyExpanded connections={connections} selection={selection ?? undefined} error={error}
        onUse={save} onConfigure={() => { setPanel(null); presentation.onConfigure(); }}/>}
    </Suspense>
  </MobileDialog>
  </UserMarkdownImage.Provider></RemotePreviewProvider>;
}
