import { useCallback, useEffect, useRef, useState } from 'react';
import type { RemoteChatClient } from './remoteClient';

export interface FastTarget {
  kind: 'desktop';
  targetId: string;
  enabled: boolean;
  view: boolean;
  input: boolean;
  live: boolean;
  reason?: string | null;
}
type Status = 'local' | 'checking' | 'legacy' | 'verified' | 'disabled' | 'offline' | 'invalid';
interface Binding {
  status: Status;
  target?: FastTarget;
}

export function checkedTarget(raw: unknown, serverId: string): Binding {
  const info = raw as Partial<FastTarget> | null;
  if (!serverId || info?.kind !== 'desktop' || info.targetId !== serverId ||
    typeof info.enabled !== 'boolean' || typeof info.view !== 'boolean' ||
    typeof info.input !== 'boolean' || typeof info.live !== 'boolean') return {status:'invalid'};
  return {
    status: info.enabled && info.view && info.input ? 'verified' : 'disabled',
    target: info as FastTarget,
  };
}

const supported = (client: RemoteChatClient) =>
  !!client.paired.manifest.capabilities?.includes('fast-target-v1');

// Revalidate immediately before each launch. A failed negotiation never
// downgrades into a legacy launch, including after a reconnect.
export function useFastTarget(client: RemoteChatClient, local: boolean) {
  const revision = useRef(0);
  const strict = useRef(supported(client));
  const [binding, setBinding] = useState<Binding>(() => ({status:local ? 'local' : 'checking'}));
  const [serverId] = useState(client.paired.manifest.serverId);
  const [deviceId] = useState(client.paired.device.id);
  const verify = useCallback(async (): Promise<Binding> => {
    if (local) return {status:'local'};
    const rev = ++revision.current;
    const identity = () => client.paired.manifest.serverId === serverId && client.paired.device.id === deviceId;
    const connected = () => client.state.phase === 'connected' && identity();
    strict.current ||= supported(client);
    let next: Binding;
    if (!connected()) next = {status:'offline'};
    else if (!strict.current) next = {status:'legacy'};
    else if (!supported(client)) next = {status:'invalid'};
    else {
      let timer: number | undefined;
      try {
        const raw = await Promise.race([
          client.rpc<unknown>('chat.fastTarget'),
          new Promise<null>(resolve => { timer = window.setTimeout(() => resolve(null), 5000); }),
        ]);
        next = connected() && supported(client) ? checkedTarget(raw, serverId) : {status:'invalid'};
      } catch {
        next = {status:'invalid'};
      } finally { window.clearTimeout(timer); }
    }
    if (rev !== revision.current) return {status:'invalid'};
    setBinding(next);
    return next;
  }, [client, local, serverId, deviceId]);
  useEffect(() => {
    if (local) return;
    const off = client.subscribeConnection(() => { void verify(); });
    const events = client.subscribe(event => {
      if (event.event === 'connections:changed' || event.event === 'connection:manifest') void verify();
      if (event.event === 'privacy:revoked') {
        ++revision.current;
        setBinding({status:'invalid'});
      }
    });
    return () => { ++revision.current; off(); events(); };
  }, [client, local, verify]);
  return { ...binding, verify, ready: ['local','verified','legacy'].includes(binding.status) };
}
