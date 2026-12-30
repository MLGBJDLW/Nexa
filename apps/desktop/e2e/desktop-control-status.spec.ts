import { expect, test } from '@playwright/test';

test('desktop overlays have a transparent first paint while the application renderer is delayed', async ({page}) => {
  await page.route('**/src/main.tsx*', route=>route.fulfill({contentType:'text/javascript',body:''}));
  for (const path of ['/desktop-control-status', '/fast-pointer-reply','/fast-drawing?session=paint']) {
    await page.goto(path);
    const splash=page.getByTestId('startup-splash');
    await expect(splash).toHaveCount(1);
    await expect(splash).toHaveCSS('display','none');
    for (const element of ['html','body','#root']) {
      await expect(page.locator(element)).toHaveCSS('background-color','rgba(0, 0, 0, 0)');
    }
  }
  await page.goto('/');
  await expect(page.getByTestId('startup-splash')).toBeVisible();
});

test('local pen is available before the first request and never starts a chat or a screen capture', async ({page})=>{
  await page.setViewportSize({width:324,height:140});
  await page.addInitScript(()=>{
    localStorage.setItem('nexa-locale','en');
    const host=window as any;
    host.calls=[];
    host.__TAURI_INTERNALS__={
      metadata:{currentWindow:{label:'desktop-control-status'},currentWebview:{label:'desktop-control-status'}},
      transformCallback(){return 1;},unregisterCallback(){},
      async invoke(command:string,args:any){
        if(command==='plugin:event|listen')return 1;
        if(command==='desktop_control_status_cmd')return [];
        if(command==='read_computer_use_panel_cmd')return {owner:'pen-test',revision:1,collapsed:false,
          data:{epoch:'one',annotationAvailable:true,canSend:true,pet:true,notice:'',busy:false,workspaceId:null}};
        if(command==='fast_drawing_cmd'){
          host.calls.push([command,args.owner,args.epoch]);
          args.updates.onmessage(true);
        }
        if(command==='computer_use_panel_action_cmd')host.calls.push([command,args.action.kind]);
        if(/agent_chat|capture_desktop|create_fast_workspace/.test(command))host.calls.push(command);
        return null;
      },
    };
  });
  await page.goto('/desktop-control-status');
  const pen=page.getByTestId('fast-draw');
  await pen.click();
  await expect(pen).toHaveAttribute('aria-pressed','true');
  await page.locator('.cu-button:has(.lucide-eraser)').click();
  expect(await page.evaluate(()=>(window as any).calls)).toEqual([
    ['fast_drawing_cmd','pen-test','one'],['computer_use_panel_action_cmd','clear'],
  ]);
});

