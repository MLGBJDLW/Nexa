import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import { useLayoutEffect, useRef, useState } from 'react';
import type { ComputerPanelAction, ComputerPanelData } from './panel';

// Keep a single native binding. A busy window gets just the newest display,
// including the last submission receipt. Never queue transcript fragments.
export function usePanelWindow(
  owner: string, collapsed: boolean, data: ComputerPanelData,
  handle: (action: ComputerPanelAction) => Promise<void>, onError: (message: string) => void,
) {
  const [inline, setInline] = useState(() => !isTauri());
  const latest = useRef({handle, onError, collapsed, data});
  latest.current = {handle, onError, collapsed, data};
  const request = useRef<(immediate: boolean) => void>(() => {});
  const revision = useRef(0);
  useLayoutEffect(() => {
    if (inline) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let inFlight = false;
    let bound = false;
    let pending = false;
    const actions = new Channel<ComputerPanelAction>();
    const fallback = () => {
      if (!active) return;
      void latest.current.handle({kind:'inline'}).catch(error => latest.current.onError(String(error)));
      setInline(true);
    };
    actions.onmessage = action => {
      if (!active) return;
      if (action.kind === 'inline') return fallback();
      void latest.current.handle(action).catch(error => latest.current.onError(String(error)));
    };
    const publish = async () => {
      if (!active || inFlight) return;
      pending = false;
      inFlight = true;
      const {data, collapsed} = latest.current;
      const view = { owner, collapsed, data, revision: ++revision.current };
      try {
        bound = await invoke<boolean>('sync_computer_use_panel_cmd', {owner, view, actions:bound ? null : actions});
        if (!bound) fallback();
      } catch (error) {
        if (!active) return;
        if (!/Nexa is busy/i.test(String(error))) fallback();
        else {
          // A transient backpressure response must never create two panels.
          timer = setTimeout(() => { timer = undefined; void publish(); }, 250);
        }
      } finally {
        inFlight = false;
        if (active && pending) { clearTimeout(timer); timer = undefined; void publish(); }
      }
    };
    request.current = immediate => {
      if (inFlight) { pending = true; return; }
      if (immediate) { clearTimeout(timer); timer = undefined; void publish(); }
      else if (!timer) timer = setTimeout(() => { timer = undefined; void publish(); }, latest.current.data.dictation?.recording ? 48 : 100);
    };
    return () => {
      active = false;
      actions.onmessage = () => {};
      request.current = () => {};
      clearTimeout(timer);
      void invoke('sync_computer_use_panel_cmd', {owner, view:null, actions:null}).catch(() => {});
    };
  }, [owner, inline]);

  const urgent = JSON.stringify([collapsed, data.epoch, data.workspaceId, data.controlRunId, data.busy, data.canSend, data.response, data.recovered?.id,
    data.workflow?.id, data.workflow?.state, data.workflow?.remaining, data.progress, data.operationSource, data.approval, data.review?.id, data.notice, data.handsFree, data.dictation?.id, data.dictation?.recording, data.transcript?.id]);
  const encoded = JSON.stringify(data);
  const lastUrgent = useRef('');
  useLayoutEffect(() => {
    // The PCM meter has already coalesced its frames. A second timer in
    // a hidden owner WebView would freeze this independent native surface.
    request.current(urgent !== lastUrgent.current || !!data.dictation?.recording);
    lastUrgent.current = urgent;
  }, [owner, inline, encoded, urgent]);
  return inline;
}
