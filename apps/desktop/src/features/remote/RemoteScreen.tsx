import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from '../../i18n';
import { DeviceScreen, type ScreenFrame, type ScreenTransport } from './DeviceScreen';
import type { RemoteChatClient } from './remoteClient';
import { ScreenDecoder, type AvcFrame } from './screenVideo';

export function pairedScreenTransport(client: RemoteChatClient, conditional: boolean): ScreenTransport {
  const decoder = new ScreenDecoder();
  const video = conditional && client.paired.manifest.capabilities?.includes('screen-avc-pull-v1');
  let epoch = 0;
  let needKey = true;
  let lastVideo: string | undefined;
  return {
    resetVideo: () => { epoch++; needKey = true; decoder.reset(); },
    frame: async knownFrameId => {
      const generation = epoch;
      const acceptVideo = video ? await decoder.offer() : undefined;
      if (generation !== epoch) return {active:false};
      const response = conditional
        ? await client.rpc<ScreenFrame & {video?:AvcFrame}>('screen.pull', {
            knownFrameId: acceptVideo && needKey && knownFrameId === lastVideo ? undefined : knownFrameId,
            ...(acceptVideo ? {acceptVideo} : {}),
          })
        : await client.rpc<ScreenFrame>('screen.frame');
      if (generation !== epoch) return {active:false};
      // Never trust the wire to construct an HTMLCanvasElement or attach
      // control metadata to a view-only video frame.
      const {video: unit, videoCanvas: _untrusted, ...still} = response as ScreenFrame & {video?:AvcFrame};
      if (!unit) {
        decoder.reset();
        needKey = true;
        return still;
      }
      if (!acceptVideo || !still.sessionId || !still.frameId || still.controlAvailable !== false ||
          still.observationId || still.image || still.active === false) throw new Error('Invalid screen capture.');
      const videoCanvas = await decoder.decode(still.sessionId,unit);
      if (!videoCanvas || generation !== epoch) throw new Error('Screen capture unavailable.');
      needKey = false;
      lastVideo = still.frameId;
      return {sessionId:still.sessionId,frameId:still.frameId,controlAvailable:false,videoCanvas};
    },
    input: (input, sessionId) => client.rpc('screen.input', conditional ? {input, sessionId} : {input}),
    stop: async sessionId => {
      if (!conditional) return client.rpc('screen.stop');
      if (sessionId) return client.rpc('screen.release', {sessionId});
    },
  };
}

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
  const transport = useMemo(() => pairedScreenTransport(client, conditional), [client, conditional, revision]);
  if (!connected) return <p role="status" className="p-3 text-sm text-text-secondary">{t('remote.reconnectHint')}</p>;
  return <DeviceScreen key={revision} transport={transport} onClose={onClose}/>;
}
