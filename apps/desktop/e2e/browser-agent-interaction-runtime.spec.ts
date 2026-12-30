import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { expect, test } from '@playwright/test';
import { loadBrowserRuntime } from './fixtures/browser-runtime';

const source = readFileSync(join(process.cwd(), 'src-tauri', 'src', 'browser', 'scripts.rs'), 'utf8');
const runtimeSource = loadBrowserRuntime('playwright-picker-token');
const takeoverSource = source.match(/pub fn browser_takeover_script[\s\S]*?\br#"\r?\n([\s\S]*?)\r?\n"#\r?\n\s*\.replace/)?.[1]
  .replace('__NEXA_TAKEOVER_URL__', JSON.stringify('nexa-user-input://playwright-takeover-token'))
  .replace('__NEXA_TAKEOVER_TOKEN__', JSON.stringify('playwright-takeover-token'));

if (!runtimeSource) throw new Error('Could not extract the native Browser Workspace interaction runtime');
if (!takeoverSource) throw new Error('Could not extract the native Browser Workspace takeover guard');

// Match visible native WebViews: headless Chromium otherwise hides scrollbar chrome.
test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] } });

test('Fast visual witness exports only the pre-capture checks and keeps the observed ref live',async({page})=>{
  await page.setContent('<button id="go">Preview</button><p>Offscreen text never returned by the witness.</p>');
  await page.addScriptTag({content:runtimeSource});
  const result=await page.evaluate(()=>{
    const runtime=(window as any).__NEXA_BROWSER_RUNTIME__;
    const first=runtime.observe();
    const witness=runtime.observe({},true,true);
    const ref=first.elements[0].ref;
    const point={x:20,y:14};
    const before=runtime.resolveObservedPointer({...first,action:'click',point});
    const confirm=runtime.observe();
    document.querySelector('button')!.setAttribute('aria-label','Updated label');
    const altered=runtime.observe({},true,true);
    return {
      keys:Object.keys(witness).sort(),same:before===ref&&confirm.elements[0].ref===ref,
      interaction:witness.interactionFingerprint===confirm.interactionFingerprint,
      coordinates:witness.coordinateFingerprint===confirm.coordinateFingerprint,
      epoch:witness.userEpoch===confirm.userEpoch,
      changed:altered.interactionFingerprint!==witness.interactionFingerprint,
    };
  });
  expect(result).toEqual({keys:['coordinateFingerprint','interactionFingerprint','opaqueAreas','privateInputVisible','readyState','textMatch','url','userEpoch'],
    same:true,interaction:true,coordinates:true,epoch:true,changed:true});
});

test('Fast tab detects private fields before and after capture and refuses their points', async ({page}) => {
  await page.setContent('<main></main>');
  await page.addScriptTag({ content: runtimeSource });
  const result = await page.evaluate(() => {
    const runtime = (window as any).__NEXA_BROWSER_RUNTIME__;
    const root = document.querySelector('main')!.attachShadow({ mode: 'open' });
    const input = document.createElement('input');
    input.value = 'fixture-private-value';
    root.append(input);
    return ['current-password', 'section-b billing cc-number', 'one-time-code', 'password','Card number','验证码'].map(kind => {
      const labelOnly=kind==='Card number'||kind==='验证码';
      input.setAttribute('aria-label',labelOnly?kind:'');
      input.type = kind === 'password' ? kind : 'text';
      input.setAttribute('autocomplete', kind === 'password' || labelOnly ? 'off' : kind);
      input.hidden = true;
      const hidden = runtime.observe({}, true, true);
      input.hidden = false;
      const before = runtime.observe({}, true, true);
      const after = runtime.observe();
      const { x, y } = input.getBoundingClientRect();
      let refused = false;
      try { runtime.resolveObservedPointer({ ...after, action: 'click', point: { x: x + 4, y: y + 4 } }); }
      catch (error) { refused = String(error).includes('private inputs'); }
      return !hidden.privateInputVisible && before.privateInputVisible && after.viewport.privateInputVisible &&
        refused && !JSON.stringify(after).includes(input.value);
    });
  });
  expect(result).toEqual([true, true, true, true, true, true]);
  // Edge can wait indefinitely for the sandbox's load event after document.write.
  // Navigate a fresh document and check that the inaccessible field actually loaded.
  const fixture = '<iframe sandbox srcdoc="<input autocomplete=cc-number>"></iframe>';
  await page.goto('data:text/html,' + encodeURIComponent(fixture));
  await expect(page.frameLocator('iframe').locator('input[autocomplete="cc-number"]')).toHaveCount(1);
  await page.addScriptTag({content:runtimeSource});
  const regions = await page.evaluate(() => {
    const runtime = (window as any).__NEXA_BROWSER_RUNTIME__;
    return [runtime.observe({}, true, true).opaqueAreas, runtime.observe().viewport.opaqueAreas];
  });
  expect(regions[0]).toHaveLength(1);
  expect(regions[1]).toEqual(regions[0]);
});

for (const dpr of [1, 1.25, 1.5, 2]) {
  test(`Fast tab preserves a nested hit at eight real viewport sizes with DPR ${dpr}`, async ({ browser }, info) => {
    test.setTimeout(90_000);
    const context = await browser.newContext({ deviceScaleFactor: dpr, offline: true });
    const page = await context.newPage();
    const measurements = [];
    try {
      await page.setContent(`<style>body{margin:0}button{position:absolute;left:71%;top:64%;width:121px;height:58px;
        padding:0;border:0}span{display:block;height:100%;width:100%}</style>
        <button><span tabindex="0">Nested hit</span></button>
        <script>window.seen=[];document.addEventListener('click',e=>window.seen.push([e.target.tagName,e.isTrusted,e.clientX,e.clientY]));</script>`);
      await page.addScriptTag({content:runtimeSource});
      for (const width of [640, 960, 1280, 1920]) for (const ratio of [9, 10]) {
        const height = width * ratio / 16;
        await page.setViewportSize({width, height});
        const png = await page.screenshot({type:'png',scale:'device'});
        const size = [png.readUInt32BE(16),png.readUInt32BE(20)];
        expect(size).toEqual([Math.round(width*dpr),Math.round(height*dpr)]);
        const target = await page.evaluate(({width,height,size})=>{
          const runtime = (window as any).__NEXA_BROWSER_RUNTIME__;
          const observation = runtime.observe();
          const button = document.querySelector('button')!.getBoundingClientRect();
          // Pick an intentionally off-center point. Snapping to the ref's
          // center would be a different click despite targeting the same DOM.
          const cx=button.left+26,cy=button.top+17;
          const contentHeight=Math.round(size[1]*Math.min(1,1280/size[0],1242/size[1]));
          const gx=Math.round(cx/width*1000);
          const gy=Math.round((38+cy/height*(contentHeight-1))/(contentHeight+37)*1000);
          const point={x:gx/1000*width,y:(gy/1000*(contentHeight+37)-38)/(contentHeight-1)*height};
          const input={...observation,action:'click',observedPoint:true,point,button:'left',modifiers:[]};
          const ref=runtime.resolveObservedPointer(input);
          const expected=observation.elements.find((e:any)=>e.ref===ref);
          const prepared=runtime.prepareNativePointer({...input,targetRef:ref,expected});
          return {cx,cy,point,tag:expected.tag,bounds:prepared.bounds,refs:observation.elements.length};
        },{width,height,size});
        expect(target.refs).toBe(2);
        expect(target.tag).toBe('button');
        expect(target.bounds).toEqual({...target.point,width:0,height:0});
        await page.mouse.click(target.bounds.x,target.bounds.y);
        const clicks=await page.evaluate(()=>(window as any).seen.splice(0));
        expect(clicks).toHaveLength(1);
        expect(clicks[0].slice(0,2)).toEqual(['SPAN',true]);
        const error=Math.hypot(clicks[0][2]-target.cx,clicks[0][3]-target.cy);
        expect(error).toBeLessThan(2.6);
        measurements.push({width,height,dpr,size,error});
      }
      await info.attach('capture-to-viewport.json',{body:JSON.stringify(measurements),contentType:'application/json'});
      console.log('Fast tab CSS residual',dpr,Math.max(...measurements.map(m=>m.error)));
    } finally {await context.close();}
  });
}

test('Fast tab refuses overlays, stale controls and takeover before a synthetic fallback', async ({page}) => {
  await page.setContent(`<style>body{margin:0}button,aside{position:absolute;inset:0 auto auto 0;width:220px;height:90px}
    aside{z-index:2;background:white}span{display:block;width:100%;height:100%}</style>
    <button><span tabindex="0">Nested</span></button>
    <script>window.seen=[];document.addEventListener('click',e=>window.seen.push([e.target.tagName,e.isTrusted,e.clientX,e.clientY]));</script>`);
  await page.addScriptTag({content:runtimeSource});
  const result=await page.evaluate(()=>{
    const runtime=(window as any).__NEXA_BROWSER_RUNTIME__;
    const input=()=>({...runtime.observe(),point:{x:33,y:37},observedPoint:true,action:'click',button:'left',modifiers:[]});
    const bind=()=>{
      const args=input();
      const targetRef=runtime.resolveObservedPointer(args);
      return {...args,targetRef,expected:args.elements.find((e:any)=>e.ref===targetRef)};
    };
    const rejected=(fn:()=>void)=>{try{fn();return false;}catch{return true;}};
    const old=bind();
    const shield=document.createElement('aside');
    document.body.append(shield);
    const lateOverlay=rejected(()=>runtime.act(old));
    const visibleOverlay=rejected(()=>bind());
    shield.remove();
    const button=document.querySelector('button')!;
    button.disabled=true;
    const disabled=rejected(()=>bind());
    button.disabled=false;
    const before=bind();
    button.setAttribute('aria-label','Different operation');
    const aria=rejected(()=>runtime.act(before));
    const taken=bind();
    runtime.invalidateForUserTakeover();
    const user=rejected(()=>runtime.act(taken));
    const fresh=bind();
    runtime.act(fresh);
    return {lateOverlay,visibleOverlay,disabled,aria,user,seen:(window as any).seen};
  });
  expect(result).toEqual({lateOverlay:true,visibleOverlay:true,disabled:true,aria:true,user:true,seen:[['BUTTON',false,33,37]]});
});

test('Fast tab follows the observed control through open shadow roots and scaled same-origin frames',async ({page})=>{
  await page.setContent(`<div id="host"></div><iframe style="position:absolute;left:40px;top:170px;border:4px solid;transform:scale(1.25);transform-origin:0 0"></iframe>`);
  await page.evaluate(()=>{
    const host=document.getElementById('host')!;
    host.attachShadow({mode:'open'}).innerHTML='<button style="width:160px;height:64px">Shadow</button>';
    document.querySelector('iframe')!.contentDocument!.body.innerHTML='<button style="width:160px;height:64px">Frame</button>';
  });
  await page.addScriptTag({content:runtimeSource});
  const names=await page.evaluate(()=>{
    const runtime=(window as any).__NEXA_BROWSER_RUNTIME__;
    const obs=runtime.observe();
    return [{x:42,y:28},{x:85,y:210}].map(point=>{
      const input={...obs,point,observedPoint:true,action:'click'};
      const targetRef=runtime.resolveObservedPointer(input);
      const expected=obs.elements.find((e:any)=>e.ref===targetRef);
      runtime.prepareNativePointer({...input,targetRef,expected});
      return expected.name;
    });
  });
  expect(names).toEqual(['Shadow','Frame']);
});

test('Video cards accept exactly one direct coordinate click per observation in both modes', async ({page}, info) => {
  // No network or media autoplay. The card IDs are known to the test but the
  // runtime receives only a screenshot point and a fresh observation.
  await page.setContent('<style>body{margin:0}button{width:280px;height:160px;margin:10px}canvas{display:block;width:100%;height:120px}</style>'
    + ['First','Second','Third'].map(name => '<button><canvas></canvas>'+name+'</button>').join(''));
  await page.addScriptTag({content:runtimeSource});
  await page.evaluate(() => {
    const hits: string[] = [];
    (window as any).__hits = hits;
    document.querySelectorAll('button').forEach(button => button.addEventListener('click', () => {
      hits.push(button.textContent!);
    }));
  });
  const timings: Record<string,number[]> = {standard:[],fast:[]};
  const expected: string[] = [];
  for (const mode of ['standard','fast']) {
    for (let index=0; index<10; index++) {
      const x = index % 2 ? 750 : 150;
      const start = performance.now();
      const id = mode + index;
      const action = await page.evaluate(({x,id,mode}) => {
        const runtime = (window as any).__NEXA_BROWSER_RUNTIME__ as BrowserBridge;
        const point = {x,y:65};
        const observation = runtime.observe();
        const input = {...observation,action:'click',point,coordinateOnly:true,targetRef:'',button:'left',
          modifiers:[],presentationId:id,showCursor:true,fastFeedback:mode==='fast'};
        const expected = runtime.resolvePointerTarget(input, point);
        const resolved = {...input,expected,targetRef:expected.ref};
        runtime.previewAction(resolved);
        return resolved;
      },{x,id,mode});
      await page.waitForFunction(id => (window as any).__NEXA_BROWSER_RUNTIME__.presentationStatus(id).status === 'arrived',id);
      const target = await page.evaluate(input => (window as any).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input).bounds,action);
      await page.mouse.click(target.x,target.y);
      timings[mode].push(Math.round(performance.now()-start));
      expected.push(index % 2 ? 'Third' : 'First');
      expect(await page.evaluate(() => (window as any).__hits)).toEqual(expected);
      await page.evaluate(id => (window as any).__NEXA_BROWSER_RUNTIME__.finishPresentation(id), id);
    }
  }
  await info.attach('observation-through-click-ms',{body: JSON.stringify(timings),contentType:'application/json'});
  console.log('Local observation through click, milliseconds',JSON.stringify(timings));
});

test('Browser pages retain draggable vertical and horizontal scrollbars', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 700, height: 500 });
  await page.setContent(`<!doctype html><style>
    html { scrollbar-width: none; }
    *::-webkit-scrollbar { display: none; width: 0; height: 0; }
    body { margin: 0; }
    main { width: 1600px; height: 1800px; background: linear-gradient(135deg, #e0f2fe, #c4b5fd); }
  </style><main>Wide and tall browser page</main>`);
  const gutters = () => page.evaluate(() => ({
    vertical: innerWidth - document.documentElement.clientWidth,
    horizontal: innerHeight - document.documentElement.clientHeight,
  }));
  await expect.poll(gutters).toEqual({ vertical: 0, horizontal: 0 });
  await page.addScriptTag({ content: runtimeSource });
  await expect.poll(gutters).toEqual({ vertical: 12, horizontal: 12 });
  const userEpoch = () => page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.observe().userEpoch);
  const beforeDrag = await userEpoch();
  await page.mouse.move(694, 50);
  await page.mouse.down();
  await page.mouse.move(694, 330, { steps: 8 });
  await page.mouse.up();
  await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(400);
  await page.mouse.move(70, 494);
  await page.mouse.down();
  await page.mouse.move(430, 494, { steps: 8 });
  await page.mouse.up();
  await expect.poll(() => page.evaluate(() => scrollX)).toBeGreaterThan(400);
  await expect.poll(userEpoch).toBeGreaterThan(beforeDrag);
  await page.screenshot({ path: testInfo.outputPath('browser-scrollbars.png') });
  // Modal scroll locks belong to the page; restoring chrome must not unlock it.
  await page.evaluate(() => { document.documentElement.style.overflow = 'hidden'; });
  await expect.poll(gutters).toEqual({ vertical: 0, horizontal: 0 });
});

