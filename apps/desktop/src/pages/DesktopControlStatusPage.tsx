import { useEffect, useState } from 'react';
import { Channel, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Square } from 'lucide-react';
import { GestureTrail, type Gesture } from '../features/computerUse/GestureTrail';
import { Logo } from '../components/Logo';
import { ComputerUsePanel } from '../features/computerUse/ComputerUsePanel';
import type { ComputerPanelView } from '../features/computerUse/panel';
import { useTranslation } from '../i18n';
import './DesktopControlStatusPage.css';

interface DesktopActivity { conversationId: string; runId: string; callId: string; toolName: string; gesture?: Gesture; path?: Gesture[]; phase?: 'controlling' | 'moving' | 'committing' | 'verifying' | 'waiting' }

function controlActivities(value: DesktopActivity[]): DesktopActivity[] {
  return Array.isArray(value) ? value.filter(activity => activity.toolName === 'computer_control') : [];
}

export function DesktopControlStatusPage() {
  const { t } = useTranslation();
  const [activities, setActivities] = useState<DesktopActivity[]>([]);
  const [panel, setPanel] = useState<ComputerPanelView | null>(null);
  const [stopping, setStopping] = useState<string>();
  const [failure, setFailure] = useState<{runId: string; error: string}>();
  useEffect(() => {
    document.documentElement.classList.add('nexa-control-surface');
    return () => document.documentElement.classList.remove('nexa-control-surface');
  }, []);
  useEffect(() => {
    let disposed = false;
    let received = false;
    // A response may contain a private draft or caption. The host binds
    // this channel to the local status webview, with no app-wide event.
    const updates = new Channel<ComputerPanelView | null>();
    updates.onmessage = next => {
      received = true;
      if (disposed) return;
      setPanel(previous => previous && next?.owner === previous.owner && next.revision < previous.revision ? previous : next);
    };
    let timer: ReturnType<typeof setTimeout> | undefined;
    let retry = 125;
    const subscribe = async () => {
      if (disposed) return;
      try {
        const view = await invoke<ComputerPanelView | null>('read_computer_use_panel_cmd', {updates});
        if (!disposed && !received) setPanel(view);
      } catch {
        if (!disposed) {
          timer = setTimeout(() => void subscribe(), retry);
          retry = Math.min(retry*2,3000);
        }
      }
    };
    void Promise.resolve().then(subscribe);
    return () => { disposed = true; clearTimeout(timer); updates.onmessage = () => {}; };
  }, []);
  useEffect(() => {
    let cancelled = false;
    let revision = 0;
    const unlisten = listen<DesktopActivity[]>('desktop-control:status', event => {
      revision++;
      if (!cancelled) setActivities(controlActivities(event.payload));
    });
    void unlisten.then(async () => {
      if (cancelled) return;
      const before = revision;
      const snapshot = await invoke<DesktopActivity[]>('desktop_control_status_cmd');
      if (!cancelled && revision === before) setActivities(controlActivities(snapshot));
    }).catch(() => {});
    return () => { cancelled = true; void unlisten.then(dispose => dispose()).catch(() => {}); };
  }, []);
  const active = panel && panel.data.workspaceId!==undefined ? activities.find(a=>a.conversationId===panel.data.workspaceId) : activities[0];
  const error = failure && failure.runId === active?.runId ? failure.error : '';
  const stop = async () => {
    if (!active) return;
    setStopping(active.runId); setFailure(undefined);
    try { await invoke('stop_desktop_control_cmd', { conversationId: active.conversationId, runId: active.runId }); }
    catch (error) { setFailure({runId: active.runId, error: String(error)}); }
    finally { setStopping(current => current === active.runId ? undefined : current); }
  };
  const path = active && <GestureTrail path={active.path}/>;
  const phase = active && t(active.phase === 'waiting' ? 'chat.computerUseWaiting' : active.gesture === 'highlight' ? 'chat.computerUseGuiding' : active.phase === 'moving' ? 'chat.computerUseMoving' : active.phase === 'committing' ? 'chat.computerUseInput' : active.phase === 'verifying' ? 'chat.computerUseVerifying' : 'chat.computerUseOperating');
  // During a bar task the host publishes both the stream and its current
  // native action. Show one Stop for a confirmed match. Keep both controls
  // when their identities differ or one is not yet known.
  const sameRun = !!active && panel?.data.busy && panel.data.runId &&
    panel.data.workspaceId === active.conversationId && panel.data.controlRunId === active.runId;
  if (panel) return <ComputerUsePanel key={panel.owner} view={panel} dispatch={action => {
    if (sameRun && action.kind === 'stop' && action.runId === panel.data.runId) void stop();
    return invoke('computer_use_panel_action_cmd', {owner:panel.owner, action});
  }}
    nativeControl={active && (!sameRun || error) && <>
      <div className="cu-native" role="status">
        {path}<span className="sr-only">{phase}</span>
        <button type="button" className="cu-button cu-stop"
          aria-label={t('chat.computerUseStop')} disabled={stopping === active.runId} onClick={() => void stop()}>
          <Square size={10} fill="currentColor"/>{t(panel.collapsed ? 'chat.stop' : 'chat.computerUseStop')}
        </button>
      </div>
      {error && <div role="alert" className="cu-notice">{error}</div>}
    </>}/>;
  if (!active) return null;
  return <div className="nexa-control-status flex h-screen items-center gap-3 px-4 text-text-primary" data-testid="computer-use-status" data-waiting={active.phase === 'waiting'}>
    <div className="nexa-control-bond" aria-hidden="true"><span className="nexa-control-aura" /><Logo size={38} decorative /></div>
    <div className="min-w-0 flex-1" role="status">
      {path}
      <p className="sr-only">Nexa · {phase}</p>
      {error && <p className="truncate text-xs text-danger" role="alert">{error}</p>}
    </div>
    <button aria-label={t('chat.computerUseStop')} className="flex min-h-9 shrink-0 items-center gap-1 rounded-md border border-border px-2 py-1 text-xs hover:border-accent hover:bg-[var(--overlay-item-hover)] focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onClick={() => void stop()} disabled={stopping === active.runId}><Square size={12} fill="currentColor"/>{t('chat.stop')}</button>
    <span className="nexa-control-thread" aria-hidden="true" />
  </div>;
}
