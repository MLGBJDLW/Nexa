import { RemoteChat } from '../../desktop/src/features/remote/RemoteChat';
import { RemotePreviewProvider } from '../../desktop/src/features/remote/RemotePreviewProvider';
import type { MobileChatPresentation } from '../../desktop/src/features/remote/MobileChatShell';
import type { NativeClient } from './nativeClient';
import { lazy, Suspense, useEffect, useMemo, useState } from 'react';
import { MobileDialog } from '../../desktop/src/features/remote/MobileChatShell';
import { remoteLiveTransport } from '../../desktop/src/features/remote/remoteLiveTransport';

const LiveWorkspace = lazy(() => import('../../desktop/src/features/live/LiveWorkspace').then(m => ({default:m.LiveWorkspace})));
import { RemoteScreen, supportsRemoteScreen } from '../../desktop/src/features/remote/RemoteScreen';
import { useTranslation } from '../../desktop/src/i18n';

export default function ComputerChat({ client, presentation }: { client: NativeClient; presentation: MobileChatPresentation }) {
  const [panel, setPanel] = useState<'screen' | 'live' | null>(null);
  const [draft, setDraft] = useState('');
  const { t } = useTranslation();
  const transport = useMemo(() => remoteLiveTransport(client), [client]);
  useEffect(() => {
    const leaveLive = () => setPanel(current => current === 'live' ? null : current);
    window.addEventListener('nexa:activityStopped', leaveLive);
    return () => window.removeEventListener('nexa:activityStopped', leaveLive);
  }, []);
  const footer = <>{presentation.drawerFooter}
    {supportsRemoteScreen(client.paired.manifest.capabilities) && <button onClick={() => setPanel('screen')}>{t('remote.screenTitle')}</button>}
    <button onClick={() => setPanel('live')}>{t('live.title')}</button>
  </>;
  return <RemotePreviewProvider client={client}>
    <RemoteChat client={client} liveTransport={panel ? undefined : transport} mobile={{...presentation, drawerFooter:footer}} initialDraft={draft} onDraftConsumed={() => setDraft('')}/>
    <MobileDialog open={panel !== null} title={t(panel === 'screen' ? 'remote.screenTitle' : 'live.title')} onClose={() => setPanel(null)}>
      {panel === 'screen' && <RemoteScreen client={client} onClose={() => setPanel(null)}/>}
      {panel === 'live' && <Suspense fallback={<p>{t('common.loading')}</p>}><LiveWorkspace transport={transport} onSendToChat={text => {setDraft(text);setPanel(null);}}/></Suspense>}
    </MobileDialog>
  </RemotePreviewProvider>;
}