test('Portable input exposes custom options, respects editor cancellation and scrolls the target pane', async ({ page }) => {
  await page.setContent(`<div style="height:80px;overflow:auto" id="pane">
    <div role="option">Choice</div><div style="height:400px"></div></div>
    <div contenteditable aria-label="Editor"><b>original</b></div>`);
  await page.addScriptTag({ content: runtimeSource });
  const evidence = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const act = (role: string, action: string, fields: Record<string, unknown>) => {
      const observation = bridge.observe();
      const expected = observation.elements.find(el => el.role === role || el.name === role)!;
      bridge.act({ ...observation, expected, targetRef: expected.ref, action, button: 'left', modifiers: [], ...fields });
    };
    act('option', 'scroll', { scrollY: 60 });
    const editor = document.querySelector<HTMLElement>('[contenteditable]')!;
    editor.addEventListener('beforeinput', event => event.preventDefault(), { once: true });
    act('Editor', 'type', { text: 'blocked' });
    const afterCancel = editor.innerHTML;
    act('Editor', 'type', { text: 'replacement' });
    return { afterCancel, text: editor.innerText, pane: document.getElementById('pane')!.scrollTop, page: scrollY };
  });
  expect(evidence).toEqual({ afterCancel: '<b>original</b>', text: 'replacement', pane: 60, page: 0 });
});

test('Portable observed gestures preserve the indicated pixel, button, count and wheel destination', async ({ page }) => {
  await page.setContent('<style>body{margin:0} #outer{height:180px;overflow:auto} #inner{height:100px;overflow:auto} button,input{display:block;width:140px;height:30px}</style>' +
    '<div id="outer"><div id="inner"><button>Target</button><input aria-label="Search"><div style="height:300px"></div>' +
    '<button>Last</button></div><div style="height:650px"></div></div>');
  await page.addScriptTag({ content: runtimeSource });
  const result = await page.evaluate(() => {
    const bridge = (window as any).__NEXA_BROWSER_RUNTIME__;
    const outer = document.getElementById('outer')!;
    const inner = document.getElementById('inner')!;
    const field = document.querySelector('input')!;
    const events: string[] = [];
    for (const type of ['contextmenu', 'click', 'dblclick']) {
      document.querySelector('button')!.addEventListener(type, event => {
        const mouse = event as MouseEvent;
        events.push([type, mouse.button, mouse.detail, mouse.clientX].join('/'));
        event.preventDefault();
      });
    }
    const act = (action: string, element: Element, fields: Record<string, unknown> = {}) => {
      const observation = bridge.observe();
      const rect = element.getBoundingClientRect();
      const point = { x: rect.left + 12, y: rect.top + 13 };
      const input = { ...observation, action, observedPoint: true, point, ...fields };
      const targetRef = bridge.resolveObservedPointer(input);
      const expected = observation.elements.find((el: { ref: string }) => el.ref === targetRef);
      bridge.act({ ...input, targetRef, expected });
    };
    act('click', document.querySelector('button')!, { button: 'right' });
    act('double_click', document.querySelector('button')!, { button: 'left' });
    field.addEventListener('mousedown', event => event.preventDefault(), { once: true });
    act('click', field);
    const cancelledFocus = document.activeElement === field;
    act('click', field);
    const hasFocus = document.activeElement === field;
    act('scroll', field, { scrollY: 100 });
    const firstWheel = [inner.scrollTop, outer.scrollTop];
    inner.scrollTop = inner.scrollHeight;
    inner.style.overscrollBehaviorY = 'contain';
    act('scroll', inner.lastElementChild!, { scrollY: 100 });
    const contained = outer.scrollTop;
    inner.style.overscrollBehaviorY = 'auto';
    act('scroll', inner.lastElementChild!, { scrollY: 100 });
    return { events, cancelledFocus, hasFocus, firstWheel, contained, chained: outer.scrollTop };
  });
  expect(result).toEqual({
    events: ['contextmenu/2/1/12', 'click/0/1/12', 'click/0/2/12', 'dblclick/0/2/12'],
    cancelledFocus: false, hasFocus: true, firstWheel: [100, 0], contained: 0, chained: 100,
  });
});

test('Capture without feedback does not depend on animation frames', async ({ page }) => {
  await page.setContent('<button>Target</button>');
  await page.addScriptTag({ content: runtimeSource });
  const status = await page.evaluate(() => {
    window.requestAnimationFrame = () => 1;
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    bridge.beginCapture('no-feedback');
    return bridge.captureStatus('no-feedback').status;
  });
  expect(status).toBe('ready');
});

test('Portable press delivers SPA shortcuts, respects cancelled edits and deletes at the caret', async ({page}) => {
  await page.setContent('<input aria-label="Search"><textarea aria-label="Message"></textarea><form><input aria-label="Form field"><button>Submit</button></form><div contenteditable aria-label="Draft">draft</div>');
  await page.addScriptTag({content:runtimeSource});
  const result = await page.evaluate(() => {
    const bridge = (window as unknown as {__NEXA_BROWSER_RUNTIME__:BrowserBridge}).__NEXA_BROWSER_RUNTIME__;
    const press = (name:string, key:string, modifiers:string[] = []) => {
      const observation = bridge.observe();
      const target = observation.elements.find(item => item.name === name)!;
      bridge.act({...observation, targetRef:target.ref, expected:target, action:'press', key, modifiers, button:'left'});
    };
    const field = document.querySelector('input')!;
    const area = document.querySelector('textarea')!;
    const form = document.querySelector('form')!;
    const keys:string[] = [], inputTypes:string[] = [];
    let submissions = 0;
    field.addEventListener('keydown', event => keys.push([event.key, event.code, event.ctrlKey, event.shiftKey].join('/')));
    field.addEventListener('keyup', event => keys.push('up/' + event.key));
    field.addEventListener('beforeinput', event => inputTypes.push(event.inputType));
    form.addEventListener('submit', event => { event.preventDefault(); submissions++; });
    press('Search', 'Enter');
    press('Search', 'k', ['Control', 'Shift']);
    press('Form field', 'Enter', ['Control']);
    const modifiedSubmits = submissions;
    press('Form field', 'Enter');
    field.focus();
    field.value = 'A😀BC';
    field.setSelectionRange(3, 3);
    press('Search', 'Backspace');
    const afterEmoji = field.value;
    field.addEventListener('keydown', event => event.preventDefault(), {once:true});
    press('Search', 'Delete');
    field.addEventListener('beforeinput', event => event.preventDefault(), {once:true});
    press('Search', 'Delete');
    const afterCancelled = field.value;
    press('Search', 'Delete');
    const afterDelete = field.value;
    field.value = 'A😀BC';
    field.setSelectionRange(3, 3);
    press('Search', 'ArrowLeft');
    const afterLeft = field.selectionStart;
    press('Search', 'ArrowRight', ['Shift']);
    const extended = field.value.slice(field.selectionStart!, field.selectionEnd!);
    press('Search', 'Home');
    const home = field.selectionStart;
    press('Search', 'End');
    const end = field.selectionStart;
    field.value = 'first second';
    field.setSelectionRange(field.value.length, field.value.length);
    press('Search', 'Backspace', [navigator.platform.includes('Mac') ? 'Alt' : 'Control']);
    const afterWord = field.value;
    press('Search', 'a', ['Control']);
    press('Search', 'Delete');
    area.focus();
    area.value = 'one\nsecond\nthree';
    area.setSelectionRange(7, 7);
    press('Message', 'Home');
    press('Message', 'End', ['Shift']);
    const selectedLine = area.value.slice(area.selectionStart, area.selectionEnd);
    area.value = 'ab';
    area.setSelectionRange(1, 1);
    press('Message', 'Enter');
    press('Message', 'Tab', ['Shift']);
    const afterTab = document.activeElement === field;
    const draft = document.querySelector<HTMLElement>('[contenteditable]')!;
    draft.focus();
    getSelection()!.selectAllChildren(draft);
    press('Draft', 'Backspace');
    return {keys, inputTypes, modifiedSubmits, submissions, afterEmoji, afterCancelled, afterDelete, afterWord, afterLeft, extended, home, end, selectedLine,
      cleared:field.value, newline:area.value, afterTab, draft:draft.textContent};
  });
  expect(result.keys.slice(0,4)).toEqual(['Enter/Enter/false/false', 'up/Enter', 'K/KeyK/true/true', 'up/K']);
  expect(result.inputTypes).toContain('deleteWordBackward');
  expect(result).toMatchObject({modifiedSubmits:0, submissions:1, afterEmoji:'ABC', afterCancelled:'ABC',
    afterDelete:'AC', afterWord:'first ', afterLeft:1, extended:'😀', home:0, end:5, selectedLine:'second', cleared:'', newline:'a\nb', afterTab:true, draft:''});
});

test('Already satisfied form actions report no input and dispatch no events', async ({ page }) => {
  await page.setContent('<input type="checkbox" checked aria-label="Ready"><select aria-label="Choice"><option selected value="a">A</option><option value="b">B</option></select>');
  await page.addScriptTag({ content: runtimeSource });
  const results = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    let events = 0;
    for (const type of ['input', 'change', 'click']) document.addEventListener(type, () => events++);
    const act = (action: string, name: string, extra: object) => {
      const observation = bridge.observe();
      const target = observation.elements.find(element => element.name === name)!;
      return bridge.act({ ...observation, action, targetRef: target.ref, expected: target, button: 'left', modifiers: [], ...extra });
    };
    const checked = act('set_checked', 'Ready', { checked: true });
    const selected = act('select', 'Choice', { value: 'a' });
    const changed = act('select', 'Choice', { value: 'b' });
    return { checked, selected, changed, events };
  });
  expect(results.checked).toEqual({ inputSent: false });
  expect(results.selected).toEqual({ inputSent: false });
  expect(results.changed).toEqual({ inputSent: true });
  expect(results.events).toBe(2);
});

test('Only the agent cursor is shown until takeover, cancellation, capture or timeout', async ({page}) => {
  await page.setContent('<button style="margin:50px;cursor:crosshair">Calendar</button>');
  await page.addScriptTag({content:runtimeSource});
  const target = page.locator('button');
  const installed = await page.evaluate(() => document.adoptedStyleSheets.length);
  const before = await observe(page);
  const preview = (id:string) => page.evaluate(input => {
    const bridge = (window as any).__NEXA_BROWSER_RUNTIME__ as BrowserBridge;
    bridge.previewAction(input);
  }, {...actionInput(before,'click',before.elements[0].ref),showCursor:true,fastFeedback:true,presentationId:id});
  await preview('first');
  await expect(target).toHaveCSS('cursor','none');
  await preview('second');
  await page.evaluate(() => (window as any).__NEXA_BROWSER_RUNTIME__.cancelPresentation('first'));
  await expect(target).toHaveCSS('cursor','none');
  await page.evaluate(() => (window as any).__NEXA_BROWSER_RUNTIME__.cancelPresentation('second'));
  await expect(target).toHaveCSS('cursor','crosshair');
  await preview('current');
  await page.evaluate(() => (window as any).__NEXA_BROWSER_RUNTIME__.finishPresentation('current'));
  await page.mouse.move(352,153);
  await expect(target).toHaveCSS('cursor','crosshair');
  await expect(page.locator('[data-nexa-agent-cursor]')).toHaveCount(0);
  await preview('capture');
  await page.evaluate(() => {
    const bridge = (window as any).__NEXA_BROWSER_RUNTIME__;
    bridge.beginCapture('s');
    bridge.endCapture('s');
  });
  await expect(target).toHaveCSS('cursor','crosshair');
  await preview('orphan');
  await expect(target).toHaveCSS('cursor','none');
  await expect(target).toHaveCSS('cursor','crosshair',{timeout:3500});
  await expect(page.locator('[data-nexa-agent-cursor]')).toHaveCount(0);
  expect(await page.evaluate(() => document.adoptedStyleSheets.length)).toBe(installed);
});

test('Preview introduces no second pointer and ignores stale cancellation', async ({ page }) => {
  await page.setContent('<button style="margin:100px">Target</button>');
  await page.addScriptTag({ content: runtimeSource });
  const observation = await observe(page);
  const input = { ...actionInput(observation, 'click', observation.elements[0].ref), presentationId: 'first' };
  expect(await page.evaluate(value => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.validateAction(value), input)).toBe(true);
  const preview = await page.evaluate(value => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.previewAction(value), input);
  expect(preview.durationMs).toBe(0);
  await expect(page.locator('[data-nexa-agent-cursor]')).toHaveCount(0);
  await page.evaluate(value => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    bridge.previewAction({ ...value, presentationId: 'second' });
    bridge.cancelPresentation('first');
  }, input);
  expect(await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.presentationStatus('first').status)).toBe('unavailable');
  await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.invalidateForUserTakeover());
  expect(await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.presentationStatus('second').status)).toBe('cancelled');
});

test('Tab cursor yields to nested capture scopes and is removed on cancellation', async ({ page }, testInfo) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setContent('<body style="margin:0;background:white"><button style="margin:100px">Target</button></body>');
  await page.addScriptTag({ content: runtimeSource });
  const baseline = await page.screenshot();
  const observation = await observe(page);
  const input = { ...actionInput(observation, 'click', observation.elements[0].ref), presentationId: 'capture', showCursor: true };
  await page.evaluate(value => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.previewAction(value), input);
  await expect(page.locator('[data-nexa-agent-cursor]')).toBeVisible();
  await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    bridge.beginCapture('outer'); bridge.beginCapture('inner');
  });
  await expect.poll(() => page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.captureStatus('inner').status)).toBe('ready');
  const hidden = await page.screenshot({ path: testInfo.outputPath('feedback-free-capture.png') });
  expect(hidden.equals(baseline)).toBe(true);
  await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.endCapture('inner'));
  await expect(page.locator('[data-nexa-agent-cursor]')).toBeHidden();
  await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.endCapture('outer'));
  await expect(page.locator('[data-nexa-agent-cursor]')).toBeVisible();
  await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.cancelPresentation('capture'));
  await expect(page.locator('[data-nexa-agent-cursor]')).toHaveCount(0);
  expect((await page.screenshot()).equals(baseline)).toBe(true);
});

