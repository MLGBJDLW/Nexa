import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from '../../i18n';
import { DeviceScreen, type ScreenFrame, type ScreenTransport } from './DeviceScreen';
import type { RemoteChatClient } from './remoteClient';

export function supportsRemoteScreen(capabilities?: string[]) {
  return capabilities?.some(capability => capability === 'screen-view-v2' || capability === 'screen-control-v1') ?? false;
}

export function RemoteScreen({ client, onClose }: {client: RemoteChatClient; onClose?: () => void}) {
  const { t } = useTranslation();
  const [connected, setConnected] = useState(client.state.phase === 'connected');
  const [revision, setRevision] = useState(0);
  const conditional = client.paired.manifest.capabilities?.includes('screen-view-v2') === true;
  useEffect(() => {
    let online = client.state.phase === 'connected';
    const offConnection = client.subscribeConnection(state => {
      const next = state.phase === 'connected';
      if (online && !next) setRevision(value => value + 1);
      online = next;
      setConnected(next);
    });
    const offShare = client.subscribe(event => {
      if (event.event === 'screen:share') setRevision(value => value + 1);
    });
    return () => { offConnection(); offShare(); };
  }, [client]);
  const transport = useMemo<ScreenTransport>(() => ({
    frame: knownFrameId => conditional
      ? client.rpc<ScreenFrame>('screen.pull', {knownFrameId})
      : client.rpc<ScreenFrame>('screen.frame'),
    input: (input, sessionId) => client.rpc('screen.input', conditional ? {input, sessionId} : {input}),
    stop: async sessionId => {
      if (!conditional) return client.rpc('screen.stop');
      if (sessionId) return client.rpc('screen.release', {sessionId});
    },
  }), [client, conditional]);
  if (!connected) return <p role="status" className="p-3 text-sm text-text-secondary">{t('remote.reconnectHint')}</p>;
  return <DeviceScreen key={revision} transport={transport} onClose={onClose}/>;
}
