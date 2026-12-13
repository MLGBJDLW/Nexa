import { RemoteChat } from '../../desktop/src/features/remote/RemoteChat';
import { RemotePreviewProvider } from '../../desktop/src/features/remote/RemotePreviewProvider';
import type { MobileChatPresentation } from '../../desktop/src/features/remote/MobileChatShell';
import type { NativeClient } from './nativeClient';
import { useEffect, useMemo, useState } from 'react';
import { Monitor } from 'lucide-react';
import { MobileDialog } from '../../desktop/src/features/remote/MobileChatShell';
import { remoteLiveTransport } from '../../desktop/src/features/remote/remoteLiveTransport';

import { MobileLiveSheet } from './MobileLiveSheet';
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
    {supportsRemoteScreen(client.paired.manifest.capabilities) && <button onClick={() => setPanel('screen')}><Monitor size={18}/>{t('remote.screenTitle')}</button>}
  </>;
  return <RemotePreviewProvider client={client}>
    <RemoteChat client={client} liveTransport={transport} onObserve={() => setPanel('live')} mobile={{...presentation, drawerFooter:footer}} initialDraft={draft} onDraftConsumed={() => setDraft('')}/>
    <MobileLiveSheet open={panel === 'live'} transport={transport} onClose={() => setPanel(null)} onDraft={setDraft}/>
    <MobileDialog open={panel === 'screen'} title={t('remote.screenTitle')} onClose={() => setPanel(null)}>
      {panel === 'screen' && <RemoteScreen client={client} onClose={() => setPanel(null)}/>}
    </MobileDialog>
  </RemotePreviewProvider>;
}