test('WebView click coordinates and painted hotspot agree inside a zoomed modal after scrolling', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setContent(`<style>html{zoom:1.25} body{height:1800px} dialog{position:fixed;margin:0;inset:64px auto auto 94px;transform:translate(18px,12px) scale(1.1);transform-origin:0 0} button{width:116px;height:52px}</style>
    <dialog><button id="target">Confirm</button><button>Nearby</button></dialog>
    <script>scrollTo(0,250);document.querySelector('dialog').showModal();window.hits=[];
      document.addEventListener('click',e=>window.hits.push({id:e.target.id,x:e.clientX,y:e.clientY,trusted:e.isTrusted,detail:e.detail}));</script>`);
  await page.addScriptTag({ content: runtimeSource });
  const observation = await observe(page);
  const target = observation.elements.find(e => e.name === 'Confirm')!;
  const clip = { x: Math.floor(target.bounds.x + target.bounds.width / 2) + 2, y: Math.floor(target.bounds.y + target.bounds.height / 2) + 4, width: 4, height: 6 };
  const baseline = await page.screenshot({ clip });
  const input = { ...actionInput(observation, 'click', target.ref), presentationId: 'zoomed-modal', showCursor: true };
  const geometry = await page.evaluate(input => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    bridge.previewAction(input);
    const prepared = bridge.prepareNativePointer(input);
    const tip = document.querySelector<SVGPathElement>('[data-nexa-agent-cursor] path')!;
    const painted = tip.getPointAtLength(0).matrixTransform(tip.getScreenCTM()!);
    return { x: prepared.bounds.x + prepared.bounds.width / 2, y: prepared.bounds.y + prepared.bounds.height / 2, painted: { x: painted.x, y: painted.y }, scroll: scrollY,
      hit: document.elementFromPoint(painted.x, painted.y)?.id,
      focused: document.activeElement?.id,
      physicalCursor: getComputedStyle(document.querySelector('#target')!).cursor,
    };
  }, input);
  expect(geometry.scroll).toBeGreaterThan(0);
  expect(geometry.hit).toBe('target');
  expect(geometry.focused).toBe('target');
  expect(geometry.physicalCursor).toBe('none');
  const paintedPixels = await page.screenshot({ clip });
  expect(paintedPixels.equals(baseline)).toBe(false);
  await testInfo.attach('pixels-next-to-arrow-tip.png', { body: paintedPixels, contentType: 'image/png' });
  // The button logs browser-delivered and portable DOM clicks independently.
  const pulse = await page.evaluate(input => {
    (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input);
    const circle = document.querySelector<SVGCircleElement>('[data-nexa-agent-click] circle')!;
    const center = new DOMPoint(circle.cx.baseVal.value, circle.cy.baseVal.value).matrixTransform(circle.getScreenCTM()!);
    return { x: center.x, y: center.y };
  }, input);
  await page.mouse.click(geometry.x, geometry.y);
  await expect(page.locator('#target')).not.toHaveCSS('cursor','none');
  const hits = await page.evaluate(() => (window as unknown as { hits: Array<{id:string;x:number;y:number;trusted:boolean;detail:number}> }).hits);
  expect(hits.map(event => [event.id, event.trusted, event.detail])).toEqual([['target', false, 1], ['target', true, 1]]);
  for (const point of [geometry.painted, pulse, ...hits]) {
    expect(Math.abs(point.x - geometry.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(point.y - geometry.y)).toBeLessThanOrEqual(1);
  }
});

test('Portable DOM click rechecks the visible hit target before activation', async ({ page }) => {
  await page.setContent('<button onclick="this.value=\'sent\'">Covered action</button><div style="position:fixed;inset:0"></div>');
  await page.addScriptTag({ content: runtimeSource });
  const observation = await observe(page);
  const input = actionInput(observation, 'click', observation.elements.find(e => e.name === 'Covered action')!.ref);
  await expect(page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input), input))
    .rejects.toThrow('covered by another element');
  expect(await page.locator('button').evaluate(button => (button as HTMLButtonElement).value)).toBe('');
});

test('WebView shows the agent travelling to the next target before committing input', async ({ page }) => {
  await page.setContent('<button>First</button><button style="margin-left:550px">Second</button>');
  await page.addScriptTag({ content: runtimeSource });
  const observation = await observe(page);
  const first = { ...actionInput(observation, 'move', observation.elements[0].ref), presentationId: 'one', showCursor: true };
  const second = { ...actionInput(observation, 'click', observation.elements[1].ref), presentationId: 'two', showCursor: true };
  await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.previewAction(input), first);
  const cursor = page.locator('[data-nexa-agent-cursor]');
  await expect(cursor).toBeVisible();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.presentationStatus('one').status)).toBe('arrived');
  const start = (await cursor.boundingBox())!;
  const progress = await page.evaluate(input => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    bridge.cancelPresentation('one');
    return bridge.previewAction(input);
  }, second);
  expect(progress.durationMs).toBeGreaterThan(100);
  await expect.poll(() => page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.presentationStatus('two').status)).toBe('arrived');
  expect((await cursor.boundingBox())!.x - start.x).toBeGreaterThan(500);
  const fast = await page.evaluate(input => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const started = bridge.previewAction(input);
    const cursor = document.querySelector('[data-nexa-agent-cursor]')!;
    const animation = cursor.getAnimations()[0];
    animation.pause();
    animation.currentTime = started.durationMs / 2;
    const { x, y } = cursor.getBoundingClientRect();
    const status = bridge.presentationStatus('fast').status;
    animation.play();
    return { ...started, x, y, status };
  }, { ...first, presentationId: 'fast', fastFeedback: true });
  expect(fast.durationMs).toBeGreaterThanOrEqual(60);
  expect(fast.durationMs).toBeLessThanOrEqual(145);
  expect(fast.status).toBe('pending');
  expect(fast.x).toBeGreaterThan(start.x + 20);
  expect(fast.x).toBeLessThan(start.x + 500);
  expect(fast.y).toBeGreaterThan(start.y + 3);
  await expect.poll(() => page.evaluate(() => (window as any).__NEXA_BROWSER_RUNTIME__.presentationStatus('fast')))
    .toEqual({id:'fast',status:'arrived'});
  expect((await cursor.boundingBox())!.x).toBeCloseTo(start.x, 0);
  expect((await cursor.boundingBox())!.y).toBeCloseTo(start.y, 0);
  const system = await page.evaluate(input => (window as any).__NEXA_BROWSER_RUNTIME__.previewAction(input),
    {...second, presentationId:'physical', showCursor:false, systemPointer:true, fastFeedback:true});
  expect(system.durationMs).toBe(0);
  await expect(cursor).toHaveCount(0);
  await page.emulateMedia({reducedMotion:'reduce'});
  const reduced = await page.evaluate(input => (window as any).__NEXA_BROWSER_RUNTIME__.previewAction(input),
    {...first, presentationId:'quiet', fastFeedback:true});
  expect(reduced.durationMs).toBe(0);
  await expect(cursor).toBeVisible();
  await page.emulateMedia({reducedMotion:'no-preference'});
  await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.invalidateForUserTakeover());
  await expect(cursor).toHaveCount(0);
  const fresh = await observe(page);
  const interrupted = { ...actionInput(fresh, 'move', fresh.elements[0].ref), presentationId: 'interrupted', showCursor: true };
  await page.evaluate(input => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    bridge.previewAction(input);
    document.querySelector('[data-nexa-agent-cursor]')!.getAnimations()[0].cancel();
  }, interrupted);
  await expect.poll(() => page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.presentationStatus('interrupted').status)).toBe('cancelled');
  await expect(cursor).toHaveCount(0);
});

for (const legacyHistory of [false, true]) {
  test(`Same-document navigation retires observed and prepared targets (${legacyHistory ? 'History API' : 'Navigation API'})`, async ({ page }) => {
    if (legacyHistory) {
      await page.addInitScript(() => Object.defineProperty(window, 'navigation', { value: undefined }));
    }
    await page.route('**/history-fixture', route => route.fulfill({
      contentType: 'text/html', body: '<select aria-label="View"><option>A</option><option>B</option></select>',
    }));
    await page.goto('/history-fixture');
    await page.addScriptTag({ content: runtimeSource });
    const observed = await observe(page);
    const select = { ...actionInput(observed, 'select', observed.elements[0].ref), value: 'B', presentationId: 'view', showCursor: true };
    const prepared = await page.evaluate(input => {
      const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
      const pointer = bridge.prepareNativePointer(input);
      bridge.previewAction(input);
      history.replaceState({ view: 'next' }, '');
      return pointer;
    }, select);
    await expect(page.locator('[data-nexa-agent-cursor]')).toHaveCount(0);
    await expect(page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input), select))
      .rejects.toThrow(/stale observation/);
    await expect(page.locator('select')).toHaveValue('A');

    const next = await observe(page);
    expect(next.elements[0].ref).not.toBe(select.targetRef);
    await expect(page.evaluate(({ input, prepared }) => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input, prepared), { input: select, prepared }))
      .rejects.toThrow(/stale observation/);
    await page.evaluate(async () => {
      history.pushState({}, '', '#another-view');
      const returned = new Promise<void>(resolve => window.addEventListener('popstate', () => resolve(), { once: true }));
      history.back();
      await returned;
    });
    expect(page.url()).toBe(observed.url);
    await expect(page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.validateAction(input),
      actionInput(next, 'select', next.elements[0].ref))).rejects.toThrow(/stale observation/);
    const fresh = await observe(page);
    await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input),
      { ...actionInput(fresh, 'select', fresh.elements[0].ref), value: 'B' });
    await expect(page.locator('select')).toHaveValue('B');
  });
}

test('Navigation inside an observed frame retires its prepared target', async ({ page }) => {
  await page.setContent('<iframe srcdoc="<button>Frame action</button>"></iframe>');
  const button = page.frameLocator('iframe').getByRole('button');
  await expect(button).toBeVisible();
  await page.addScriptTag({ content: runtimeSource });
  const observed = await observe(page);
  const input = actionInput(observed, 'move', observed.elements.find(element => element.name === 'Frame action')!.ref);
  const prepared = await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input), input);
  await button.evaluate(element => element.ownerDocument.defaultView!.history.replaceState({ view: 'next' }, ''));
  await expect(page.evaluate(({ input, prepared }) => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input, prepared), { input, prepared }))
    .rejects.toThrow(/stale observation/);
});

test('Agent browser interaction commits verified pointer actions', async ({ page }, testInfo) => {
  await page.setContent(`
    <!doctype html>
    <button id="source">Open details</button>
    <button id="destination">Destination</button>
    <script>
      window.actionEvents = [];
      for (const type of ['pointerover', 'pointermove', 'pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click', 'dblclick', 'dragstart', 'dragenter', 'dragover', 'drop', 'dragend']) {
        document.addEventListener(type, event => window.actionEvents.push({ type, target: event.target.id, buttons: event.buttons }), true);
      }
    </script>
  `);
  await page.addScriptTag({ content: runtimeSource });

  const observation = await observe(page);
  const sourceRef = observation.elements.find(element => element.name === 'Open details')?.ref;
  expect(sourceRef).toBeTruthy();
  const input = actionInput(observation, 'click', sourceRef!);
  const preview = await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.previewAction(value), input);

  expect(preview.durationMs).toBe(0);
  await expect(page.locator('[data-nexa-agent-cursor]')).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath('browser-link.png') });
  await page.waitForTimeout(preview.durationMs + 20);
  await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.act(value), input);

  const clickEvents = await page.evaluate(() => (
    window as unknown as { actionEvents: Array<{ type: string; target: string }> }
  ).actionEvents.filter(event => event.target === 'source').map(event => event.type));
  expect(clickEvents).toEqual(expect.arrayContaining([
    'pointerover', 'pointermove', 'pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click',
  ]));
  const buttonStates = await page.evaluate(() => (
    window as unknown as { actionEvents: Array<{ type: string; buttons: number }> }
  ).actionEvents.filter(event => ['pointermove', 'pointerdown', 'pointerup'].includes(event.type)));
  expect(buttonStates.find(event => event.type === 'pointermove')?.buttons).toBe(0);
  expect(buttonStates.find(event => event.type === 'pointerdown')?.buttons).toBe(1);
  expect(buttonStates.find(event => event.type === 'pointerup')?.buttons).toBe(0);
  await expect(page.locator('[data-nexa-agent-click]')).toBeVisible();

  const next = await observe(page);
  const nextSourceRef = next.elements.find(element => element.name === 'Open details')!.ref;
  await page.evaluate(value => {
    (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(value);
    // Page transitions can cancel all running Web Animations.
    document.querySelectorAll('[data-nexa-agent-click] circle').forEach(ring => {
      ring.getAnimations().forEach(animation => animation.cancel());
    });
  }, actionInput(next, 'double_click', nextSourceRef));
  await expect(page.locator('[data-nexa-agent-click]')).toHaveCount(0);
  expect(await page.evaluate(() => (
    window as unknown as { actionEvents: Array<{ type: string }> }
  ).actionEvents.filter(event => event.type === 'dblclick').length)).toBe(1);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const reducedSnapshot = await observe(page);
  const reducedPreview = await page.evaluate(value => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.previewAction(value), actionInput(reducedSnapshot, 'hover', sourceRef!));
  expect(reducedPreview.durationMs).toBe(0);
  await expect(page.locator('[data-nexa-agent-thread]')).toHaveCount(0);
});

test('screenshot confirmation preserves the element references advertised to the agent', async ({ page }) => {
  await page.setContent('<!doctype html><button onclick="this.textContent=\'Verified\'">Open details</button>');
  await page.addScriptTag({ content: runtimeSource });
  const advertised = await observe(page);
  const ref = advertised.elements.find(element => element.name === 'Open details')!.ref;
  await page.screenshot();
  // This is the native observation path: DOM snapshot, screenshot, then a
  // second snapshot that verifies the captured page before returning refs.
  await observe(page);
  const probes = await page.evaluate(ref => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const before = bridge.probeAction();
    bridge.probeAction({ query: 'another control', offset: 25 });
    return { before, retained: bridge.resolveTargetRef(ref) === document.querySelector('button') };
  }, ref);
  expect(probes.before).toEqual({ url: advertised.url, domFingerprint: advertised.domFingerprint, userEpoch: advertised.userEpoch });
  expect(probes.retained).toBe(true);
  await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.act(value), actionInput(advertised, 'click', ref));
  expect((await observe(page)).elements.some(element => element.name === 'Verified')).toBe(true);
  expect(await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge })
    .__NEXA_BROWSER_RUNTIME__.probeAction().domFingerprint)).not.toBe(probes.before.domFingerprint);
});

