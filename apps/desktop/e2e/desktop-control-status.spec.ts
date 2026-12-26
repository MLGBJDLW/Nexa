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
  const micHover = panel.getByRole('button',{name:'Start voice input'});
  await micHover.hover();
  const hoverStyle = () => micHover.evaluate(el => {
    const style = getComputedStyle(el);
    return [style.backgroundColor, style.color];
  });
  const initialHover = await hoverStyle();
  await expect(panel.locator('.cu-perch .cu-avatar .cu-pet')).toBeVisible();
  await expect(panel.locator('.cu-avatar .nexa-logo-mark')).toHaveCount(0);
  await page.evaluate(() => (window as any).__desktopTheme('#aa65ef'));
  await expect.poll(hoverStyle).not.toEqual(initialHover);
  await expect(panel.locator('.cu-avatar')).toHaveCSS('--color-accent','#aa65ef');
  await panel.screenshot({path:testInfo.outputPath('custom-hover.png'),omitBackground:true});
  await expect(panel.getByTestId('computer-use-path').locator('svg')).toHaveCount(3);
  await expect(panel.locator('strong').getByText('stale')).toHaveCount(0);
  await expect(panel.getByTestId('computer-use-reply')).toHaveCount(0);
  await expect(panel.getByRole('button',{name:/share|voice chat|unmute|more options/i})).toHaveCount(0);
  await panel.getByRole('button', {name:'Stop current action'}).click();
  await expect.poll(() => page.evaluate(() => (window as any).__panelCommands)).toEqual([
    {owner:'another-chat',action:{kind:'stop',runId:'chat-run',epoch:'actor'}},
  ]);
  expect(await page.evaluate(() => (window as any).__desktopStops)).toEqual([]);
  await panel.screenshot({path:testInfo.outputPath('active-and-call.png')});
  await page.getByRole('button', { name: 'Stop Computer Use', exact: true }).click();
  expect(await page.evaluate(() => (window as unknown as { __desktopStops: string[] }).__desktopStops)).toEqual(['desktop-task:desktop-run']);
  await expect(panel.getByRole('button',{name:'Stop current action'})).toBeVisible();
  await page.evaluate(() => (window as any).__panelView({
    owner:'another-chat',revision:5,collapsed:false,data:{epoch:'actor',busy:true,canSend:true,runId:'chat-run',
      fast:true,runTokens:312,reply:'',model:'Local',notice:''},
  }));
  await expect(panel.getByTestId('computer-use-usage')).toHaveCount(0);
  // Hold the renderer acknowledgement. Stop and typing must retire the
  // new ID even before the recording state comes back from the main chat.
  await page.evaluate(() => (window as any).__panelView({
    owner:'another-chat',revision:6,collapsed:false,data:{epoch:'new',canSend:true,continuous:true,notice:'',reply:'',model:'Local'},
  }));
  const mic = panel.getByRole('button',{name:'Hands-free dictation'});
  await mic.click();
  await panel.getByRole('button',{name:'Stop current action'}).click();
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

test('Fast native panel keeps the same voice session when the Chinese listening control expands', async ({page}, info) => {
  await page.emulateMedia({colorScheme:'dark', reducedMotion:'reduce'});
  await page.setViewportSize({width:334,height:160});
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale','zh-CN');
    const host = window as any;
    host.__sizes = [];
    host.__actions = [];
    host.__TAURI_INTERNALS__ = {
      metadata:{currentWindow:{label:'desktop-control-status'},currentWebview:{label:'desktop-control-status'}},
      transformCallback(){return 1;}, unregisterCallback(){},
      async invoke(command:string, args:any) {
        if(command==='plugin:event|listen') return 1;
        if(command==='desktop_control_status_cmd') return [];
        if(command==='fit_computer_use_panel_cmd') host.__sizes.push(args);
        if(command==='computer_use_panel_action_cmd') host.__actions.push(args.action);
        if(command==='read_computer_use_panel_cmd') {
          const bar = {owner:'control-test',revision:1,collapsed:false,data:{
            epoch:'current',canSend:true,notice:'',pet:false,realtime:{model:'voice',app:'Windows desktop',textInput:true},
          }};
          host.__listen = () => args.updates.onmessage({...bar,revision:2,data:{
            ...bar.data,dictation:{id:host.__actions[0].id,recording:true,processing:false,
              levels:Array.from({length:35},(_,i)=>[.56,.72,.3,.46,.17,.07][Math.abs(i-17)] ?? 0)},
          }});
          return bar;
        }
        return null;
      },
    };
  });
  await page.goto('/desktop-control-status');
  const bar = page.getByTestId('computer-use-panel');
  const input = bar.getByRole('textbox');
  const layout = () => page.evaluate(() => (window as any).__sizes.at(-1)?.layout);
  await expect.poll(layout).toBe('idle');
  await expect(input).toHaveAttribute('placeholder','操作电脑');
  await page.mouse.move(220,142);
  await bar.screenshot({path:info.outputPath('bar-zh.png'),omitBackground:true});
  await bar.getByRole('button',{name:'Nexa Mode 实时语音'}).click();
  await page.evaluate(() => (window as any).__listen());
  await expect.poll(layout).toBe('listening');
  await page.setViewportSize({width:260,height:145});
  await page.mouse.move(80,140);
  await expect(input).toHaveAttribute('placeholder','正在聆听');
  await expect(bar.getByRole('button',{name:'停止当前操作'})).toBeInViewport({ratio:1});
  await expect(bar.getByRole('button',{name:'停止录音'})).toBeInViewport({ratio:1});
  await expect(bar.locator('.cu-avatar .nexa-logo-mark')).toBeVisible();
  await expect(bar.locator('.cu-perch')).toHaveCount(0);
  await expect(bar.locator('.cu-avatar')).toHaveCSS('height','36px');
  await expect(bar.locator('.cu-meter')).toHaveCSS('color','rgb(20, 184, 166)');
  expect(await bar.evaluate(el => el.scrollWidth <= el.clientWidth && el.offsetHeight <= 64)).toBe(true);
  await bar.screenshot({path:info.outputPath('listening-zh.png'),omitBackground:true});
  await input.click();
  await expect.poll(layout).toBe('idle');
  await page.setViewportSize({width:334,height:160});
  await input.fill('切回刚才的窗口，看一下会议时间。');
  await input.press('Enter');
  await expect.poll(() => page.evaluate(() => (window as any).__actions.map((a:any)=>a.kind))).toEqual(['startDictation','liveText']);
  const actions = await page.evaluate(() => (window as any).__actions);
  expect(actions[0].id).toBeTruthy();
  expect(actions[1].captureId).toBe(actions[0].id);
});

