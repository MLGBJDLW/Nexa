import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { CircleDashed, Keyboard, MousePointer2, MousePointerClick, Move, MoveVertical, PanelTop, Square } from 'lucide-react';
import { Logo } from '../components/Logo';
import { useTranslation } from '../i18n';
import './DesktopControlStatusPage.css';

const gestures = { move: MousePointer2, click: MousePointerClick, drag: Move, scroll: MoveVertical, keyboard: Keyboard, window: PanelTop, highlight: CircleDashed };
type Gesture = keyof typeof gestures;
interface DesktopActivity { conversationId: string; runId: string; callId: string; toolName: string; gesture?: Gesture; path?: Gesture[]; phase?: 'controlling' | 'moving' | 'committing' | 'verifying' | 'waiting' }

function controlActivities(value: DesktopActivity[]): DesktopActivity[] {
  return Array.isArray(value) ? value.filter(activity => activity.toolName === 'computer_control') : [];
}

export function DesktopControlStatusPage() {
  const { t } = useTranslation();
  const [activities, setActivities] = useState<DesktopActivity[]>([]);
  const [stopping, setStopping] = useState<string>();
  const [failure, setFailure] = useState<{runId: string; error: string}>();
  useEffect(() => {
    document.documentElement.classList.add('nexa-control-surface');
    return () => document.documentElement.classList.remove('nexa-control-surface');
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
  const active = activities[0];
  if (!active) return null;
  const error = failure?.runId === active.runId ? failure.error : '';
  const stop = async () => {
    setStopping(active.runId); setFailure(undefined);
    try { await invoke('stop_desktop_control_cmd', { conversationId: active.conversationId, runId: active.runId }); }
    catch (error) { setFailure({runId: active.runId, error: String(error)}); }
    finally { setStopping(current => current === active.runId ? undefined : current); }
  };
  return <div className="nexa-control-status flex h-screen items-center gap-3 px-4 text-text-primary" data-testid="computer-use-status" data-waiting={active.phase === 'waiting'}>
    <div className="nexa-control-bond" aria-hidden="true"><span className="nexa-control-aura" /><Logo size={38} decorative /></div>
    <div className="min-w-0 flex-1" role="status">
      <div className="flex items-center gap-2 text-xs font-semibold">Nexa
        <span className="flex items-center gap-1 text-accent" aria-hidden data-testid="computer-use-path">
          {active.path?.slice(-3).map((key, index, path) => {
            const Icon = gestures[key];
            return Icon && <span key={index} className={`flex items-center gap-1 ${index < path.length - 1 ? 'opacity-55' : ''}`}>
              {index > 0 && <span className="w-2 border-t border-dashed"/>}<Icon size={13}/>
            </span>;
          })}
        </span>
      </div>
      <p className="truncate text-sm">{t(active.phase === 'waiting' ? 'chat.computerUseWaiting' : active.gesture === 'highlight' ? 'chat.computerUseGuiding' : active.phase === 'moving' ? 'chat.computerUseMoving' : active.phase === 'committing' ? 'chat.computerUseInput' : active.phase === 'verifying' ? 'chat.computerUseVerifying' : 'chat.computerUseOperating')}</p>
      {error && <p className="truncate text-xs text-red-500" role="alert">{error}</p>}
    </div>
    <button aria-label={t('chat.computerUseStop')} title={t('chat.computerUseStop')} className="flex min-h-9 shrink-0 items-center gap-1 rounded-md border border-border px-2 py-1 text-xs hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onClick={() => void stop()} disabled={stopping === active.runId}><Square size={12} />{t('chat.stop')}</button>
    <span className="nexa-control-thread" aria-hidden="true" />
  </div>;
}