test('Guidance circles the observed control without input, yields for capture and stops on takeover', async ({ page }) => {
  await page.setContent('<input autofocus><button style="margin:72px" onclick="this.remove()">Confirm</button>');
  await page.addScriptTag({ content: runtimeSource });
  const observed = await observe(page);
  const button = observed.elements.find(element => element.name === 'Confirm')!;
  const input = { ...actionInput(observed, 'highlight', button.ref), fastFeedback: true, showCursor: true, presentationId: 'guide',
    guideLabel: 'Next step · 下一步' };
  const guide = page.locator('[data-nexa-guide]');
  const note = page.locator('[data-nexa-guide-label]');
  await page.evaluate(input => {
    document.querySelector('input')!.focus();
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    bridge.previewAction(input);
  }, input);
  await expect.poll(() => page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge })
    .__NEXA_BROWSER_RUNTIME__.presentationStatus('guide').status)).toBe('arrived');
  const ring = (await guide.boundingBox())!;
  expect(ring.x + ring.width / 2).toBeCloseTo(button.bounds.x + button.bounds.width / 2, 0);
  expect(ring.y + ring.height / 2).toBeCloseTo(button.bounds.y + button.bounds.height / 2, 0);
  await expect(note).toBeInViewport({ratio:1});
  expect(await note.evaluate((node, text) => {
    const bounds = node.getBoundingClientRect();
    return !document.documentElement.outerHTML.includes(text) && !node.shadowRoot
      && getComputedStyle(node).pointerEvents === 'none'
      && !node.contains(document.elementFromPoint(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2));
  }, input.guideLabel)).toBe(true);
  expect(await page.evaluate(value => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const shown = bridge.confirmHighlight(value);
    bridge.beginCapture('capture');
    return shown;
  }, input)).toBe(true);
  await expect(guide).toBeHidden();
  await expect(note).toBeHidden();
  await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.endCapture('capture'));
  await expect(guide).toBeVisible();
  await expect(note).toBeVisible();
  await expect(page.locator('input')).toBeFocused();
  await expect(page.locator('button')).toHaveCount(1);
  await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.invalidateForUserTakeover());
  await expect(guide).toHaveCount(0);
  await expect(note).toHaveCount(0);
  await expect(page.evaluate(value => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.confirmHighlight(value), input)).rejects.toThrow(/no longer visible/);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const current = bridge.observe();
    const target = current.elements.find(element => element.name === 'Confirm')!;
    const args = { ...current, action: 'highlight', targetRef: target.ref, expected: target,
      presentationId: 'route', button: 'left', modifiers: [], showCursor: true };
    bridge.previewAction(args);
    if (!bridge.finishPresentation('route')) throw new Error('Missing guide');
    history.pushState({}, '', '#other-page');
  });
  await expect(guide).toHaveCount(0);
});

test('a guide stays above a modal across frames and shadow roots and rejects invisible captions', async ({ page }) => {
  await page.setContent(`<dialog style="width:440px;height:260px;transform:scale(1.1)">
    <input autofocus><div id="host"></div>
    <iframe srcdoc="<button>Export</button>" style="width:380px;height:140px;border:none"></iframe>
  </dialog>`);
  await page.evaluate(() => {
    const button = document.createElement('button');
    button.textContent = 'Preview';
    document.querySelector('#host')!.attachShadow({mode: 'open'}).appendChild(button);
    document.querySelector('dialog')!.showModal();
  });
  await page.addScriptTag({content: runtimeSource});
  for (const name of ['Preview', 'Export']) {
    const observed = await observe(page);
    const target = observed.elements.find(element => element.name === name)!;
    const input = {...actionInput(observed, 'highlight', target.ref), showCursor: true,
      highlightStyle: 'arrow', guideLabel: 'Choose a format', presentationId: name};
    expect(await page.evaluate(input => {
      const bridge = (window as unknown as {__NEXA_BROWSER_RUNTIME__: BrowserBridge}).__NEXA_BROWSER_RUNTIME__;
      const dialog = document.querySelector('dialog')!;
      const before = [scrollX, scrollY, dialog.scrollLeft, dialog.scrollTop].join();
      const focus = document.activeElement;
      bridge.previewAction(input);
      const note = dialog.querySelector<HTMLElement>('[data-nexa-guide-label]')!;
      const shown = bridge.confirmHighlight(input);
      const box = dialog.getBoundingClientRect(), rect = note.getBoundingClientRect();
      const inside = rect.left >= box.left && rect.right <= box.right && rect.top >= box.top && rect.bottom <= box.bottom;
      note.style.opacity = '0';
      let hiddenRejected = false;
      try { bridge.confirmHighlight(input); } catch { hiddenRejected = true; }
      bridge.cancelPresentation(input.presentationId);
      return {shown, inside, hiddenRejected, focus: document.activeElement === focus,
        still: before === [scrollX, scrollY, dialog.scrollLeft, dialog.scrollTop].join(), cleared: !note.isConnected};
    }, input)).toEqual({shown:true, inside:true, hiddenRejected:true, focus:true, still:true, cleared:true});
  }
});

test('an unrelated live counter does not invalidate an unchanged action target', async ({ page }) => {
  await page.setContent('<!doctype html><p id="fps">FPS 60</p><button onclick="this.textContent=\'Paused\'">Pause</button>');
  await page.addScriptTag({ content: runtimeSource });
  const advertised = await observe(page);
  const ref = advertised.elements.find(element => element.name === 'Pause')!.ref;
  await page.locator('#fps').evaluate(el => { el.textContent = 'FPS 59'; });
  await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.act(value), actionInput(advertised, 'click', ref));
  expect((await observe(page)).elements.some(element => element.name === 'Paused')).toBe(true);
});

for (const owner of ['row', 'card', 'inline']) {
test(`a reused action control cannot act on changed ${owner} context`, async ({ page }) => {
  const contents = '<span id="account" style="display:inline-block;width:120px">Account A</span><span><button aria-label="Delete" onclick="window.deleted=document.getElementById(\'account\').textContent">×</button></span>';
  await page.setContent(`<!doctype html><p id="fps">FPS 60</p>${owner === 'inline' ? contents : `<div ${owner === 'row' ? 'role="row"' : 'class="card"'}>${contents}</div>`}`);
  await page.addScriptTag({ content: runtimeSource });
  const advertised = await observe(page);
  const ref = advertised.elements.find(element => element.name === 'Delete')!.ref;
  await page.locator('#account').evaluate(el => { el.textContent = 'Account B'; });
  // The element, accessible button name and geometry are all unchanged.
  const refreshed = await observe(page);
  expect(refreshed.elements.find(element => element.ref === ref)?.bounds)
    .toEqual(advertised.elements.find(element => element.ref === ref)?.bounds);
  await expect(page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.act(value), actionInput(advertised, 'click', ref))).rejects.toThrow(/stale observation/);
  expect(await page.evaluate(() => (window as Window & { deleted?: string }).deleted)).toBeUndefined();
  await page.locator('#fps').evaluate(el => { el.textContent = 'FPS 58'; });
  await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.act(value), actionInput(refreshed, 'click', ref));
  expect(await page.evaluate(() => (window as Window & { deleted?: string }).deleted)).toBe('Account B');
});
}

test('trusted clicks reject a row recycled between preparation, arming and commit', async ({ page }) => {
  await page.setContent('<!doctype html><p id="fps">FPS 60</p><div role="row"><a href="#account-a" id="account" style="display:inline-block;width:120px">Account A</a><button id="delete" aria-label="Delete" onclick="window.deleted=true">×</button></div>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  const binding = await targetBinding(page, '#delete');
  const bounds = (await page.locator('#delete').boundingBox())!;
  const expected = { kind: 'pointer' as const, x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2, button: 'left' as const, ...binding };
  const arm = (operationId: string) => page.evaluate(({ expected, operationId }) => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', operationId, { pointerDown: 1, keyDown: 0, input: 0 }, expected), { expected, operationId });
  await page.locator('#account').evaluate(el => { el.textContent = 'Account B'; });
  expect(await arm('stale-preparation')).toBe(false);
  await page.locator('#account').evaluate(el => { el.textContent = 'Account A'; });
  expect(await arm('changed-after-arm')).toBe(true);
  await page.locator('#fps').evaluate(el => { el.textContent = 'FPS 59'; });
  await page.mouse.move(expected.x, expected.y);
  await page.mouse.down();
  await page.locator('#account').evaluate(el => { el.textContent = 'Account B'; });
  await page.mouse.up();
  expect(await page.evaluate(() => (window as Window & { deleted?: boolean }).deleted)).toBeUndefined();
  expect(await page.evaluate(() => (window as unknown as {
    __NEXA_TRUSTED_INPUT_GUARD__: { disarm(token: string, id: string): boolean }
  }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'changed-after-arm'))).toBe(false);
});

for (const key of ['Space', 'Enter']) {
test(`trusted ${key} activation cannot commit against recycled row context`, async ({ page }) => {
  await page.setContent('<!doctype html><div role="row"><a href="#account-a" id="account">Account A</a><button id="delete" onclick="window.deleted=true" onkeydown="document.getElementById(\'account\').textContent=\'Account B\'">Delete</button></div>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  await page.locator('#delete').focus();
  const binding = await targetBinding(page, '#delete');
  expect(await page.evaluate(({ binding, key }) => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'key-recycle', { pointerDown: 0, keyDown: 1, input: 0 }, { kind: 'key', key: key === 'Space' ? ' ' : key, ...binding }), { binding, key })).toBe(true);
  await page.keyboard.press(key);
  expect(await page.evaluate(() => (window as Window & { deleted?: boolean }).deleted)).toBeUndefined();
});
}

test('trusted Enter input keeps the target editor value outside its context fence', async ({ page }) => {
  await page.setContent('<!doctype html><div role="row"><span>Account A</span><textarea id="editor">Text</textarea></div>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  await page.locator('#editor').focus();
  const binding = await targetBinding(page, '#editor');
  expect(await page.evaluate(binding => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'editor-enter', { pointerDown: 0, keyDown: 1, input: 1 }, { kind: 'key', key: 'Enter', ...binding }), binding)).toBe(true);
  await page.keyboard.press('Enter');
  await expect(page.locator('#editor')).toHaveValue('\nText');
  expect(await page.evaluate(() => (window as unknown as {
    __NEXA_TRUSTED_INPUT_GUARD__: { disarm(token: string, id: string): boolean }
  }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'editor-enter'))).toBe(true);
});

test('Agent drag uses observation-scoped endpoints and takeover removes its visual cursor', async ({ page }) => {
  await page.setContent(`
    <!doctype html>
    <button id="source" draggable="true">Move card</button>
    <div id="destination" class="drop-zone">Drop zone</div>
    <script>
      window.actionEvents = [];
      for (const type of ['pointermove', 'mousemove', 'dragstart', 'dragenter', 'dragover', 'drop', 'dragend']) {
        document.addEventListener(type, event => { window.actionEvents.push({ type, target: event.target.id, buttons: event.buttons }); event.preventDefault(); }, true);
      }
    </script>
  `);
  await page.addScriptTag({ content: runtimeSource });

  const observation = await observe(page);
  const sourceRef = observation.elements.find(element => element.name === 'Move card')!.ref;
  const endRef = observation.elements.find(element => element.name === 'Drop zone')!.ref;
  const input = actionInput(observation, 'drag', sourceRef, endRef);
  const preview = await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.previewAction(value), input);
  await page.waitForTimeout(preview.durationMs + 20);
  await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.act(value), input);

  const dragEvents = await page.evaluate(() => (
    window as unknown as { actionEvents: Array<{ type: string; buttons: number }> }
  ).actionEvents);
  expect(dragEvents.filter(event => event.type.startsWith('drag') || event.type === 'drop').map(event => event.type)).toEqual([
    'dragstart', 'dragenter', 'dragover', 'drop', 'dragend',
  ]);
  const pointerMoves = dragEvents.filter(event => event.type === 'pointermove' && event.buttons === 1);
  expect(pointerMoves).toHaveLength(8);
  expect(dragEvents.some(event => event.type === 'pointermove' && event.buttons === 0)).toBe(true);
  await page.evaluate(() => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.invalidateForUserTakeover());
  await expect(page.locator('[data-nexa-agent-cursor]')).toHaveCount(0);
});

test('Agent pointer preparation scrolls targets into view and rejects covered elements', async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 600 });
  await page.setContent('<!doctype html><button id="target" style="margin-top:1800px">Far target</button>');
  await page.addScriptTag({ content: runtimeSource });

  const observation = await observe(page);
  const targetRef = observation.elements.find(element => element.name === 'Far target')!.ref;
  const prepared = await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(value), actionInput(observation, 'hover', targetRef));
  expect(await page.evaluate(() => scrollY)).toBeGreaterThan(0);
  expect(prepared.bounds.y).toBeGreaterThanOrEqual(0);
  expect(prepared.bounds.y + prepared.bounds.height).toBeLessThanOrEqual(600);
  await page.screenshot();
  const revalidated = await page.evaluate(({ input, prepared }) => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input, prepared), {
    input: actionInput(observation, 'hover', targetRef), prepared,
  });
  expect(revalidated.bounds).toEqual(prepared.bounds);

  await page.setContent(`<main style="height:64px; overflow:auto"><div style="height:180px"></div><button onclick="this.textContent='Clicked'">Nested target</button></main>`);
  await page.addScriptTag({ content: runtimeSource });
  const nested = await observe(page);
  const nestedRef = nested.elements.find(element => element.name === 'Nested target')!.ref;
  const point = await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(value), actionInput(nested, 'click', nestedRef));
  await page.mouse.click(point.bounds.x + point.bounds.width / 2, point.bounds.y + point.bounds.height / 2);
  await expect(page.getByRole('button', {name:'Clicked'})).toBeVisible();

  await page.setContent(`
    <!doctype html>
    <button id="covered">Covered target</button>
    <div style="position:fixed;inset:0;z-index:10;background:white">Overlay</div>
  `);
  await page.addScriptTag({ content: runtimeSource });
  const coveredObservation = await observe(page);
  const coveredRef = coveredObservation.elements.find(element => element.name === 'Covered target')!.ref;
  await expect(page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(value), actionInput(coveredObservation, 'hover', coveredRef)))
    .rejects.toThrow(/covered by another element/);
});