for (const pet of [true, false]) {
  test('Nexa Mode keeps task grants off the input bar with ' + (pet ? 'the pet' : 'the logo'), async ({page}, info) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.setViewportSize({ width: 293, height: 390 });
    await page.addInitScript(enabled => {
      localStorage.setItem('nexa-locale', 'zh-CN');
      const host = window as any;
      host.actions = [];
      host.__TAURI_INTERNALS__ = {
        metadata: {currentWindow:{label:'desktop-control-status'}, currentWebview:{label:'desktop-control-status'}},
        transformCallback(){return 1;}, unregisterCallback(){},
        async invoke(command:string, args:any) {
          if (command === 'plugin:event|listen') return 1;
          if (command === 'desktop_control_status_cmd') return [];
          if (command === 'computer_use_panel_action_cmd') host.actions.push(args.action);
          if (command === 'read_computer_use_panel_cmd') return {
            owner:'fixture',revision:1,collapsed:false,
            data:{epoch:'one',workflowAvailable:true,annotationAvailable:true,canRecall:true,
              canSend:true,pet:enabled,notice:'',busy:false,workspaceId:null},
          };
          return null;
        },
      };
    }, pet);
    await page.goto('/desktop-control-status');
    const bar = page.getByTestId('computer-use-panel');
    const field = bar.getByRole('textbox');
    const grip = bar.locator('.cu-avatar');
    const tools = bar.getByTestId('fast-task-controls');
    const capture = async (state:string) => {
      expect(await bar.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
      await expect(field).toBeInViewport({ ratio: 1 });
      await expect(bar.getByTestId('fast-draw')).toBeInViewport({ ratio: 1 });
      await expect(bar.locator('.cu-bar .lucide-workflow,[title],[role=tooltip]')).toHaveCount(0);
      await page.mouse.move(1, 380);
      await bar.screenshot({ path:info.outputPath((pet ? 'pet-' : 'logo-') + state + '.png'),
        animations:'disabled', omitBackground:true });
    };
    await expect(field).toBeFocused();
    await expect(bar.getByRole('button',{name:'继续上次任务'})).toBeInViewport({ratio:1});
    await expect(grip).toHaveAttribute('aria-keyshortcuts','Shift+F10');
    await expect(grip).toHaveAttribute('aria-description',/任务与屏幕标注/);
    await capture('narrow-idle');
    await field.fill('先点历史记录再点五月再向下滚动');
    await expect(tools).toHaveCount(0);
    await expect(bar.getByTestId('fast-task-tools')).toHaveCount(0);
    await capture('narrow-draft');
    await grip.press('Shift+F10');
    if (pet) {
      const extra = bar.getByRole('button', { name:'任务与屏幕标注' });
      await expect(extra).toBeInViewport({ ratio: 1 });
      await extra.press('Enter');
    }
    await expect(tools).toBeFocused();
    await expect(bar.getByTestId('fast-task-direct')).toBeInViewport({ ratio: 1 });
    await capture('secondary');
    await page.keyboard.press('Escape');
    await expect(grip).toBeFocused();
    await expect(tools).toHaveCount(0);
    await expect(field).toHaveValue('先点历史记录再点五月再向下滚动');
    await field.fill('');
    await grip.click({button:'right'});
    if (pet) await bar.getByTestId('fast-task-tools').click();
    await bar.getByTestId('fast-task-opt-in').check();
    await tools.getByRole('button', {name:'关闭', exact:true}).click();
    await expect(field).toBeFocused();
    await page.setViewportSize({ width: 530, height: 390 });
    const query = '我已经在浏览器输入百炼了，帮我到官网查一下 Token Plan 还剩多少额度';
    await field.fill(query);
    await expect(tools).toHaveCount(0);
    await capture('wide-draft');
    await field.press('Enter');
    await expect.poll(()=>page.evaluate(()=>(window as any).actions)).toEqual([
      {kind:'submit',epoch:'one',text:query,id:expect.any(String)},
    ]);
    await expect(tools).toHaveCount(0);
  });
}