test('Fast cursor window sizes to plain text, flips in place and clears on retirement',async({page},info)=>{
  await page.setViewportSize({width:380,height:320});
  await page.addInitScript(()=>{
    localStorage.setItem('nexa-theme','aurora');
    const w=window as any;
    w.__placements=[];
    w.__TAURI_INTERNALS__={
      metadata:{currentWindow:{label:'fast-pointer-reply'},currentWebview:{label:'fast-pointer-reply'}},
      transformCallback(){return 1;},unregisterCallback(){},
      async invoke(command:string,args:any){
        if(command==='fast_pointer_subscribe_cmd'){w.__reply=args.updates;return {revision:7,text:'日历在中间，笔记在右侧。',reverse:false};}
        if(command==='fast_pointer_place_cmd'){
          w.__placements.push(args);
          if(args.dismiss){w.__reply.onmessage(null);return null;}
          return args.revision>7;
        }
        if(command==='plugin:event|listen')return 1;
        return null;
      },
    };
  });
  await page.goto('/fast-pointer-reply');
  const reply=page.getByTestId('fast-pointer-reply');
  await expect(reply).toHaveText('日历在中间，笔记在右侧。');
  await expect(reply.locator('i')).toHaveCSS('background-color','rgb(255, 122, 92)');
  await expect(reply).toHaveCSS('pointer-events','none');
  await expect(reply).toHaveAttribute('data-reverse','false');
  await expect.poll(()=>page.evaluate(()=>(window as any).__placements.length)).toBe(1);
  await page.evaluate(()=>(window as any).__reply.onmessage({revision:7,text:'日历在中间，笔记在右侧。',reverse:true}));
  await expect(reply).toHaveAttribute('data-reverse','true');
  await page.evaluate(()=>new Promise<void>(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))));
  expect(await page.evaluate(()=>(window as any).__placements.length)).toBe(1);
  await page.evaluate(()=>(window as any).__reply.onmessage({revision:8,text:'点左侧工具栏里的快速选择，就可以开始选择画面中的主体。',reverse:true}));
  await expect(reply).toHaveAttribute('data-reverse','true');
  await expect.poll(()=>page.evaluate(()=>(window as any).__placements.at(-1).revision)).toBe(8);
  const last=await page.evaluate(()=>(window as any).__placements.at(-1));
  expect(last.width).toBeLessThanOrEqual(380);
  expect(last.height).toBeLessThan(160);
  await expect(reply.locator('span')).toHaveAttribute('data-remainder','');
  await page.screenshot({path:info.outputPath('fast-overlay.png'),omitBackground:true});
  await page.emulateMedia({reducedMotion:'no-preference'});
  const typing=await page.evaluate(async()=>{
    const visible:string[]=[];
    for(let i=0;i<18;i++){
      (window as any).__reply.onmessage({revision:9+i,text:'正在查看任务栏和桌面上可用的应用。'.repeat(5)+'进'.repeat(i),reverse:false});
      await new Promise(requestAnimationFrame);
      visible.push(document.querySelector('.fast-reply-line span')?.textContent??'');
    }
    return visible.filter(text=>text.startsWith('正'));
  });
  expect(typing.length).toBeGreaterThan(1);
  expect(typing.at(-1)!.length).toBeGreaterThan(typing[0].length);
  expect(typing.every((part,i)=>!i||part.startsWith(typing[i-1]))).toBe(true);
  await page.emulateMedia({reducedMotion:'reduce'});
  await page.evaluate(()=>(window as any).__reply.onmessage({revision:27,text:'<script>no HTML</script>',reverse:false}));
  await expect(reply).toHaveText('<script>no HTML</script>');
  await expect(page.locator('.fast-reply-line script')).toHaveCount(0);
  await expect(reply).toHaveCount(0,{timeout:7000});
});
