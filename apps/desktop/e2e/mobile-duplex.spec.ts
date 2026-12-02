import { expect, test } from '@playwright/test';

test.use({hasTouch:true, launchOptions:{args:['--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream']}});

test.describe('Android duplex composer', () => {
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
      await page.locator('input[type=file][multiple]').first().setInputFiles({name:'note.txt',mimeType:'text/plain',buffer:Buffer.from('note')});
      await expect(slot.getByRole('button',{name:'Send',exact:true})).toBeEnabled();
      await page.getByRole('button',{name:'Remove attachment'}).tap();
      await plus.tap();
      await call.tap();
      await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.audio())).toBeGreaterThan(1);
      const activity = page.getByTestId('composer-live-shelf');
      const mute = page.getByRole('button',{name:'Mute microphone',exact:true});
      await expect(mute).toBeEnabled();
      await mute.tap();
      const unmute = page.getByRole('button',{name:'Unmute microphone',exact:true});
      await expect(unmute).toHaveAttribute('aria-pressed','true');
      await unmute.tap();
      await draft.fill('Keep the meeting notes');
      await expect(slot.getByRole('button',{name:'Send',exact:true})).toBeEnabled();
      await expect(activity.getByRole('button',{name:'End voice chat'})).toBeEnabled();
      await draft.fill('');
      await expect(slot.getByRole('button',{name:'End voice chat'})).toBeEnabled();
      await page.screenshot({path:info.outputPath('android-' + target + '-duplex.png')});
      await slot.getByRole('button',{name:'End voice chat'}).tap();
      await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.tracks())).toEqual(['ended']);
      await page.evaluate(() => (window as any).phoneDuplex.setRun('running',false));
      await expect(slot.getByRole('button',{name:'Stop',exact:true})).toBeEnabled();
      await draft.fill('Use these notes');
      await expect(slot.getByRole('button',{name:'Steering message',exact:true})).toBeEnabled();
      await draft.fill('');
      await page.evaluate(() => (window as any).phoneDuplex.setRun('paused',false));
      await expect(slot.getByRole('button',{name:'Start voice chat again'})).toBeEnabled();
      await page.evaluate(() => (window as any).phoneDuplex.setRun('paused',true));
      await slot.getByRole('button',{name:'Resume task'}).tap();
      const resume = await page.evaluate(() => (window as any).phoneDuplex.actions.at(-1));
      expect(resume.method).toBe(target === 'phone' ? 'chat.start' : 'chat.continue');
      expect(resume.input).toMatchObject(target === 'phone' ? {conversationId:'chat',checkpointId:'checkpoint'} : {conversationId:'chat',runId:'run'});
    });
  }
});