test('prepared hover rejects target changes during the screenshot baseline', async ({ page }) => {
  for (const change of ['move', 'replace', 'cover', 'takeover']) {
    await page.setContent('<button id="target" style="position:absolute;left:20px;top:20px">Target</button>');
    await page.addScriptTag({ content: runtimeSource });
    const observation = await observe(page);
    const input = actionInput(observation, 'hover', observation.elements.find(element => element.name === 'Target')!.ref);
    const prepared = await page.evaluate(input => (
      window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
    ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input), input);
    await page.evaluate(change => {
      const target = document.querySelector<HTMLButtonElement>('#target')!;
      if (change === 'move') target.style.left = '500px';
      else if (change === 'replace') target.replaceWith(target.cloneNode(true));
      else if (change === 'cover') {
        const cover = document.createElement('div');
        cover.style.cssText = 'position:fixed;inset:0;z-index:100';
        document.body.appendChild(cover);
      } else (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.invalidateForUserTakeover();
    }, change);
    await page.screenshot();
    await expect(page.evaluate(({ input, prepared }) => (
      window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
    ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input, prepared), { input, prepared }))
      .rejects.toThrow(/stale observation|covered by another element/);
  }
});

test('pointer preparation establishes the post-scroll baseline for noop effect verification', async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 600 });
  await page.setContent('<!doctype html><button id="target" style="margin-top:1800px">Far target</button>');
  await page.addScriptTag({ content: runtimeSource });

  const beforePreparation = await observe(page);
  const targetRef = beforePreparation.elements.find(element => element.name === 'Far target')!.ref;
  const prepared = await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(value), actionInput(beforePreparation, 'hover', targetRef));
  const afterPreparation = await observe(page);

  expect(afterPreparation.domFingerprint).not.toBe(beforePreparation.domFingerprint);
  expect(prepared.verificationBaseline).toEqual({
    url: afterPreparation.url,
    domFingerprint: afterPreparation.domFingerprint,
    userEpoch: afterPreparation.userEpoch,
    observationOptions: { query: '', offset: 0, textQuery: null },
  });

  const bounds = await page.locator('#target').boundingBox();
  if (!bounds) throw new Error('Expected prepared browser target bounds');
  await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
  await page.locator('#target').evaluate(element => (element as HTMLButtonElement).click());
  const afterNoopActions = await observe(page);

  expect(snapshotChanged(prepared.verificationBaseline, afterNoopActions)).toBe(false);
});

test('same-length interactive attribute changes invalidate an observation', async ({ page }) => {
  await page.setContent('<!doctype html><a id="target" href="https://example.com/a">Open details</a>');
  await page.addScriptTag({ content: runtimeSource });
  const observation = await observe(page);
  const targetRef = observation.elements.find(element => element.name === 'Open details')!.ref;

  await page.locator('#target').evaluate((element) => {
    element.setAttribute('href', 'https://example.com/b');
  });

  await expect(page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.previewAction(value), actionInput(observation, 'click', targetRef)))
    .rejects.toThrow(/interactive page state changed/);
});

test('trusted input preparation validates, focuses, and selects editable targets', async ({ page }) => {
  await page.setContent('<!doctype html><input id="target" value="replace me"><button id="other">Other</button>');
  await page.addScriptTag({ content: runtimeSource });
  const observation = await observe(page);
  const targetRef = observation.elements.find(element => element.name === '')!.ref;
  const input = actionInput(observation, 'type', targetRef);

  const prepared = await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareTrustedText(value), input);
  expect(prepared.focused).toBe(true);
  expect(await page.locator('#target').evaluate((element) => (
    element as HTMLInputElement
  ).selectionStart)).toBe(0);
  expect(await page.locator('#target').evaluate((element) => (
    element as HTMLInputElement
  ).selectionEnd)).toBe('replace me'.length);

  const next = await observe(page);
  const otherRef = next.elements.find(element => element.name === 'Other')!.ref;
  await expect(page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareTrustedText(value), actionInput(next, 'type', otherRef)))
    .rejects.toThrow(/editable target/);
});

test('trusted key preparation verifies focus in a same-origin iframe document', async ({ page }) => {
  await page.setContent(`
    <!doctype html>
    <iframe id="frame" srcdoc="<!doctype html><button id='target'>Frame action</button>"></iframe>
  `);
  await expect(page.frameLocator('#frame').locator('#target')).toBeVisible();
  await page.addScriptTag({ content: runtimeSource });
  const observation = await observe(page);
  const targetRef = observation.elements.find(element => element.name === 'Frame action')?.ref;
  expect(targetRef).toBeTruthy();

  const prepared = await page.evaluate(value => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareTrustedKey(value), actionInput(observation, 'press', targetRef!));

  expect(prepared.focused).toBe(true);
  await expect(page.frameLocator('#frame').locator('#target')).toBeFocused();
  expect(await page.locator('#frame').evaluate(element => (
    element.ownerDocument.activeElement === element
  ))).toBe(true);
});

test('authenticated trusted input does not masquerade as user takeover state', async ({ page }) => {
  await page.setContent('<!doctype html><button id="target">Open details</button>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  const before = await observe(page);
  const targetBounds = await page.locator('#target').boundingBox();
  if (!targetBounds) throw new Error('Expected trusted input target bounds');
  const expectedPointer = {
    ...await targetBinding(page, '#target'),
    kind: 'pointer' as const,
    x: targetBounds.x + targetBounds.width / 2,
    y: targetBounds.y + targetBounds.height / 2,
    button: 'left' as const,
  };

  expect(await page.evaluate((expected) => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm(
    'playwright-takeover-token',
    'operation-1',
    { pointerDown: 1, keyDown: 0, input: 0 },
    expected,
  ), expectedPointer)).toBe(true);
  await page.locator('#target').click();
  const guarded = await observe(page);
  expect(guarded.userEpoch).toBe(before.userEpoch);

  expect(await page.evaluate(({ expected }) => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm(
    'playwright-takeover-token',
    'operation-2',
    { pointerDown: 1, keyDown: 0, input: 0 },
    { ...expected, x: expected.x + 100 },
  ), { expected: expectedPointer })).toBe(false);
  await page.locator('#target').click();
  const unguarded = await observe(page);
  expect(unguarded.userEpoch).toBe(before.userEpoch + 1);
});

test('trusted pointer guard rejects a replacement element at the approved coordinates', async ({ page }) => {
  await page.setContent('<!doctype html><button id="target">Approved target</button>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  const before = await observe(page);
  const targetBounds = await page.locator('#target').boundingBox();
  if (!targetBounds) throw new Error('Expected trusted input target bounds');
  const expected = {
    ...await targetBinding(page, '#target'),
    kind: 'pointer' as const,
    x: targetBounds.x + targetBounds.width / 2,
    y: targetBounds.y + targetBounds.height / 2,
    button: 'left' as const,
  };

  expect(await page.evaluate((pointer) => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm(
    'playwright-takeover-token',
    'replacement-operation',
    { pointerDown: 1, keyDown: 0, input: 0 },
    pointer,
  ), expected)).toBe(true);
  await page.evaluate(() => {
    const original = document.querySelector('#target');
    const replacement = document.createElement('button');
    replacement.id = 'replacement';
    replacement.textContent = 'Different action';
    original?.replaceWith(replacement);
  });
  await page.locator('#replacement').click();

  expect((await observe(page)).userEpoch).toBe(before.userEpoch + 1);
});

test('trusted text and key guards require the exact dispatched event signature', async ({ page }) => {
  await page.setContent('<!doctype html><input id="target"><button id="button">Continue</button>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  await page.locator('#target').focus();
  const beforeText = await observe(page);

  expect(await page.evaluate((binding) => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm(
    'playwright-takeover-token',
    'text-operation',
    { pointerDown: 0, keyDown: 0, input: 1 },
    { kind: 'text', data: 'agent text', ...binding },
  ), await targetBinding(page, '#target'))).toBe(true);
  await page.keyboard.insertText('agent text');
  expect((await observe(page)).userEpoch).toBe(beforeText.userEpoch);

  await page.locator('#button').focus();
  const beforeKey = await observe(page);
  expect(await page.evaluate((binding) => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm(
    'playwright-takeover-token',
    'key-operation',
    { pointerDown: 0, keyDown: 1, input: 0 },
    { kind: 'key', key: 'Escape', ...binding },
  ), await targetBinding(page, '#button'))).toBe(true);
  await page.keyboard.press('Escape');
  expect((await observe(page)).userEpoch).toBe(beforeKey.userEpoch);

  expect(await page.evaluate((binding) => (
    window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }
  ).__NEXA_TRUSTED_INPUT_GUARD__.arm(
    'playwright-takeover-token',
    'mismatched-text-operation',
    { pointerDown: 0, keyDown: 0, input: 1 },
    { kind: 'text', data: 'agent text', ...binding },
  ), await targetBinding(page, '#button'))).toBe(true);
  await page.locator('#target').focus();
  await page.keyboard.insertText('user text');
  expect((await observe(page)).userEpoch).toBe(beforeKey.userEpoch + 1);
});

test('only explicit boolean aria-pressed on a button is evidence of a toggle', async ({ page }) => {
  await page.setContent(`<button id="notes" aria-pressed="false"
      onclick="this.setAttribute('aria-pressed', this.getAttribute('aria-pressed')==='true'?'false':'true')">Notes</button>
    <button aria-pressed="mixed">Mixed</button><button>Absent</button>
    <button aria-pressed="1">Invalid</button>
    <div role="button" aria-pressed="true">Pinned</div>
    <div role="switch" aria-checked="true" aria-pressed="true">Switch</div>
    <button role="checkbox" aria-checked="false" aria-pressed="true">Checkbox</button>`);
  await page.addScriptTag({ content: runtimeSource });
  const before = await observe(page);
  const target = before.elements.find(el => el.name === 'Notes')!;
  expect(target).toMatchObject({ role:'button', pressed:false });
  expect(before.elements.find(el => el.name === 'Pinned')).toMatchObject({ pressed:true });
  for (const label of ['Mixed','Absent','Invalid','Switch','Checkbox']) {
    const element = before.elements.find(el => el.name === label);
    expect(element).toBeDefined();
    expect(element).not.toHaveProperty('pressed');
  }
  await page.locator('#notes').click();
  const after = await observe(page);
  expect(after.elements.find(el => el.name === 'Notes')).toMatchObject({ role:'button', pressed:true });
  expect(after.interactionFingerprint).not.toBe(before.interactionFingerprint);
  await page.locator('#notes').click();
  expect((await observe(page)).elements.find(el => el.name === 'Notes')?.pressed).toBe(false);
});

test('aria-pressed requires an unobstructed centre through shadow roots and frames', async ({page}) => {
  await page.setContent(`<button aria-pressed="true" style="width:160px;height:60px"><span>Direct</span></button>
    <div id="host"></div>
    <iframe style="position:absolute;top:180px;left:20px;border:5px solid;transform:scale(1.25);transform-origin:0 0"></iframe>`);
  await page.evaluate(() => {
    document.querySelector('#host')!.attachShadow({mode:'open'}).innerHTML =
      '<button aria-pressed="false" style="width:160px;height:60px"><span>Shadow</span></button>';
    document.querySelector('iframe')!.contentDocument!.body.innerHTML =
      '<button aria-pressed="true" style="width:160px;height:60px"><span>Framed</span></button>';
  });
  await page.addScriptTag({content:runtimeSource});
  const before = await observe(page);
  const names = ['Direct', 'Shadow', 'Framed'];
  const targets = names.map(name => before.elements.find(e => e.name === name)!);
  expect(targets.map(e => e.pressed)).toEqual([true, false, true]);
  await page.evaluate(boxes => {
    for (const {x,y,width,height} of boxes) {
      const cover = document.createElement('div');
      cover.className = 'cover';
      cover.style.cssText = `position:fixed;z-index:9999;left:${x+width/2-12}px;top:${y+height/2-12}px;width:24px;height:24px;background:black`;
      document.body.append(cover);
    }
  }, targets.map(el => el.bounds));
  const blocked = await observe(page);
  for (const name of names) {
    const element = blocked.elements.find(e => e.name === name);
    expect(element).toBeDefined();
    expect(element).not.toHaveProperty('pressed');
  }
  await page.evaluate(() => {
    document.querySelectorAll('.cover').forEach(el => el.remove());
    const frame = document.querySelector('iframe')!;
    frame.style.transform = 'rotate(4deg)';
    const host = document.querySelector<HTMLElement>('#host')!;
    host.style.position = 'relative';
    const blocker = document.createElement('div');
    blocker.style.cssText = 'position:absolute;inset:0;z-index:1';
    host.shadowRoot!.append(blocker);
  });
  const unclear = await observe(page);
  expect(unclear.elements.find(e => e.name === 'Direct')?.pressed).toBe(true);
  expect(unclear.elements.find(e => e.name === 'Shadow')).not.toHaveProperty('pressed');
  expect(unclear.elements.find(e => e.name === 'Framed')).not.toHaveProperty('pressed');
  await page.evaluate(() => {
    const frame = document.querySelector('iframe')!;
    frame.style.transform = 'scale(1.25)';
    frame.style.opacity = '0';
    document.querySelector('#host')!.shadowRoot!.querySelector('div')!.remove();
  });
  expect((await observe(page)).elements.find(e => e.name === 'Framed')).not.toHaveProperty('pressed');
  await page.locator('iframe').evaluate(frame => { frame.style.opacity = '1'; });
  const restored = await observe(page);
  expect(names.map(name => restored.elements.find(e => e.name === name)?.pressed)).toEqual([true, false, true]);
});

test('form observations expose labels, checkbox state and bounded select choices', async ({ page }) => {
  await page.setContent(`<label for="choice">Remember choice</label><input id="choice" type="checkbox" checked>
    <div role="switch" aria-label="Notifications" aria-checked="mixed" aria-disabled="true">Toggle</div>
    <label>Country<select><option value="cn" selected>China</option><option value="de" disabled>Germany</option></select></label>`);
  await page.addScriptTag({ content: runtimeSource });
  const snapshot = await observe(page);
  expect(snapshot.elements.find(el => el.name === 'Remember choice')).toMatchObject({ role: 'checkbox', checked: true });
  expect(snapshot.elements.find(el => el.name === 'Notifications')).toMatchObject({ role: 'switch', checked: 'mixed', enabled: false });
  expect(snapshot.elements.find(el => el.role === 'combobox')).toMatchObject({
    options: [{ value: 'cn', label: 'China', selected: true, enabled: true }, { value: 'de', label: 'Germany', selected: false, enabled: false }],
  });
});

test('set_checked changes once and repeated desired state does not click again', async ({ page }) => {
  await page.setContent('<input type="checkbox" aria-label="Remember" onclick="window.clicks=(window.clicks||0)+1">');
  await page.addScriptTag({ content: runtimeSource });
  for (const checked of [true, true, false, false]) {
    const snapshot = await observe(page);
    const input = { ...actionInput(snapshot, 'set_checked', snapshot.elements[0].ref), checked };
    await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input), input);
    await expect(page.locator('input')).toBeChecked({ checked });
    const fresh = await observe(page);
    const prepared = await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input),
      { ...actionInput(fresh, 'set_checked', fresh.elements[0].ref), checked });
    expect(prepared.stateMatched).toBe(true);
  }
  expect(await page.evaluate(() => (window as unknown as { clicks: number }).clicks)).toBe(2);
});

test('set_checked rejects disabled controls, radio clearing and stale checked state', async ({ page }) => {
  await page.setContent('<input type="checkbox" disabled aria-label="Locked"><input type="radio" checked aria-label="Plan"><input type="checkbox" aria-label="Changed">');
  await page.addScriptTag({ content: runtimeSource });
  for (const [name, checked] of [['Locked', true], ['Plan', false]] as const) {
    const snapshot = await observe(page);
    const input = { ...actionInput(snapshot, 'set_checked', snapshot.elements.find(el => el.name === name)!.ref), checked };
    await expect(page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input), input)).rejects.toThrow();
  }
  const old = await observe(page);
  await page.locator('[aria-label="Changed"]').evaluate(el => { (el as HTMLInputElement).checked = true; });
  await expect(page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input),
    { ...actionInput(old, 'set_checked', old.elements.find(el => el.name === 'Changed')!.ref), checked: false })).rejects.toThrow('stale observation');
});