test.describe('desktop drawing at fractional scaling',()=>{
  test.use({deviceScaleFactor:1.5,viewport:{width:980,height:640}});
  test('draw, undo, clear, pin, resume and exit without sharing pointer data',async({page},info)=>{
    await page.addInitScript(()=>{
      localStorage.setItem('nexa-locale','en');
      const host=window as any;
      host.drawing=[];
      host.__TAURI_INTERNALS__={
        metadata:{currentWindow:{label:'fast-drawing'},currentWebview:{label:'fast-drawing'}},
        transformCallback(){return 1;},unregisterCallback(){},
        async invoke(command:string,args:any){
          if(command==='plugin:event|listen')return 1;
          if(command==='fast_drawing_surface_cmd'){
            if(args.updates)host.resume=args.updates.onmessage;
            if(args.action!=='keepAlive')host.drawing.push([args.action,args.token,Object.keys(args).sort()]);
          }
          return null;
        },
      };
    });
    await page.goto('/fast-drawing?session=paint');
    await page.waitForFunction(()=>!!(window as any).resume);
    const layer=page.getByTestId('desktop-ink');
    const toolbar=page.getByRole('toolbar');
    const drag=async(x:number,y:number,u:number,v:number)=>{
      await page.mouse.move(x,y);
      await page.mouse.down();
      await page.mouse.move(u,v,{steps:8});
      await page.mouse.up();
    };
    await drag(170,380,340,250);
    await expect(layer.locator('path')).toHaveAttribute('d',/^M170 380 L340 250 /);
    await toolbar.getByRole('button',{name:/Highlighter/}).click();
    await page.keyboard.down('Shift');
    await drag(370,232,547,245);
    await page.keyboard.up('Shift');
    await expect(layer.locator('polyline')).toHaveAttribute('points','370,232 547,232');
    await expect(layer.locator('polyline')).toHaveAttribute('opacity','0.43');
    await toolbar.getByRole('button',{name:'Rectangle'}).click();
    await toolbar.getByRole('button',{name:'#21e6c1'}).click();
    await drag(595,300,362,178);
    await expect(layer.locator('rect')).toHaveAttribute('x','362');
    await expect(layer.locator('rect')).toHaveAttribute('width','233');
    await expect(layer.locator('rect')).toHaveAttribute('fill','#21e6c1');
    await page.keyboard.press('Control+z');
    await expect(layer.locator('rect')).toHaveCount(0);
    await page.keyboard.press('Control+y');
    await expect(layer.locator('rect')).toHaveCount(1);
    await page.addStyleTag({content:'body::before{content:"Export selection";position:fixed;inset:0;z-index:-1;background:#edf1f7;color:#172741;padding:219px 0 0 382px;font:21px system-ui}'});
    await page.screenshot({path:info.outputPath('desktop-ink.png')});
    await toolbar.getByRole('button',{name:'Done'}).click();
    await expect(toolbar).toHaveCount(0);
    await expect(layer.locator('rect')).toHaveCount(1);
    await expect(layer).toHaveCSS('pointer-events','none');
    await page.evaluate(()=>(window as any).resume(true));
    await toolbar.getByRole('button',{name:'Clear All'}).click();
    await expect(layer.locator(':scope > *')).toHaveCount(0);
    await toolbar.getByRole('button',{name:'Undo'}).click();
    await expect(layer.locator('rect')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(toolbar).toHaveCount(0);
    expect(await page.evaluate(()=>(window as any).drawing)).toEqual([
      ['ready','paint',['action','token','updates']],['pin','paint',['action','token']],['close','paint',['action','token']],
    ]);
  });
});

test.describe('Pet over the native editor', () => {
  test.use({ deviceScaleFactor: 2, viewport: { width: 293, height: 116 } });

  test('the desktop stays visible on both sides of the Pet during hover and focus changes', async ({page}, info) => {
    await page.emulateMedia({colorScheme:'dark', reducedMotion:'reduce'});
    await page.addInitScript(() => {
      localStorage.setItem('nexa-locale', 'zh-CN');
      const host = window as any;
      host.__TAURI_INTERNALS__ = {
        metadata:{currentWindow:{label:'desktop-control-status'},currentWebview:{label:'desktop-control-status'}},
        transformCallback(){ return 1; }, unregisterCallback(){},
        async invoke(command:string, args:any) {
          if(command==='plugin:event|listen') return 1;
          if(command==='desktop_control_status_cmd') return [];
          if(command==='fit_computer_use_panel_cmd') host.__fit=args;
          if(command==='read_computer_use_panel_cmd') return {
            owner:'pet', revision:1, collapsed:false,
            data:{epoch:'one',canSend:true,canRecall:true,pet:true,notice:'',busy:false},
          };
          return null;
        },
      };
    });
    await page.goto('/desktop-control-status');
    const panel=page.getByTestId('computer-use-panel');
    const editor=panel.getByRole('textbox');
    await expect(editor).toHaveAttribute('placeholder','操作电脑');
    await expect(panel.locator('.cu-perch .cu-pet')).toBeVisible();
    await expect.poll(()=>page.evaluate(()=>(window as any).__fit?.width)).toBe(293);
    // Simulate hover/focus paints from a theme. Check the composed pixels,
    // including ancestors, inside the 132 px wide Windows region.
    await page.addStyleTag({content:'.cu-panel:hover .cu-perch, .cu-panel:focus-within {background:white}'});
    const checkClear = async () => {
      await expect(panel.locator('[title],svg title,[role=tooltip]')).toHaveCount(0);
      const png=await page.screenshot({omitBackground:true});
      const sides=await page.evaluate(async data=>{
        const image=new Image();
        image.src='data:image/png;base64,'+data;
        await image.decode();
        const canvas=document.createElement('canvas');
        canvas.width=image.width;
        canvas.height=image.height;
        const context=canvas.getContext('2d')!;
        context.drawImage(image,0,0);
        return [-1,1].map(side=>{
          const x=image.width/2+side*53*devicePixelRatio;
          const rgba=context.getImageData(x,4*devicePixelRatio,5*devicePixelRatio,12*devicePixelRatio).data;
          return rgba.some((v,i)=>i%4===3 && v!==0);
        });
      },png.toString('base64'));
      expect(sides).toEqual([false,false]);
      return png;
    };
    await editor.hover();
    await expect(panel.locator('.cu-minimize')).toHaveCSS('opacity','1');
    await checkClear();
    await editor.click();
    await expect(editor).toBeFocused();
    const focused=await checkClear();
    await info.attach('pet-editor-transparent',{body:focused,contentType:'image/png'});
    await editor.press('Tab');
    await expect(editor).not.toBeFocused();
    await checkClear();
    await editor.click();
    // A contrasting desktop makes both sides easy to review in the preview.
    await page.addStyleTag({content:'body::before{content:"";position:fixed;inset:0;z-index:-1;background:linear-gradient(120deg,#3449aa,#6175e2 55%,#283883)}'});
    await page.screenshot({path:info.outputPath('pet-editor-focus-zh.png')});
  });
});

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
  await expect(page.getByTestId('computer-use-status').locator('[title],svg title')).toHaveCount(0);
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
    await expect(page.getByRole('status').locator('.sr-only')).toHaveText('Nexa · '+label);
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
  await expect(panel.locator('[title],svg title')).toHaveCount(0);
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
  await expect(bar.locator('[title],svg title')).toHaveCount(0);
  await expect(input).toHaveAttribute('aria-description',/voice/);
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

test('Nexa Mode keeps one quiet pill and one exact Stop across desktop actions and readbacks',async({page},info)=>{
  await page.setViewportSize({width:244,height:190});
  await page.addInitScript(()=>{
    localStorage.setItem('nexa-locale','zh-CN');
    const host=window as any;
    const active={conversationId:'fast-control-test',runId:'native-run',callId:'tool',toolName:'computer_control'};
    host.__sizes=[];
    host.__stops=[];
    host.__TAURI_INTERNALS__={
      metadata:{currentWindow:{label:'desktop-control-status'},currentWebview:{label:'desktop-control-status'}},
      transformCallback(){return 1;},unregisterCallback(){},
      async invoke(command:string,args:any){
        if(command==='plugin:event|listen')return 1;
        if(command==='desktop_control_status_cmd')return [{...active,phase:'verifying',path:['click']}];
        if(command==='fit_computer_use_panel_cmd')host.__sizes.push(args);
        if(command==='stop_desktop_control_cmd'||command==='computer_use_panel_action_cmd')host.__stops.push([command,args]);
        if(command==='read_computer_use_panel_cmd'){
          let revision=0;
          const base={epoch:'current',workspaceId:active.conversationId,runId:'renderer-token',controlRunId:active.runId,canSend:true,pet:true,busy:true};
          host.__show=(data:any)=>args.updates.onmessage({owner:'owner',revision:++revision,collapsed:false,data:{...base,...data}});
          return {owner:'owner',revision,collapsed:false,data:{...base,progress:'accepted'}};
        }
        return null;
      },
    };
  });
  await page.goto('/desktop-control-status');
  const panel=page.getByTestId('computer-use-panel');
  const stop=panel.getByRole('button',{name:'停止当前操作'});
  const show=(data:object)=>page.evaluate(data=>(window as any).__show(data),data);
  await expect(panel.getByTestId('fast-activity')).toBeVisible();
  await expect(panel.locator('.cu-native')).toHaveCount(0);
  const fit=()=>page.evaluate(()=>(window as any).__sizes.at(-1));
  await expect.poll(fit).toMatchObject({layout:'idle'});
  const initial=await fit();
  await page.setViewportSize({width:initial.width,height:initial.height});
  const rect=await stop.boundingBox();
  for(const [progress,pose] of [['viewing','searching'],['operating','runningTool'],['checking','reviewing']]){
    await show({progress,path:['click']});
    await expect(panel).toHaveAttribute('data-pose',pose);
    await panel.locator('.cu-avatar').hover();
    await expect(panel.locator('[title],svg title,[role=tooltip]')).toHaveCount(0);
    await expect(panel.getByRole('textbox')).toHaveAttribute('placeholder','');
    await expect(panel.locator('.cu-state,.cu-native')).toHaveCount(0);
    await expect(panel.getByTestId('fast-progress')).toHaveClass('sr-only');
    await expect(panel).not.toContainText(/正在核对结果|正在查看画面|正在观察结果/);
    expect(await stop.boundingBox()).toEqual(rect);
    expect(await fit()).toEqual(initial);
  }
  const keys=panel.getByTestId('fast-stop-keys');
  await expect(keys).toHaveText('Esc ×2');
  for (const [operationSource,label] of [['web','直接调用'],['files','直接调用'],['native','应用接口'],['controls','原生控件'],['desktop','桌面画面']]) {
    await show({progress:'operating',operationSource});
    const source=panel.getByTestId('fast-operation-source');
    await expect(source).toBeVisible();
    await expect(source).toHaveText(label);
    expect(await source.locator('span').evaluate(node=>node.scrollWidth<=node.clientWidth)).toBeTruthy();
    expect(await stop.boundingBox()).toEqual(rect);
    expect(await fit()).toEqual(initial);
  }
  await show({progress:'checking',operationSource:'desktop',displays:{count:2,peek:1,pointer:0}});
  await expect(panel.getByTestId('control-displays').locator('b[data-pointer=true]')).toHaveCount(1);
  await expect(panel.getByTestId('control-displays').locator('b[data-peek=true]')).toHaveCount(1);
  await expect(panel.getByTestId('fast-operation-source')).toContainText('2 / 2');
  expect(await stop.boundingBox()).toEqual(rect);
  await page.mouse.move(1,1);
  await page.screenshot({path:info.outputPath('quiet-readback-zh.png'),omitBackground:true});
  await page.keyboard.press('Escape');
  await expect(keys).toHaveText('Esc ×1');
  expect(await page.evaluate(()=>(window as any).__stops)).toEqual([]);
  await stop.click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__stops)).toEqual([
    ['stop_desktop_control_cmd',{conversationId:'fast-control-test',runId:'native-run'}],
    ['computer_use_panel_action_cmd',{owner:'owner',action:{kind:'stop',runId:'renderer-token',epoch:'current'}}],
  ]);
  await expect(keys).toHaveText('Esc ×2');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect.poll(()=>page.evaluate(()=>(window as any).__stops.length)).toBe(4);
  await show({progress:'checking',notice:'无法确认输入结果，请先核对。'});
  await expect(panel.getByRole('alert')).toBeVisible();
  await expect(panel.getByTestId('fast-activity')).toHaveCount(0);
});

