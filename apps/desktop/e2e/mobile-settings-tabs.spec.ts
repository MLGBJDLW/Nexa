import { expect, test } from '@playwright/test';
import { selectControl } from './select-control';

for (const [provider, protocol, model, base] of [
  ['StepAudio Realtime','stepRealtime','stepaudio-3-realtime','https://api.stepfun.com/v1'],
  ['Grok Voice','grokVoice','grok-voice-3.0','https://api.grok.com/v1'],
]) {
  test(`phone-only voice account for ${provider} survives panel refresh and never becomes a chat key`, async ({page})=>{
    await page.setViewportSize({width:390,height:820});
    await page.goto('/e2e/fixtures/mobile-shell.html?kind=all');
    const field=page.locator('.mobile-settings-search input');
    await field.fill('duplex');
    const panel=page.getByTestId('duplex-model-setup');
    const picker=panel.getByRole('combobox',{name:'Voice provider',exact:true});
    await selectControl(picker,protocol);
    await expect(panel).toContainText(model);
    await panel.getByRole('button',{name:'Dedicated voice key'}).click();
    const secret='not-a-real-credential';
    await panel.locator('input[type=password]').fill(secret);
    await panel.getByRole('button',{name:'Add',exact:true}).click();
    await panel.getByRole('button',{name:'Test Connection',exact:true}).click();
    await expect(panel).toContainText('Connection successful');
    await panel.getByRole('button',{name:'Save',exact:true}).click();
    const local=await page.evaluate(()=>JSON.parse(localStorage.getItem('nexa.chat.duplex:local-phone')!));
    expect(local).toEqual({protocol,model,connectionId:'voice-account:'+protocol});
    await field.fill('unmatched');
    await expect(panel).toHaveCount(0);
    await field.fill('duplex');
    await expect(panel).toContainText(model);
    await panel.getByRole('button',{name:'Remove',exact:true}).click();
    await expect(panel.getByRole('button',{name:'Remove',exact:true})).toHaveCount(0);
    const audit=await page.evaluate(()=>({storage:JSON.stringify(localStorage),calls:(window as any).__MOBILE_SETTINGS__}));
    expect(JSON.stringify(audit)).not.toContain(secret);
    expect(audit.calls.find((c:any)=>c.args?.action==='saveVoiceAccount').args.input).toEqual({protocol,baseUrl:base});
    expect(audit.calls.find((c:any)=>c.args?.action==='testHandshake').args.input).toEqual(local);
    expect(audit.calls.some((c:any)=>c.command==='mobile_save_settings')).toBe(false);
  });
}

test('phone cloud dictation and read-aloud pick the Scribe and Flux routes independently', async ({page}) => {
  await page.setViewportSize({width:360,height:780});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech');
  const section=page.getByTestId('phone-speech-settings');
  await section.locator('select').first().selectOption('cloud');
  await section.getByLabel('Read-aloud service',{exact:true}).selectOption('cloud');
  const input=section.getByTestId('phone-cloud-input');
  const output=section.getByTestId('phone-cloud-output');
  await input.locator('select').selectOption('elevenlabs-scribe');
  await output.locator('select').selectOption('deepgram-flux-tts');
  await expect(input.locator('input[list$="-models"]')).toHaveValue('scribe_v3');
  await expect(input.locator('input[type=url]')).toHaveValue('https://api.elevenlabs.io/v1');
  await expect(output.locator('input[list$="-models"]')).toHaveValue('flux-sienna-en');
  await expect(output.locator('input[type=url]')).toHaveValue('https://api.deepgram.com/v2');
  await expect(output.locator('input[list$="-voices"]')).toHaveCount(0);
  await expect(output.locator('datalist[id$="-models"] option')).toHaveCount(356);
  await output.locator('input[type=password]').fill('temporary-flux-key');
  await output.locator('select').selectOption('deepgram-aura-tts');
  await expect(output.locator('input[type=password]')).toHaveValue('');
  await expect(output.locator('input[list$="-models"]')).toHaveValue('aura-2-thalia-en');
  await expect(output.locator('input[type=url]')).toHaveValue('https://api.deepgram.com/v1');
  await expect(output.locator('input[list$="-voices"]')).toHaveCount(0);
  await expect(output.locator('datalist[id$="-models"] option')).toHaveCount(104);
});

test('phone settings animate the selection, keep drafts and respect reduced motion', async ({page}) => {
  await page.setViewportSize({width: 320, height: 680});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=all');
  const tabs = page.locator('.mobile-settings-tabs');
  const sheet = page.locator('.mobile-sheet');
  const edit = page.locator('.mobile-connection-editor > summary');
  const field = page.locator('.mobile-settings-form input[type=password]');
  await edit.click();
  await field.fill('draft-key');
  await sheet.evaluate(node => { node.scrollTop = 0; });
  const movement = await tabs.evaluate(async nav => {
    const button = nav.querySelectorAll('button')[1];
    const position = () => new DOMMatrix(getComputedStyle(nav, '::before').transform).m41;
    const start = position();
    button.click();
    const frames: number[] = [];
    for (let i = 0; i < 24; ++i) {
      await new Promise(requestAnimationFrame);
      frames.push(position());
    }
    return frames.some(x => x > start && x < button.offsetWidth - 1);
  });
  expect(movement).toBe(true);
  await expect(page.getByTestId('storage-usage')).toBeVisible();
  expect(await sheet.evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
  await page.emulateMedia({reducedMotion: 'reduce'});
  await tabs.locator('button').first().click();
  await expect(field).toHaveValue('draft-key');
  expect(await tabs.evaluate(el => getComputedStyle(el, '::before').transitionDuration)).toBe('0s');
  expect(await edit.evaluate(el => getComputedStyle(el.closest('.mobile-settings-group')!).animationName)).toBe('none');
  await sheet.locator('summary').filter({ hasText: 'Interface motion' }).click();
  const mode = sheet.getByTestId('motion-mode-select');
  await mode.selectOption('full');
  await expect(page.locator('html')).toHaveAttribute('data-nexa-motion', 'full');
  await expect(field).toHaveValue('draft-key');
  await expect.poll(() => tabs.evaluate(el => getComputedStyle(el, '::before').transitionDuration)).not.toBe('0s');
  await mode.selectOption('system');
  await expect(page.locator('html')).toHaveAttribute('data-nexa-motion', 'reduce');
  expect(await sheet.evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
});