test('Standard form probes follow only the original control and operation', async ({ page }) => {
  await page.setContent('<select aria-label="Choice" multiple><option value="a">A</option><option value="b">B</option><option value="c">C</option></select>');
  await page.addScriptTag({ content: runtimeSource });
  const snapshot = await observe(page);
  const input = { ...actionInput(snapshot, 'select', snapshot.elements[0].ref), shortGlide: true,
    values: ['b', 'a'], presentationId: 'selection', showCursor: true };
  const checks = await page.evaluate(input => {
    const runtime = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const probe = (id = input.presentationId) => runtime.probeAction({}, id).formMatched;
    runtime.previewAction(input);
    const before = probe();
    runtime.act(input);
    const after = probe();
    const unrelated = probe('other');
    const field = document.querySelector('select')!;
    field.options[2].selected = true;
    const extra = probe();
    field.options[2].selected = false;
    const restored = probe();
    field.replaceWith(field.cloneNode(true));
    const replaced = probe();
    runtime.invalidateForUserTakeover();
    return { before, after, unrelated, extra, restored, replaced, takeover: probe() };
  }, input);
  expect(checks).toEqual({ before: false, after: true, unrelated: false, extra: false,
    restored: true, replaced: false, takeover: false });
});

test('Standard WebView paired observation to trusted checkbox click', async ({ context }, info) => {
  test.setTimeout(90_000);
  await context.setOffline(true);
  // Each page starts with its own cursor and the same form. Alternate the
  // leading variant so both traverse exactly the same sequence of distances.
  const baseline = await context.newPage();
  const candidate = await context.newPage();
  for (const page of [baseline, candidate]) {
    await page.setContent('<style>input{margin-left:300px;width:40px;height:40px}</style>'
      + '<input type="checkbox" aria-label="Left"><input type="checkbox" aria-label="Right">'
      + '<script>window.changes=[];document.onchange=e=>window.changes.push([e.target.ariaLabel,e.isTrusted])</script>');
    await page.addScriptTag({ content: runtimeSource });
    await page.addScriptTag({ content: takeoverSource });
  }
  const runs = process.env.NEXA_BROWSER_BENCHMARK === '1' ? 30 : 4;
  const timings: number[][] = [[], []];
  for (let i = 0; i < runs; ++i) {
    for (const variant of i % 2 ? [1, 0] : [0, 1]) {
      const page = variant ? candidate : baseline;
      const index = i % 2;
      const id = 'sample-' + i;
      const start = performance.now();
      const snapshot = await observe(page);
      const field = snapshot.elements[index];
      const input = { ...actionInput(snapshot, 'set_checked', field.ref), presentationId: id,
        showCursor: true, shortGlide: Boolean(variant), checked: !field.checked };
      const preview = await page.evaluate(input => (window as any).__NEXA_BROWSER_RUNTIME__.previewAction(input), input);
      expect(preview.durationMs).toBeGreaterThan(0);
      if (variant) expect(preview.durationMs).toBeLessThanOrEqual(145);
      await page.waitForFunction(id => (window as any).__NEXA_BROWSER_RUNTIME__.presentationStatus(id).status === 'arrived', id);
      const { bounds, targetRef, targetContext } = await page.evaluate(input =>
        (window as any).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input), input);
      const x = bounds.x + bounds.width / 2, y = bounds.y + bounds.height / 2;
      const armed = await page.evaluate(({ id, x, y, targetRef, targetContext }) =>
        (window as any).__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', id,
          { pointerDown: 1, keyDown: 0, input: 1 }, { kind: 'pointer', x, y, button: 'left', targetRef, targetContext }),
      { id, x, y, targetRef, targetContext });
      expect(armed).toBe(true);
      await page.mouse.click(x, y);
      timings[variant].push(Math.round(performance.now() - start));
      const result = await page.evaluate(id => {
        const runtime = (window as any).__NEXA_BROWSER_RUNTIME__;
        const disarmed = (window as any).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', id);
        const match = runtime.probeAction({}, id).formMatched;
        const fresh = runtime.observe();
        const finished = runtime.finishPresentation(id);
        return { disarmed, match, fresh, finished, after: runtime.probeAction({}, id).formMatched,
          changes: (window as any).changes.splice(0) };
      }, id);
      expect(result).toMatchObject({ disarmed: true, match: Boolean(variant), finished: true, after: false,
        changes: [[field.name, true]] });
      expect(result.fresh.userEpoch).toBe(snapshot.userEpoch);
      expect(result.fresh.elements[index]).toMatchObject({ ref: field.ref, checked: input.checked });
    }
  }
  const report = { baseline: timings[0], shortGlide: timings[1] };
  await info.attach('standard-checkbox-click-ms', { body: JSON.stringify(report), contentType: 'application/json' });
  console.log('Standard checkbox click milliseconds', JSON.stringify(report));
});

test('set_checked preparation uses guarded trusted clicks and skips matching state', async ({ page }) => {
  await page.setContent('<input type="checkbox" aria-label="Remember" onchange="window.trusted=event.isTrusted;window.sawPulse=!!document.querySelector(\'[data-nexa-agent-click]\')">');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  const snapshot = await observe(page);
  const input = { ...actionInput(snapshot, 'set_checked', snapshot.elements[0].ref), checked: true, presentationId: 'checked-click', showCursor: true };
  await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.previewAction(input), input);
  const prepared = await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input), input);
  const binding = await targetBinding(page, 'input');
  const x = prepared.bounds.x + prepared.bounds.width / 2;
  const y = prepared.bounds.y + prepared.bounds.height / 2;
  expect(await page.evaluate(({ binding, x, y }) => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.arm(
    'playwright-takeover-token', 'checked-click', { pointerDown: 1, keyDown: 0, input: 1 }, { kind: 'pointer', x, y, button: 'left', ...binding }), { binding, x, y })).toBe(true);
  await page.mouse.click(x, y);
  expect(await page.evaluate(() => (window as unknown as { sawPulse: boolean }).sawPulse)).toBe(true);
  expect(await page.evaluate(() => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'checked-click'))).toBe(true);
  await expect(page.locator('input')).toBeChecked();
  expect(await page.evaluate(() => (window as unknown as { trusted: boolean }).trusted)).toBe(true);
  const fresh = await observe(page);
  expect((await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input),
    { ...actionInput(fresh, 'set_checked', fresh.elements[0].ref), checked: true })).stateMatched).toBe(true);
});

test('large forms bound total option evidence and report omitted choices', async ({ page }) => {
  await page.setContent(Array.from({ length: 8 }, (_, index) => `<select aria-label="Select ${index}">${Array.from({ length: 150 }, (_, option) => `<option value="${option}">Choice ${option}</option>`).join('')}</select>`).join(''));
  await page.addScriptTag({ content: runtimeSource });
  const snapshot = await observe(page);
  expect(snapshot.elements).toHaveLength(8);
  expect(snapshot.elements.reduce((total, el) => total + (el.options?.length || 0), 0)).toBeLessThanOrEqual(400);
  expect(snapshot.elements.every(el => el.optionCount === 150)).toBe(true);
  expect(snapshot.elements.some(el => (el.options?.length || 0) < el.optionCount!)).toBe(true);
});

test('select rejects missing and disabled choices without clearing the current value', async ({ page }) => {
  await page.setContent('<select aria-label="Plan"><option value="free" selected>Free</option><optgroup disabled><option value="paid">Paid</option></optgroup></select>');
  await page.addScriptTag({ content: runtimeSource });
  for (const value of ['missing', 'paid']) {
    const snapshot = await observe(page);
    await expect(page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input),
      { ...actionInput(snapshot, 'select', snapshot.elements[0].ref), value })).rejects.toThrow();
    await expect(page.locator('select')).toHaveValue('free');
  }
});

test('select supports exact multiple selections and skips unchanged values', async ({ page }) => {
  await page.setContent('<select multiple aria-label="Tags" onchange="window.changes=(window.changes||0)+1"><option value="a">A</option><option value="b">B</option><option value="c">C</option></select>');
  await page.addScriptTag({ content: runtimeSource });
  for (const values of [['a', 'c'], ['a', 'c'], []]) {
    const snapshot = await observe(page);
    await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.act(input),
      { ...actionInput(snapshot, 'select', snapshot.elements[0].ref), values });
    await expect(page.locator('select')).toHaveValues(values);
  }
  expect(await page.evaluate(() => (window as unknown as { changes: number }).changes)).toBe(2);
});

test('observations distinguish loading documents from complete documents', async ({ page }) => {
  await page.setContent('<button>Ready</button>');
  await page.addScriptTag({ content: runtimeSource });
  await page.evaluate(() => Object.defineProperty(document, 'readyState', { configurable: true, get: () => 'loading' }));
  expect((await observe(page)).readyState).toBe('loading');
  await page.evaluate(() => Object.defineProperty(document, 'readyState', { configurable: true, get: () => 'complete' }));
  expect((await observe(page)).readyState).toBe('complete');
});

test('hidden file inputs support an exact guarded native file selection', async ({ page }, testInfo) => {
  const path = testInfo.outputPath('proof.txt');
  const content = 'Nexa upload fixture 中文';
  mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, content);
  await page.setContent('<input id="upload" type="file" hidden aria-label="Upload evidence">');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  const snapshot = await observe(page);
  const target = snapshot.elements.find(el => el.name === 'Upload evidence');
  expect(target).toBeTruthy();
  const files = [{ name: 'proof.txt', size: Buffer.byteLength(content) }];
  const input = { ...actionInput(snapshot, 'upload_files', target!.ref), files };
  const prepared = await page.evaluate(input => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.prepareTrustedUpload(input), input);
  expect(await page.evaluate(({ prepared, files }) => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.arm(
    'playwright-takeover-token', 'upload', { pointerDown: 0, keyDown: 0, input: 1 }, { kind: 'files', files, targetRef: prepared.targetRef, targetContext: prepared.targetContext }), { prepared, files })).toBe(true);
  const cdp = await page.context().newCDPSession(page);
  const object = await cdp.send('Runtime.evaluate', { expression: 'document.getElementById("upload")', returnByValue: false });
  await cdp.send('DOM.setFileInputFiles', { files: [path], objectId: object.result.objectId });
  expect(await page.evaluate(() => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'upload'))).toBe(true);
  const after = await observe(page);
  expect(after.userEpoch).toBe(snapshot.userEpoch);
  expect(after.elements.find(el => el.ref === target!.ref)).toMatchObject({ fileCount: 1, files });
  expect(await page.locator('input').evaluate(el => (el as HTMLInputElement).files![0].text())).toBe(content);
  await cdp.detach();
});

async function observe(page: import('@playwright/test').Page): Promise<BrowserObservation> {
  return page.evaluate(() => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.observe());
}

async function installShadowControls(page: import('@playwright/test').Page) {
  await page.setContent('<!doctype html><main id="host"></main><button id="outside">Outside</button>');
  await page.evaluate(() => {
    const root = document.getElementById('host')!.attachShadow({ mode: 'open' });
    root.innerHTML = '<section id="nested"></section>';
    const nested = root.querySelector('#nested')!.attachShadow({ mode: 'open' });
    nested.innerHTML = '<button id="action">Component action</button><input aria-label="Component editor" value="old"><input type="checkbox" aria-label="Component toggle">';
    nested.querySelector('button')!.addEventListener('click', event => {
      (event.currentTarget as HTMLButtonElement).textContent = 'Component completed';
    });
  });
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
}

test('native pointer preparation and trusted clicks reach nested web component controls', async ({ page }) => {
  await installShadowControls(page);
  const observation = await observe(page);
  const target = observation.elements.find(element => element.name === 'Component action')!;
  const prepared = await page.evaluate(input => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input), actionInput(observation, 'click', target.ref));
  const x = prepared.bounds.x + prepared.bounds.width / 2;
  const y = prepared.bounds.y + prepared.bounds.height / 2;
  const armed = await page.evaluate(({ targetRef, x, y }) => {
    const fixture = window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge; __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard };
    const target = fixture.__NEXA_BROWSER_RUNTIME__.resolveTargetRef(targetRef)!;
    return fixture.__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'shadow-click', { pointerDown: 1, keyDown: 0, input: 0 }, {
      kind: 'pointer', x, y, button: 'left', targetRef, targetContext: fixture.__NEXA_BROWSER_RUNTIME__.targetContextFingerprint(target),
    });
  }, { targetRef: target.ref, x, y });
  expect(armed).toBe(true);
  await page.mouse.click(x, y);
  await expect(page.getByRole('button', { name: 'Component completed' })).toBeVisible();
  expect((await observe(page)).userEpoch).toBe(observation.userEpoch);
});

test('trusted text input reaches nested web component editors without user takeover', async ({ page }) => {
  await installShadowControls(page);
  const observation = await observe(page);
  const target = observation.elements.find(element => element.name === 'Component editor')!;
  const prepared = await page.evaluate(input => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareTrustedText(input), actionInput(observation, 'type', target.ref));
  expect(prepared.focused).toBe(true);
  expect(await page.evaluate(targetRef => {
    const fixture = window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge; __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard };
    const target = fixture.__NEXA_BROWSER_RUNTIME__.resolveTargetRef(targetRef)!;
    return fixture.__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'shadow-text', { pointerDown: 0, keyDown: 0, input: 1 }, {
      kind: 'text', data: '组件 editor', targetRef, targetContext: fixture.__NEXA_BROWSER_RUNTIME__.targetContextFingerprint(target),
    });
  }, target.ref)).toBe(true);
  await page.keyboard.insertText('组件 editor');
  await expect(page.getByRole('textbox', { name: 'Component editor' })).toHaveValue('组件 editor');
  expect((await observe(page)).userEpoch).toBe(observation.userEpoch);
});

test('trusted keyboard activation reaches web components and still detects unrelated user input', async ({ page }) => {
  await installShadowControls(page);
  const observation = await observe(page);
  const target = observation.elements.find(element => element.name === 'Component toggle')!;
  const prepared = await page.evaluate(input => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareTrustedKey(input), actionInput(observation, 'press', target.ref));
  expect(prepared.focused).toBe(true);
  expect(await page.evaluate(targetRef => {
    const fixture = window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge; __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard };
    const target = fixture.__NEXA_BROWSER_RUNTIME__.resolveTargetRef(targetRef)!;
    return fixture.__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'shadow-key', { pointerDown: 0, keyDown: 1, input: 1 }, {
      kind: 'key', key: ' ', targetRef, targetContext: fixture.__NEXA_BROWSER_RUNTIME__.targetContextFingerprint(target),
    });
  }, target.ref)).toBe(true);
  await page.keyboard.press('Space');
  await expect(page.getByRole('checkbox', { name: 'Component toggle' })).toBeChecked();
  expect((await observe(page)).userEpoch).toBe(observation.userEpoch);
  await page.getByRole('button', { name: 'Outside', exact: true }).click();
  expect((await observe(page)).userEpoch).toBeGreaterThan(observation.userEpoch);
});