test('Fast cursor window sizes to plain text, flips in place and clears on retirement',async({page},info)=>{
  await page.setViewportSize({width:380,height:320});
  await page.addInitScript(()=>{
    localStorage.setItem('nexa-theme','aurora');
    const w=window as any;
    w.__placements=[];
    w.__paints=[];
    w.__paintChannel=new BroadcastChannel('nexa:bar-paint');
    w.__paintChannel.onmessage=(event:MessageEvent)=>w.__paints.push(event.data);
    w.__TAURI_INTERNALS__={
      metadata:{currentWindow:{label:'fast-pointer-reply'},currentWebview:{label:'fast-pointer-reply'}},
      transformCallback(){return 1;},unregisterCallback(){},
      async invoke(command:string,args:any){
        if(command==='fast_pointer_subscribe_cmd'){w.__reply=args.updates;return {revision:7,text:'日历在中间，笔记在右侧。',reverse:false,paint:'test-paint',presented:false};}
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
  expect(await page.evaluate(()=>(window as any).__paints)).toEqual([]);
  await page.evaluate(()=>(window as any).__reply.onmessage({revision:7,text:'日历在中间，笔记在右侧。',reverse:true,paint:'test-paint',presented:true}));
  await expect.poll(()=>page.evaluate(()=>(window as any).__paints)).toEqual(['test-paint']);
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
  await page.evaluate(()=>(window as any).__reply.onmessage({revision:27,text:'<proposed_plan>\n# 操作计划\n'+('检查窗口。'.repeat(100))+'</proposed_plan>',reverse:false}));
  await expect(reply).toHaveCount(0);
  await page.evaluate(()=>(window as any).__reply.onmessage({revision:28,text:'<think>尝试</think>\nTool use: computer_use\n<tool_call>{"action":"click"}</tool_call>\n无法确认是否发送，请先核对。',reverse:false}));
  await expect(reply).toHaveText('无法确认是否发送，请先核对。');
  await expect(reply.locator('span')).toHaveAttribute('aria-label','无法确认是否发送，请先核对。');
  await page.evaluate(()=>(window as any).__reply.onmessage({revision:29,text:'<script>no HTML</script>',reverse:false}));
  await expect(reply).toHaveText('<script>no HTML</script>');
  await expect(page.locator('.fast-reply-line script')).toHaveCount(0);
  await expect(reply).toHaveCount(0,{timeout:7000});
});
