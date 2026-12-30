import { expect, test } from '@playwright/test';
import { expectDraft } from './draft-editor';
import { selectControl } from './select-control';
import { waterColor } from './duplex-water';

test.use({hasTouch:true, launchOptions:{args:['--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream']}});

test.describe('Android duplex composer', () => {
  test('OpenRouter mobile voice tools apply to one call only', async ({ page, context }) => {
    await context.grantPermissions(['microphone']);
    await page.setViewportSize({width:320,height:720});
    await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&target=phone&router');
    const slot = page.getByTestId('mobile-composer-primary');
    const trigger = slot.getByRole('button',{name:'Voice tools',exact:true});
    const call = slot.getByTestId('composer-voice-action');
    const starts = () => page.evaluate(() => (window as any).phoneDuplex.actions
      .filter((item:any)=>item.method==='live.start').map((item:any)=>item.input.chatTools));
    await expect(trigger).toHaveAttribute('aria-pressed','false');
    expect(await call.evaluate(el=>el.getBoundingClientRect().right)).toBeLessThanOrEqual(320);
    for (const useTools of [false,true]) {
      if (useTools) {
        await trigger.tap();
        await page.getByRole('switch',{name:'Voice tools'}).tap();
        await page.keyboard.press('Escape');
        await expect(trigger).toHaveAttribute('aria-pressed','true');
      }
      await call.tap();
      await expect.poll(starts).toEqual(useTools ? [false,true] : [false]);
      await page.getByRole('dialog',{name:'Voice conversation'}).getByRole('button',{name:'End voice chat'}).tap();
      await expect(trigger).toHaveAttribute('aria-pressed','false');
    }
  });
  test('standalone retry carries stricter live tool and Plan choices to native admission', async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&target=phone');
    const options = page.locator('.native-composer-actions').getByRole('button',{name:'Attach files',exact:true});
    await options.tap();
    const approval = page.locator('.mobile-approval-chip select');
    await approval.selectOption('allow_all');
    await approval.selectOption('deny_all');
    await options.tap();
    await page.locator('.mobile-plan-chip').tap();
    await page.evaluate(() => (window as any).phoneDuplex.setRun('paused', true));
    await page.getByTestId('remote-run-status').getByRole('button', {name:'Retry'}).tap();
    await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.actions.at(-1)))
      .toEqual({method:'chat.retry',input:{conversationId:'chat',runId:'run',retryRevision:'turn:8:paused::',options:{executionMode:'plan',toolApprovalMode:'deny_all'}}});
  });
  test('standalone phone Live launches a replayed voice task once in its bound chat', async ({page,context}) => {
    await context.grantPermissions(['microphone']);
    await page.setViewportSize({width:390,height:844});
    await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&target=phone&workspace=1');
    await page.getByRole('button',{name:'Attach files',exact:true}).tap();
    await page.locator('summary').filter({hasText:'Take screenshot'}).tap();
    await page.getByRole('button',{name:'Live observation',exact:true}).tap();
    const workspace = page.getByTestId('live-workspace');
    const start = workspace.getByRole('button',{name:'Start Live',exact:true});
    const pending = () => page.evaluate(() => (window as any).phoneDuplex.requestTask());
    const actions = (method:string) => page.evaluate(method =>
      (window as any).phoneDuplex.actions.filter((action:{method:string}) => action.method === method),method);
    await selectControl(workspace.getByRole('combobox',{name:'Voice',exact:true}), 'xiaoman');
    await start.tap();
    await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.audio())).toBeGreaterThan(0);
    expect((await actions('live.start')).at(-1)?.input.voice).toBe('xiaoman');
    await pending();
    await workspace.getByRole('button',{name:'Stop capture'}).tap();
    expect(await actions('chat.start')).toHaveLength(0);
    await selectControl(workspace.getByRole('combobox',{name:'Voice conversation'}),'chat');
    await start.tap();
    await expect.poll(async () => (await actions('live.start')).at(-1)?.input.conversationId).toBe('chat');
    expect((await actions('live.start')).at(-1)?.input.voice).toBe('xiaoman');
    await pending(); await pending();
    await expect.poll(async () => (await actions('live.resolveDelegation')).length).toBe(1);
    const launches = await actions('chat.start');
    expect(launches).toHaveLength(1);
    expect(launches[0].input).toMatchObject({conversationId:'chat',message:'Prepare the field notes',requestId:expect.stringMatching(/^[\da-f]{8}-[\da-f]{4}-8[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/),options:{executionMode:'plan',toolApprovalMode:'ask'}});
    expect(launches[0].input.options).not.toHaveProperty('connectionId');
    expect((await actions('live.resolveDelegation'))[0].input).toMatchObject({id:'d:fixture', result:expect.stringContaining('run')});
    await workspace.getByRole('button',{name:'Stop capture'}).tap();
  });
  for (const target of ['phone','computer'] as const) {
    test(`${target} uses the send position for voice, drafts and verified task controls`, async ({page,context}, info) => {
      await context.grantPermissions(['microphone']);
      await page.setViewportSize({width:320,height:720});
      await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&target=' + target);
      const slot = page.getByTestId('mobile-composer-primary');
      const call = slot.getByRole('button',{name:'Start voice chat',exact:true});
      const draft = page.getByRole('textbox',{name:'Message',exact:true});
      await expect(call).toBeEnabled();
      for (const width of [320,390]) {
        await page.setViewportSize({width,height:720});
        const before = (await call.boundingBox())!;
        expect(before.width).toBeGreaterThanOrEqual(44);
        expect(before.x + before.width).toBeLessThanOrEqual(width);
        await draft.tap();await draft.fill('/outline');
        const send = slot.getByRole('button',{name:'Send',exact:true});
        await expect(send).toBeEnabled();
        expect(await send.boundingBox()).toEqual(before);
        await draft.fill('');
      }
      const plus = page.locator('.native-composer-actions').getByRole('button',{name:'Attach files',exact:true});
      await plus.tap();
      await page.getByRole('button',{name:'Computer Use',exact:true}).tap();
      await expect(plus).toHaveAttribute('aria-expanded','false');
      expect(await page.evaluate(() => (window as any).phoneDuplex.actions.at(-1)?.method)).toBe('settings.computerUse');
      await plus.tap();
      await page.locator('input[type=file][multiple]').first().setInputFiles({name:'note.txt',mimeType:'text/plain',buffer:Buffer.from('note')});
      await expect(slot.getByRole('button',{name:'Send',exact:true})).toBeEnabled();
      await expect(plus).toHaveAttribute('aria-expanded','false');
      await expect(page.getByTestId('remote-draft-files')).toContainText('note.txt');
      await page.getByRole('button',{name:'Remove attachment'}).tap();
      await expect(page.getByTestId('remote-draft-files')).toHaveCount(0);
      await call.tap();
      await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.audio())).toBeGreaterThan(1);
      const activity = page.getByRole('dialog',{name:'Voice conversation'});
      await expect(activity).toBeVisible();
      await expect(page.getByTestId('composer-live-shelf')).toHaveCount(0);
      const mute = page.getByRole('button',{name:'Mute microphone',exact:true});
      await expect(mute).toBeEnabled();
      await mute.tap();
      const unmute = page.getByRole('button',{name:'Unmute microphone',exact:true});
      await expect(unmute).toHaveAttribute('aria-pressed','true');
      await unmute.tap();
      const surface = activity.locator('canvas');
      const scenery = activity.getByRole('combobox',{name:'Water scene'});
      await scenery.selectOption('stream');
      await surface.tap({position:{x:70,y:215}});
      const sampleWater = () => surface.evaluate(canvas => {
        if (!(canvas instanceof HTMLCanvasElement)) throw new Error('Missing voice canvas');
        const sample = document.createElement('canvas');
        sample.width = 36; sample.height = 48;
        sample.getContext('2d')!.drawImage(canvas, 0, 0, 36, 48);
        return sample.toDataURL();
      });
      const firstFrame = await sampleWater();
      await expect.poll(sampleWater).not.toBe(firstFrame);
      await page.emulateMedia({colorScheme:'light'});
      await expect.poll(async () => Math.min(...await waterColor(activity))).toBeGreaterThan(175);
      await activity.screenshot({path:info.outputPath('android-' + target + '-light.png')});
      await page.emulateMedia({colorScheme:'dark'});
      await expect.poll(async () => Math.max(...await waterColor(activity))).toBeLessThan(100);
      expect(await page.evaluate(() => (window as any).phoneDuplex.tracks())).toEqual(['live']);
      await page.screenshot({path:info.outputPath('android-' + target + '-duplex.png')});
      await activity.getByRole('button', {name:'Minimize window'}).tap();
      await draft.fill('Keep the meeting notes');
      await expect(slot.getByRole('button',{name:'Send',exact:true})).toBeEnabled();
      await page.getByRole('button',{name:'Voice conversation',exact:true}).tap();
      await expect(scenery).toHaveValue('stream');
      await expect(activity.getByRole('button',{name:'End voice chat'})).toBeEnabled();
      await activity.getByRole('button',{name:'Minimize window'}).tap();
      await draft.fill('');
      await expect(slot.getByRole('button',{name:'End voice chat'})).toBeEnabled();
      await slot.getByRole('button',{name:'End voice chat'}).tap();
      await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.tracks())).toEqual(['ended']);
      await page.evaluate(() => (window as any).phoneDuplex.setRun('running',false));
      const stop = slot.getByRole('button',{name:'Stop',exact:true});
      await expect(stop).toBeEnabled();
      for (const width of [390,320]) {
        await page.setViewportSize({width,height:680});
        const before = (await stop.boundingBox())!;
        await draft.fill('Use these notes');
        const steer = slot.getByRole('button',{name:'Steering message',exact:true});
        await expect(steer).toBeEnabled();
        await expect(stop).toBeInViewport({ratio:1});
        const after = (await stop.boundingBox())!;
        const adjacent = (await steer.boundingBox())!;
        expect(after.x).toBeCloseTo(before.x,0);
        expect(after.width).toBeGreaterThanOrEqual(44);
        expect(adjacent.x + adjacent.width).toBeLessThanOrEqual(after.x);
        if (width === 390) await draft.fill('');
      }
      await stop.tap();
      await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.actions.filter((item:any) => item.method==='chat.stop')))
        .toEqual([{method:'chat.stop',input:{conversationId:'chat',runId:'run'}}]);
      await expectDraft(draft, 'Use these notes');
      await draft.fill('');
      await page.evaluate(() => (window as any).phoneDuplex.setRun('paused',false));
      await expect(slot.getByRole('button',{name:'Start voice chat again'})).toBeEnabled();
      await page.evaluate(() => (window as any).phoneDuplex.setRun('paused',true));
      await slot.getByRole('button',{name:'Resume task'}).tap();
      const resume = await page.evaluate(() => (window as any).phoneDuplex.actions.at(-1));
      expect(resume.method).toBe(target === 'phone' ? 'chat.start' : 'chat.continue');
      expect(resume.input).toMatchObject(target === 'phone' ? {conversationId:'chat',checkpointId:'checkpoint'} : {conversationId:'chat',runId:'run'});
      await page.evaluate(() => (window as any).phoneDuplex.setRun('awaiting_user_input', false));
      const retry = page.getByRole('button',{name:'Retry with saved answers'});
      await expect(retry).toBeVisible();
      await expect(page.getByLabel('Which day?')).toHaveCount(0);
      await retry.tap();
      await expect(retry).toHaveCount(0);
      const saved = {interactionId:'question',resumeToken:'token',retrySaved:{conversationId:'chat',runId:'run'}};
      expect(await page.evaluate(() => (window as any).phoneDuplex.actions.at(-1)))
        .toEqual({method:'interactions.respond',input:target === 'phone'
          ? {...saved, options:{executionMode:'normal',toolApprovalMode:'ask'}} : {input:saved}});
    });
  }
});