test('web component pointer preparation rejects an overlay outside its shadow root', async ({ page }) => {
  await installShadowControls(page);
  await page.evaluate(() => {
    const overlay = document.createElement('div');
    overlay.style.cssText = 'position:fixed;inset:0;z-index:999;background:white';
    document.body.append(overlay);
  });
  const observation = await observe(page);
  const target = observation.elements.find(element => element.name === 'Component action')!;
  await expect(page.evaluate(input => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input), actionInput(observation, 'click', target.ref))).rejects.toThrow(/covered by another element/);
});

test('web component controls respect inert shadow hosts', async ({ page }) => {
  await installShadowControls(page);
  await page.locator('#host').evaluate((host: HTMLElement) => { host.inert = true; });
  const observation = await observe(page);
  const target = observation.elements.find(element => element.name === 'Component action')!;
  await expect(page.evaluate(input => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input), actionInput(observation, 'click', target.ref))).rejects.toThrow(/disabled/);
});

test('trusted web component actions reject an enclosing row recycled after arming', async ({ page }) => {
  await installShadowControls(page);
  await page.evaluate(() => {
    const row = document.createElement('article');
    row.innerHTML = '<span id="identity">Account A</span>';
    const host = document.getElementById('host')!;
    host.before(row);
    row.append(host);
  });
  const observation = await observe(page);
  const target = observation.elements.find(element => element.name === 'Component action')!;
  const prepared = await page.evaluate(input => (
    window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }
  ).__NEXA_BROWSER_RUNTIME__.prepareNativePointer(input), actionInput(observation, 'click', target.ref));
  const x = prepared.bounds.x + prepared.bounds.width / 2;
  const y = prepared.bounds.y + prepared.bounds.height / 2;
  expect(await page.evaluate(({ targetRef, x, y }) => {
    const fixture = window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge; __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard };
    const element = fixture.__NEXA_BROWSER_RUNTIME__.resolveTargetRef(targetRef)!;
    return fixture.__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'shadow-recycle', { pointerDown: 1, keyDown: 0, input: 0 }, {
      kind: 'pointer', x, y, button: 'left', targetRef, targetContext: fixture.__NEXA_BROWSER_RUNTIME__.targetContextFingerprint(element),
    });
  }, { targetRef: target.ref, x, y })).toBe(true);
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.locator('#identity').evaluate(el => { el.textContent = 'Account B'; });
  await page.mouse.up();
  await expect(page.getByRole('button', { name: 'Component action', exact: true })).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as {
    __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard;
  }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'shadow-recycle'))).toBe(false);
});

async function targetBinding(page: import('@playwright/test').Page, selector: string) {
  return page.evaluate(selector => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const element = document.querySelector(selector)!;
    const observation = bridge.observe();
    return {
      targetRef: observation.elements.find(item => bridge.resolveTargetRef(item.ref) === element)!.ref,
      targetContext: bridge.targetContextFingerprint(element),
    };
  }, selector);
}

function actionInput(
  observation: BrowserObservation,
  action: string,
  targetRef: string,
  endRef?: string,
): BrowserActionInput {
  return {
    action,
    targetRef,
    endRef,
    button: 'left',
    modifiers: [],
    userEpoch: observation.userEpoch,
    domFingerprint: observation.domFingerprint,
    interactionFingerprint: observation.interactionFingerprint,
    coordinateFingerprint: observation.coordinateFingerprint,
    expected: observation.elements.find(element => element.ref === targetRef),
    expectedEnd: observation.elements.find(element => element.ref === endRef),
  };
}

interface BrowserElement {
  ref: string;
  name: string;
  role: string;
  checked?: boolean | 'mixed';
  pressed?: boolean;
  options?: unknown[];
  optionCount?: number;
  bounds: { x: number; y: number; width: number; height: number };
}

interface BrowserObservation {
  url: string;
  readyState?: string;
  userEpoch: number;
  domFingerprint: string;
  interactionFingerprint: string;
  coordinateFingerprint: string;
  elements: BrowserElement[];
}

interface BrowserVerificationBaseline {
  url: string;
  userEpoch: number;
  domFingerprint: string;
}

interface BrowserActionInput {
  action: string;
  key?: string;
  point?: { x: number; y: number };
  endPoint?: { x: number; y: number };
  presentationId?: string;
  checked?: boolean;
  value?: string;
  values?: string[];
  files?: Array<{ name: string; size: number }>;
  targetRef: string;
  endRef?: string;
  button: string;
  modifiers: string[];
  userEpoch: number;
  domFingerprint: string;
  interactionFingerprint: string;
  coordinateFingerprint: string;
  expected?: BrowserElement;
  expectedEnd?: BrowserElement;
}

test('Screenshot coordinates bind the exact hit target and retain link approval metadata', async ({ page }) => {
  await page.setContent('<body style="margin:0"><a href="https://example.com/details" style="display:block;width:300px;height:100px"><span>Details</span></a><canvas width="300" height="150"></canvas></body>');
  await page.addScriptTag({ content: runtimeSource });
  const result = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const observation = bridge.observe();
    const input = { ...observation, action: 'click', targetRef: '', button: 'left', modifiers: [] };
    const link = bridge.resolvePointerTarget(input, { x: 20, y: 10 }) as BrowserElement & { href: string };
    const point = { x: 25, y: 125 };
    const canvas = bridge.resolvePointerTarget(input, point);
    const prepared = bridge.prepareNativePointer({ ...input, point, targetRef: canvas.ref, expected: canvas });
    const failures = [{ x: -1, y: 20 }, { x: innerWidth, y: 10 }, { x: NaN, y: 20 }].map(point => {
      try { bridge.resolvePointerTarget(input, point); return false; } catch { return true; }
    });
    document.querySelector('canvas')!.replaceWith(document.querySelector('canvas')!.cloneNode());
    try { bridge.resolvePointerTarget(input, point); failures.push(false); } catch { failures.push(true); }
    bridge.invalidateForUserTakeover();
    try { bridge.resolvePointerTarget(input, point); failures.push(false); } catch { failures.push(true); }
    return { link, prepared, failures };
  });
  expect(result.link.href).toBe('https://example.com/details');
  expect(result.prepared.bounds).toEqual({ x: 25, y: 125, width: 0, height: 0 });
  expect(result.failures).toEqual([true, true, true, true, true]);
});

for (const coverDestination of [false, true]) test(`Native drag ${coverDestination ? 'rejects a newly covered destination' : 'also delivers trusted HTML drop events'}`, async ({ page }) => {
  await page.setContent('<div draggable="true" style="position:absolute;left:20px;top:20px;width:80px;height:80px" ondragstart="event.dataTransfer.setData(\'text/plain\',\'fixture\')">Source</div><div data-dropzone style="position:absolute;left:220px;top:20px;width:100px;height:100px" ondragover="event.preventDefault()" ondrop="event.preventDefault();window.dropped=event.isTrusted&&event.dataTransfer.getData(\'text/plain\')===\'fixture\'">Destination</div>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  const prepared = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const observation = bridge.observe();
    const target = observation.elements.find(el => el.name === 'Source')!, end = observation.elements.find(el => el.name === 'Destination')!;
    return bridge.prepareTrustedDrag({ ...observation, action: 'drag', targetRef: target.ref, endRef: end.ref, expected: target, expectedEnd: end, button: 'left', modifiers: [] });
  });
  expect(await page.evaluate(prepared => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'html-drag', { pointerDown: 1, keyDown: 0, input: 0 }, { kind: 'drag', x: 60, y: 60, endX: 270, endY: 70, button: 'left', ...prepared }), prepared)).toBe(true);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 60, y: 60 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: 60, y: 60, button: 'left', buttons: 1, clickCount: 1 });
  if (coverDestination) await page.evaluate(() => {
    const overlay = document.createElement('div');
    overlay.style.cssText = 'position:absolute;left:220px;top:20px;width:100px;height:100px;z-index:999';
    overlay.ondragover = event => event.preventDefault();
    overlay.ondrop = event => { event.preventDefault(); (window as unknown as { overlayDropped: boolean }).overlayDropped = true; };
    document.body.append(overlay);
  });
  for (let step = 1; step <= 16; step++) await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 60 + 210 * step / 16, y: 60 + 10 * step / 16, button: 'left', buttons: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 270, y: 70, button: 'left', buttons: 0, clickCount: 1 });
  if (coverDestination) {
    expect(await page.evaluate(() => (window as unknown as { overlayDropped: boolean }).overlayDropped)).toBeUndefined();
    expect(await page.evaluate(() => (window as unknown as { dropped: boolean }).dropped)).toBeUndefined();
  } else expect(await page.evaluate(() => (window as unknown as { dropped: boolean }).dropped)).toBe(true);
  expect(await page.evaluate(() => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'html-drag'))).toBe(!coverDestination);
});

test('Screenshot input and DOM-only probes avoid reading styles from unrelated animated regions', async ({page}) => {
  await page.setContent('<style>body{margin:0}button{position:absolute;top:16px;width:88px;height:40px}#target{left:8px}#distant{left:600px}.decoration{position:absolute;left:520px;top:250px;width:24px;height:16px}</style>'
    + '<button id="target" onclick="this.dataset.clicked=\'yes\'">Choose</button><button id="distant">Busy</button>'
    + '<section>' + '<div class="decoration"></div>'.repeat(300) + '</section>');
  await page.addScriptTag({content:runtimeSource});
  const result = await page.evaluate(() => {
    const bridge = (window as unknown as {__NEXA_BROWSER_RUNTIME__:BrowserBridge}).__NEXA_BROWSER_RUNTIME__;
    const before = bridge.observe();
    const distant = document.querySelector<HTMLElement>('#distant')!;
    distant.style.transform = 'translateX(25px)';
    const after = bridge.observe();
    const originalStyle = window.getComputedStyle.bind(window);
    const originalBounds = Element.prototype.getBoundingClientRect;
    let unrelatedStyles = 0, unrelatedBounds = 0;
    window.getComputedStyle = (element, pseudo) => {
      if (element.classList.contains('decoration')) unrelatedStyles++;
      return originalStyle(element, pseudo);
    };
    Element.prototype.getBoundingClientRect = function() {
      if (this.classList.contains('decoration')) unrelatedBounds++;
      return originalBounds.call(this);
    };
    try {
      const probe = bridge.observe({}, false);
      const point = {x:40, y:32};
      const input = {...before, action:'click', targetRef:'', button:'left', modifiers:[], coordinateOnly:true, point};
      const expected = bridge.resolvePointerTarget(input, point);
      const resolved = {...input, expected, targetRef:expected.ref};
      bridge.previewAction(resolved);
      const prepared = bridge.prepareNativePointer(resolved);
      return {point:prepared.bounds, name:expected.name, changed:before.interactionFingerprint !== after.interactionFingerprint,
        probeEvidence:probe.coordinateFingerprint, unrelatedStyles, unrelatedBounds};
    } finally {
      window.getComputedStyle = originalStyle;
      Element.prototype.getBoundingClientRect = originalBounds;
    }
  });
  expect(result).toMatchObject({name:'Choose', changed:true, probeEvidence:'', unrelatedStyles:0, unrelatedBounds:0});
  await page.mouse.click(result.point.x, result.point.y);
  await expect(page.locator('#target')).toHaveAttribute('data-clicked', 'yes');
});

for (const change of ['stacking', 'overlay', 'iframe', 'recycled row'] as const) {
  test(`Screenshot point rejects a local ${change} change`, async ({page}) => {
    await page.setContent('<style>.layer {position:absolute;top:10px;left:10px;width:120px;height:80px}</style>'
      + '<article data-row-id="original"><canvas class="layer" id="back" style="z-index:1"></canvas><canvas class="layer" id="front" style="z-index:2"></canvas></article>');
    await page.addScriptTag({content:runtimeSource});
    const rejected = await page.evaluate(change => {
      const bridge = (window as unknown as {__NEXA_BROWSER_RUNTIME__:BrowserBridge}).__NEXA_BROWSER_RUNTIME__;
      const before = bridge.observe();
      const point = {x:40,y:32};
      const input = {...before, action:'click', targetRef:'', button:'left', modifiers:[], point};
      bridge.resolvePointerTarget(input, point);
      if (change === 'stacking') document.getElementById('back')!.style.zIndex = '3';
      if (change === 'recycled row') document.querySelector('article')!.dataset.rowId = 'replacement';
      if (change === 'overlay' || change === 'iframe') {
        const cover = document.createElement(change === 'iframe' ? 'iframe' : 'div');
        cover.className = 'layer'; cover.style.zIndex = '4'; document.body.append(cover);
      }
      try { bridge.resolvePointerTarget(input, point); return false; } catch { return true; }
    }, change);
    expect(rejected).toBe(true);
  });
}

test('Screenshot coordinates reject an existing canvas moved under the old point', async ({ page }) => {
  await page.setContent('<canvas id=first style="position:absolute;left:0;top:0;width:100px;height:100px"></canvas><canvas id=second style="position:absolute;left:200px;top:0;width:100px;height:100px"></canvas>');
  await page.addScriptTag({ content: runtimeSource });
  const rejected = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const before = bridge.observe();
    document.getElementById('first')!.style.left = '200px';
    document.getElementById('second')!.style.left = '0';
    const rejectsOld = () => {
      try { bridge.resolvePointerTarget({ ...before, action: 'click', targetRef: '', button: 'left', modifiers: [] }, { x: 50, y: 50 }); return false; } catch { return true; }
    };
    const immediate = rejectsOld();
    bridge.observe();
    return [immediate, rejectsOld()];
  });
  expect(rejected).toEqual([true, true]);
});

test('Explicit drag points work within the visible part of a large canvas', async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 600 });
  await page.setContent('<body style="margin:0"><canvas width=1200 height=1200></canvas></body>');
  await page.addScriptTag({ content: runtimeSource });
  const bounds = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const before = bridge.observe();
    const input = { ...before, action: 'drag', targetRef: '', button: 'left', modifiers: [], point: { x: 40, y: 40 }, endPoint: { x: 150, y: 150 } };
    const target = bridge.resolvePointerTarget(input, input.point);
    return bridge.prepareTrustedDrag({ ...input, targetRef: target.ref, endRef: target.ref, expected: target, expectedEnd: target }).endBounds;
  });
  expect(bounds).toEqual({ x: 150, y: 150, width: 0, height: 0 });
});

