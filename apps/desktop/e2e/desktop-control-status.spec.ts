import { expect, test } from '@playwright/test';

test('desktop computer-use status identifies active control and stops only its owning computer-use session', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 350, height: 76 });
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    const callbacks = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handler: number }>();
    let seq = 1;
    const active = [{ conversationId: 'desktop-task', runId: 'desktop-run', callId: 'control', toolName: 'computer_control', path: ['highlight', 'click', 'keyboard'] }];
    const stopped: string[] = [];
    const commands: unknown[] = [];
    const appearances: Record<string, unknown>[] = [];
    let registry: Record<string, unknown> = { version: 2, revision: 1, initialized: true, activeThemeId: 'dark', plugins: [] };
    Object.assign(window, { __desktopStops: stopped, __desktopAppearances: appearances, __panelCommands: commands,
    __desktopTheme(accent: string, revisionOnly = false) {
      registry = { version: 2, revision: Number(registry.revision) + 1, initialized: true, activeThemeId: 'control-theme', plugins: [{
        manifestVersion: 2, kind: 'theme-resource', id: 'control-theme', name: 'Control theme',
        theme: { baseTheme: 'dark', mode: 'dark', colors: { accent }, effects: {}, typography: {}, motion: {}, brand: {}, content: {}, components: {}, background: { kind: 'none' } },
      }] };
      for (const [id, listener] of listeners) if (listener.event === 'appearance://changed') callbacks.get(listener.handler)?.({ event: listener.event, id, payload: revisionOnly ? { revision: registry.revision } : registry });
    }, __desktopTools(toolName: string) {
      for (const [id, listener] of listeners) if (listener.event === 'desktop-control:status') callbacks.get(listener.handler)?.({ event: listener.event, id, payload: [{ ...active[0], toolName }] });
    }, __desktopPhase(phase: string, runId?: string) {
      for (const [id, listener] of listeners) if (listener.event === 'desktop-control:status') callbacks.get(listener.handler)?.({ event: listener.event, id, payload: active.map(activity => ({ ...activity, phase, runId: runId ?? activity.runId })) });
    }, __desktopWait() {
      for (const [id, listener] of listeners) if (listener.event === 'desktop-control:status') callbacks.get(listener.handler)?.({ event: listener.event, id, payload: active.map(activity => ({ ...activity, phase: 'waiting' })) });
    }, __TAURI_INTERNALS__: {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
      transformCallback(callback: (event: unknown) => void) { const id = seq++; callbacks.set(id, callback); return id; },
      unregisterCallback(id: number) { callbacks.delete(id); },
      async invoke(command: string, args: Record<string, unknown> = {}) {
        if (command === 'plugin:event|listen') { const id = seq++; listeners.set(id, { event: String(args.event), handler: Number(args.handler) }); return id; }
        if (command === 'plugin:event|unlisten') { listeners.delete(Number(args.eventId)); return null; }
        if (command === 'desktop_control_status_cmd') return active;
        if (command === 'read_computer_use_panel_cmd') {
          (window as any).__panelView = (args.updates as any).onmessage;
          return null;
        }
        if (command === 'computer_use_panel_action_cmd') { commands.push(args); return null; }
        if (command === 'get_appearance_registry_cmd' || command === 'hydrate_appearance_registry_cmd') return registry;
        if (command === 'set_desktop_control_appearance_cmd') { appearances.push(args); return null; }
        if (command === 'stop_desktop_control_cmd') {
          stopped.push(`${args.conversationId}:${args.runId}`);
          for (const [id, listener] of listeners) if (listener.event === 'desktop-control:status') callbacks.get(listener.handler)?.({ event: listener.event, id, payload: [] });
          return null;
        }
        return null;
      },
    } });
  });
  await page.goto('/desktop-control-status');
  await expect(page.getByRole('status')).toContainText('Nexa');
  await expect(page.getByRole('status')).toContainText('Controlling the computer');
  await expect(page.getByTestId('computer-use-path').locator('svg')).toHaveCount(3);
  await expect(page.getByRole('button', { name: 'Stop Computer Use', exact: true })).toBeInViewport();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __desktopAppearances: { accent: number[] }[] }).__desktopAppearances.at(-1)?.accent)).toEqual([20, 184, 166]);
  await page.evaluate(() => (window as unknown as { __desktopTheme(color: string): void }).__desktopTheme('#e06c32'));
  await expect.poll(() => page.evaluate(() => (window as unknown as { __desktopAppearances: { accent: number[] }[] }).__desktopAppearances.at(-1)?.accent)).toEqual([224, 108, 50]);
  await expect(page.locator('.nexa-control-bond')).toHaveCSS('color', 'rgb(224, 108, 50)');
  await expect(page.locator('.nexa-control-bond .nexa-logo-mark')).toHaveCount(1);
  await expect(page.getByTestId('computer-use-status')).toHaveCSS('animation-name', 'nexa-control-arrive');
  await page.screenshot({ path: testInfo.outputPath('desktop-status.png') });
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: true });
    (window as unknown as { __desktopTheme(color: string, revisionOnly: boolean): void }).__desktopTheme('#3178c6', true);
  });
  await expect.poll(() => page.evaluate(() => (window as unknown as { __desktopAppearances: { accent: number[] }[] }).__desktopAppearances.at(-1)?.accent)).toEqual([49, 120, 198]);
  await expect(page.locator('.nexa-control-bond')).toHaveCSS('color', 'rgb(49, 120, 198)');
  await page.evaluate(() => { Object.defineProperty(document, 'hidden', { configurable: true, value: false }); });
  for (const [phase, label] of [['moving', 'Moving to target'], ['committing', 'Sending input'], ['verifying', 'Observing the result']]) {
    await page.evaluate(value => (window as unknown as { __desktopPhase(phase: string): void }).__desktopPhase(value), phase);
    await expect(page.getByRole('status')).toContainText(label);
    await expect(page.getByRole('button', { name: 'Stop Computer Use', exact: true })).toBeVisible();
  }
  await page.evaluate(() => (window as unknown as { __desktopWait(): void }).__desktopWait());
  await expect(page.getByRole('status')).toContainText('Continuing the computer task');
  const surface = page.getByTestId('computer-use-status');
  await surface.evaluate(node => node.setAttribute('data-visible-session', 'continuous'));
  await page.evaluate(() => (window as unknown as {__desktopPhase(phase:string, run:string): void}).__desktopPhase('moving', 'parallel-run'));
  await expect(page.getByRole('status')).toContainText('Moving to target');
  await expect(surface).toHaveAttribute('data-visible-session', 'continuous');
  await page.evaluate(() => (window as unknown as { __desktopWait(): void }).__desktopWait());
  await expect(page.getByRole('button', { name: 'Stop Computer Use', exact: true })).toBeVisible();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect.poll(() => page.evaluate(() => (window as unknown as { __desktopAppearances: { reducedMotion: boolean }[] }).__desktopAppearances.at(-1)?.reducedMotion)).toBe(true);
  await expect.poll(() => page.evaluate(() => document.getAnimations().filter(animation => animation.playState === 'running').length)).toBe(0);
  await page.setViewportSize({width:496,height:320});
  await page.evaluate(() => {
    const show = (window as any).__panelView;
    show({owner:'another-chat', revision:4, collapsed:false, data:{
      epoch:'actor', busy:true, canSend:true, runId:'chat-run', fast:true, muted:true, voiceId:'live-id', voiceStatus:'speaking',
      reply:'**Current** task', model:'Local', notice:'', sharing:true, frames:3,
    }});
    show({owner:'another-chat', revision:3, collapsed:true, data:{reply:'stale'}});
  });
  const panel = page.getByTestId('computer-use-panel');
  await expect(panel.getByTestId('computer-use-path').locator('svg')).toHaveCount(3);
  await expect(panel.locator('strong').getByText('stale')).toHaveCount(0);
  await expect(panel.getByTestId('computer-use-reply')).toHaveText('Current task');
  await expect(panel.getByText('Speaking', {exact:true})).toBeVisible();
  await panel.getByRole('button', {name:'Unmute microphone'}).click();
  await panel.getByRole('button', {name:'End voice chat'}).click();
  await panel.getByRole('button', {name:'Stop the current chat or call'}).click();
  await expect.poll(() => page.evaluate(() => (window as any).__panelCommands)).toEqual([
    {owner:'another-chat',action:{kind:'setMute',voiceId:'live-id',muted:false,epoch:'actor'}},
    {owner:'another-chat',action:{kind:'endVoice',voiceId:'live-id',epoch:'actor'}},
    {owner:'another-chat',action:{kind:'stop',voiceId:'live-id',runId:'chat-run',epoch:'actor'}},
  ]);
  expect(await page.evaluate(() => (window as any).__desktopStops)).toEqual([]);
  await panel.screenshot({path:testInfo.outputPath('active-and-call.png')});
  await page.getByRole('button', { name: 'Stop Computer Use', exact: true }).click();
  expect(await page.evaluate(() => (window as unknown as { __desktopStops: string[] }).__desktopStops)).toEqual(['desktop-task:desktop-run']);
  await expect(panel.getByRole('button',{name:'Stop the current chat or call'})).toBeVisible();
  await page.evaluate(() => (window as any).__panelView({
    owner:'another-chat',revision:5,collapsed:false,data:{epoch:'actor',busy:true,canSend:true,runId:'chat-run',
      fast:true,runTokens:312,reply:'',model:'Local',notice:''},
  }));
  await panel.getByRole('button',{name:'More options'}).click();
  await expect(panel.getByTestId('computer-use-usage')).toHaveText('Live from this run · 312 tokens');
  await panel.getByRole('button',{name:'More options'}).click();
  // Hold the renderer acknowledgement. Stop and typing must retire the
  // new ID even before the recording state comes back from the main chat.
  await page.evaluate(() => (window as any).__panelView({
    owner:'another-chat',revision:6,collapsed:false,data:{epoch:'new',canSend:true,continuous:true,notice:'',reply:'',model:'Local'},
  }));
  const mic = panel.getByRole('button',{name:'Hands-free dictation'});
  await mic.click();
  await panel.getByRole('button',{name:'Stop the current chat or call'}).click();
  await mic.click();
  await panel.getByRole('textbox').fill('Take over');
  const commands = await page.evaluate(() => (window as any).__panelCommands.map((entry:any)=>entry.action).slice(-4));
  expect(commands.map((command:any)=>command.kind)).toEqual(['startDictation','stop','startDictation','cancelDictation']);
  expect(commands[1].dictationId).toBe(commands[0].id);
  expect(commands[3].id).toBe(commands[2].id);
  await page.evaluate(() => (window as any).__panelView(null));
  await expect(page.getByTestId('computer-use-status')).toHaveCount(0);
  for (const tool of ['computer_observe', 'browser']) {
    await page.evaluate(toolName => (window as unknown as { __desktopTools(toolName: string): void }).__desktopTools(toolName), tool);
    await expect(page.getByTestId('computer-use-status')).toHaveCount(0);
  }
});