for (const { border, scale, shiftFrame } of [
  { border: 0, scale: 1, shiftFrame: false },
  { border: 0, scale: 1, shiftFrame: true },
  { border: 24, scale: 1, shiftFrame: false },
  { border: 12, scale: 1.5, shiftFrame: false },
]) test(`Same-origin frame drag ${shiftFrame ? 'blocks a shifted-frame drop' : `reaches the original destination (border ${border}, scale ${scale})`}`, async ({ page }) => {
  await page.setContent(`<iframe style="position:absolute;left:30px;top:30px;width:600px;height:300px;border:${border}px solid black;transform:scale(${scale});transform-origin:top left"></iframe>`);
  const frame = page.frames()[1];
  await frame.setContent('<div draggable="true" style="position:absolute;left:20px;top:20px;width:80px;height:80px" ondragstart="event.dataTransfer.setData(\'text/plain\',\'fixture\')">Frame source</div><div data-dropzone style="position:absolute;left:220px;top:20px;width:100px;height:100px" ondragover="event.preventDefault()" ondrop="event.preventDefault();window.dropped=\'original\'">Frame destination</div>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  await frame.addScriptTag({ content: takeoverSource });
  const prepared = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const before = bridge.observe();
    const target = before.elements.find(el => el.name === 'Frame source')!, end = before.elements.find(el => el.name === 'Frame destination')!;
    return bridge.prepareTrustedDrag({ ...before, action: 'drag', targetRef: target.ref, endRef: end.ref, expected: target, expectedEnd: end, button: 'left', modifiers: [] });
  });
  const start = { x: prepared.bounds.x + prepared.bounds.width / 2, y: prepared.bounds.y + prepared.bounds.height / 2 };
  const end = { x: prepared.endBounds.x + prepared.endBounds.width / 2, y: prepared.endBounds.y + prepared.endBounds.height / 2 };
  expect(start.x).toBeCloseTo(30 + (border + 60) * scale);
  expect(start.y).toBeCloseTo(30 + (border + 60) * scale);
  expect(await page.evaluate(({ prepared, start, end }) => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'frame-drag', { pointerDown: 1, keyDown: 0, input: 0 }, { kind: 'drag', x: start.x, y: start.y, endX: end.x, endY: end.y, button: 'left', ...prepared }), { prepared, start, end })).toBe(true);
  // Let the authenticated arm relay reach the child before native input.
  await frame.evaluate(() => new Promise(resolve => setTimeout(resolve, 0)));
  expect(await frame.evaluate(() => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: { expects(type: string, event: unknown): boolean } }).__NEXA_TRUSTED_INPUT_GUARD__.expects('pointerdown', { button: 0, clientX: 60, clientY: 60, target: document.querySelector('[draggable]') }))).toBe(true);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...start });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...start, button: 'left', buttons: 1, clickCount: 1 });
  if (shiftFrame) {
    await page.locator('iframe').evaluate(el => { (el as HTMLElement).style.left = '50px'; });
    await frame.evaluate(() => {
      const overlay = document.createElement('div');
      overlay.style.cssText = 'position:absolute;left:200px;top:20px;width:100px;height:100px;z-index:999';
      overlay.ondragover = event => event.preventDefault();
      overlay.ondrop = event => { event.preventDefault(); (window as unknown as { dropped: string }).dropped = 'overlay'; };
      document.body.append(overlay);
    });
  }
  for (let step = 1; step <= 16; step++) await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: start.x + (end.x - start.x) * step / 16, y: start.y + (end.y - start.y) * step / 16, button: 'left', buttons: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...end, button: 'left', buttons: 0, clickCount: 1 });
  if (shiftFrame) expect(await frame.evaluate(() => (window as unknown as { dropped: string }).dropped)).toBeUndefined();
  else expect(await frame.evaluate(() => (window as unknown as { dropped: string }).dropped)).toBe('original');
  expect(await page.evaluate(() => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'frame-drag'))).toBe(!shiftFrame);
  if (!shiftFrame) {
    await page.locator('iframe').evaluate(element => { (element as HTMLElement).style.transform = 'rotate(5deg)'; });
    const rejection = await page.evaluate(() => {
      const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
      const observation = bridge.observe();
      const target = observation.elements.find(element => element.name === 'Frame source')!;
      try { bridge.prepareNativePointer({ ...observation, action: 'click', targetRef: target.ref, expected: target, button: 'left', modifiers: [] }); }
      catch (error) { return String(error); }
      return 'unexpected admission';
    });
    expect(rejection).toContain('rotated, skewed, mirrored or perspective iframe');
  }
});

test('Trusted wheel reaches the nested scroll area without surrendering browser control', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setContent('<body style="margin:0;height:2000px"><div style="height:200px;width:300px;overflow:auto"><div style="height:1500px">Nested content</div></div></body>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  const binding = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    const observation = bridge.observe();
    const input = { ...observation, action: 'scroll', targetRef: '', point: { x: 100, y: 100 }, button: 'left', modifiers: [] };
    const target = bridge.resolvePointerTarget(input, input.point);
    const wheel = { ...input, presentationId: 'wheel', showCursor: true, scrollY: 240, targetRef: target.ref, expected: target };
    bridge.previewAction(wheel);
    const prepared = bridge.prepareNativePointer(wheel);
    return { targetRef: prepared.targetRef, targetContext: prepared.targetContext, userEpoch: observation.userEpoch };
  });
  const cursor = page.locator('[data-nexa-agent-cursor]');
  await expect(cursor).toHaveAttribute('data-nexa-direction', 'down');
  await expect(cursor.locator('[data-nexa-action-badge]')).toBeVisible();
  expect(await page.evaluate(binding => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'wheel', { pointerDown: 0, keyDown: 0, input: 0, wheel: 1 }, { kind: 'wheel', x: 100, y: 100, deltaX: 0, deltaY: 240, ...binding }), binding)).toBe(true);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 100, y: 100, deltaX: 0, deltaY: 240 });
  await expect.poll(() => page.locator('body > div').evaluate(el => el.scrollTop)).toBeGreaterThan(0);
  expect(await page.evaluate(() => scrollY)).toBe(0);
  expect((await observe(page)).userEpoch).toBe(binding.userEpoch);
  expect(await page.evaluate(() => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'wheel'))).toBe(true);
  await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    bridge.finishPresentation('wheel');
  });
  await expect(cursor).toHaveAttribute('data-nexa-action', 'idle');
  await expect(cursor).toBeVisible();
  await expect(cursor.locator('[data-nexa-action-badge]')).toHaveCount(0);
  const directions = await page.evaluate(() => {
    const bridge = (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__;
    return [[0, -100], [-100, 0], [100, 0]].map(([scrollX, scrollY]) => {
      const input = { ...bridge.observe(), action: 'scroll', targetRef: '', showCursor: true, presentationId: String(scrollX), button: 'left', modifiers: [], scrollX, scrollY };
      bridge.previewAction(input);
      bridge.finishPresentation('wheel');
      bridge.cancelPresentation('wheel');
      return document.querySelector<HTMLElement>('[data-nexa-agent-cursor]')?.dataset.nexaDirection;
    });
  });
  expect(directions).toEqual(['up', 'left', 'right']);
  await expect(cursor).toHaveCount(1);
  await page.evaluate(() => (window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge }).__NEXA_BROWSER_RUNTIME__.invalidateForUserTakeover());
  await expect(cursor).toHaveCount(0);
});

test('Trusted drag delivers real held-button pointer events to a canvas', async ({ page }) => {
  await page.setContent('<body style="margin:0"><canvas width="500" height="300"></canvas></body>');
  await page.addScriptTag({ content: runtimeSource });
  await page.addScriptTag({ content: takeoverSource });
  const prepared = await page.evaluate(() => {
    const fixture = window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge; dragEvents: Array<{ type: string; trusted: boolean; buttons: number; tip: number[]; point: number[] }> };
    fixture.dragEvents = [];
    for (const type of ['pointerdown', 'pointermove', 'pointerup']) document.querySelector('canvas')!.addEventListener(type, event => {
      const p = event as PointerEvent;
      const path = document.querySelector<SVGPathElement>('[data-nexa-agent-cursor] path')!;
      const painted = path.getPointAtLength(0).matrixTransform(path.getScreenCTM()!);
      fixture.dragEvents.push({ type, trusted: event.isTrusted, buttons: p.buttons, tip: [painted.x, painted.y], point: [p.clientX, p.clientY] });
    });
    document.querySelector('canvas')!.addEventListener('pointermove', event => {
      if ((event as PointerEvent).buttons !== 1) return;
      const drawing = document.querySelector('canvas')!.getContext('2d')!;
      drawing.fillStyle = 'red';
      drawing.fillRect(0, 0, 200, 100);
    });
    const bridge = fixture.__NEXA_BROWSER_RUNTIME__;
    const observation = bridge.observe();
    const input = { ...observation, action: 'drag', targetRef: '', point: { x: 30, y: 40 }, endPoint: { x: 250, y: 160 }, button: 'left', modifiers: [] };
    const start = bridge.resolvePointerTarget(input, input.point);
    const end = bridge.resolvePointerTarget(input, input.endPoint);
    const action = { ...input, targetRef: start.ref, expected: start, endRef: end.ref, expectedEnd: end, presentationId: 'canvas-drag', showCursor: true };
    bridge.previewAction(action);
    return { ...bridge.prepareTrustedDrag(action), userEpoch: observation.userEpoch, domFingerprint: observation.domFingerprint };
  });
  const beforePixels = await page.screenshot();
  expect(await page.evaluate(prepared => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.arm('playwright-takeover-token', 'drag', { pointerDown: 1, keyDown: 0, input: 0 }, { kind: 'drag', x: 30, y: 40, endX: 250, endY: 160, button: 'left', ...prepared }), prepared)).toBe(true);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 30, y: 40 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: 30, y: 40, button: 'left', buttons: 1, clickCount: 1 });
  for (let step = 1; step <= 8; step++) await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 30 + 220 * step / 8, y: 40 + 120 * step / 8, button: 'left', buttons: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 250, y: 160, button: 'left', buttons: 0, clickCount: 1 });
  const events = await page.evaluate(() => (window as unknown as { dragEvents: Array<{ type: string; trusted: boolean; buttons: number; tip: number[]; point: number[] }> }).dragEvents);
  for (const event of events) {
    expect(Math.hypot(event.tip[0] - event.point[0], event.tip[1] - event.point[1]), JSON.stringify(event)).toBeLessThan(1);
  }
  expect(events.filter(event => event.type === 'pointermove' && event.buttons === 1)).toHaveLength(8);
  expect(events.every(event => event.trusted)).toBe(true);
  expect(events.at(-1)?.type).toBe('pointerup');
  expect(await page.evaluate(() => (window as unknown as { __NEXA_TRUSTED_INPUT_GUARD__: TrustedInputGuard }).__NEXA_TRUSTED_INPUT_GUARD__.disarm('playwright-takeover-token', 'drag'))).toBe(true);
  const finalObservation = await observe(page);
  expect(finalObservation.userEpoch).toBe(prepared.userEpoch);
  expect(finalObservation.domFingerprint).toBe(prepared.domFingerprint);
  expect((await page.screenshot()).equals(beforePixels)).toBe(false);
  const portable = await page.evaluate(() => {
    const fixture = window as unknown as { __NEXA_BROWSER_RUNTIME__: BrowserBridge; dragEvents: Array<{ type: string; tip: number[]; point: number[] }> };
    const bridge = fixture.__NEXA_BROWSER_RUNTIME__;
    fixture.dragEvents = [];
    const observation = bridge.observe();
    const input = { ...observation, action: 'drag', targetRef: '', point: { x: 42, y: 57 }, endPoint: { x: 207, y: 133 }, button: 'left', modifiers: [] };
    const start = bridge.resolvePointerTarget(input, input.point);
    const end = bridge.resolvePointerTarget(input, input.endPoint);
    const action = { ...input, targetRef: start.ref, expected: start, endRef: end.ref, expectedEnd: end, presentationId: 'portable-drag', showCursor: true };
    bridge.previewAction(action);
    bridge.act(action);
    return fixture.dragEvents;
  });
  expect(portable.find(event => event.type === 'pointerdown')?.point).toEqual([42, 57]);
  expect(portable.at(-1)?.point).toEqual([207, 133]);
  for (const event of portable) expect(event.tip).toEqual(event.point);
});

interface BrowserBridge {
  probeAction(options?: Record<string, unknown>, formId?: string): BrowserVerificationBaseline & { formMatched?: boolean };
  confirmHighlight(input: BrowserActionInput): boolean;
  validateAction(input: BrowserActionInput): boolean;
  resolvePointerTarget(input: BrowserActionInput, point: { x: number; y: number }): BrowserElement;
  prepareTrustedDrag(input: BrowserActionInput): { targetRef: string; targetContext: string; endRef: string; endContext: string; bounds: { x: number; y: number; width: number; height: number }; endBounds: { x: number; y: number; width: number; height: number } };
  prepareTrustedUpload(input: BrowserActionInput): { targetRef: string; targetContext: string; verificationBaseline: BrowserVerificationBaseline };
  targetContextFingerprint(element: Element): string;
  resolveTargetRef(ref: string): Element | null;
  observe(options?: Record<string, unknown>, captureCoordinates?: boolean): BrowserObservation;
  previewAction(input: BrowserActionInput): { durationMs: number; presentationId: string };
  presentationStatus(id: string): { id: string; status: string };
  finishPresentation(id: string): boolean;
  cancelPresentation(id: string): boolean;
  beginCapture(id: string): { id: string };
  captureStatus(id: string): { id: string; status: string };
  endCapture(id: string): boolean;
  prepareNativePointer(input: BrowserActionInput, prepared?: { targetRef: string; targetContext: string; bounds: { x: number; y: number; width: number; height: number } }): {
    targetRef: string;
    targetContext: string;
    stateMatched?: boolean;
    bounds: { x: number; y: number; width: number; height: number };
    verificationBaseline: BrowserVerificationBaseline;
  };
  prepareTrustedText(input: BrowserActionInput): {
    focused: boolean;
    verificationBaseline: BrowserVerificationBaseline;
  };
  prepareTrustedKey(input: BrowserActionInput): {
    focused: boolean;
    verificationBaseline: BrowserVerificationBaseline;
  };
  act(input: BrowserActionInput): { inputSent: boolean };
  invalidateForUserTakeover(): void;
}

function snapshotChanged(
  before: BrowserVerificationBaseline,
  after: BrowserObservation,
): boolean {
  return before.url !== after.url
    || before.domFingerprint !== after.domFingerprint
    || before.userEpoch !== after.userEpoch;
}

interface TrustedInputGuard {
  disarm(token: string, operationId: string): boolean;
  arm(
    token: string,
    operationId: string,
    budget: { pointerDown: number; keyDown: number; input: number; wheel?: number },
    expected: ({
      kind: 'pointer';
      x: number;
      y: number;
      button: 'left' | 'middle' | 'right';
    } | { kind: 'wheel'; x: number; y: number; deltaX: number; deltaY: number } | { kind: 'drag'; x: number; y: number; endX: number; endY: number; endRef: string; endContext: string; button: 'left' } | { kind: 'text'; data: string } | { kind: 'key'; key: string; modifiers?: number } | { kind: 'files'; files: Array<{ name: string; size: number }> }) & { targetRef: string; targetContext: string },
  ): boolean;
}
