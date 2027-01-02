import { expectDraft } from './draft-editor';
import { selectControl } from './select-control';
import { test, expect } from '@playwright/test';

for (const side of ['desktop','phone'] as const) {
  test(`${side} service accounts require separate selections to offer and accept`, async ({page}) => {
    await page.goto('/e2e/fixtures/mobile-shell.html?kind=service-'+side);
    await page.getByText('Share search and speech accounts').click();
    const send = page.getByRole('button',{name:'Offer selected accounts'});
    const accept = page.getByRole('button',{name:'Accept selected accounts'});
    await expect(send).toBeDisabled(); await expect(accept).toBeDisabled();
    await page.getByRole('checkbox',{name:/Web search · Brave/}).check();
    await send.click(); await expect(accept).toBeDisabled();
    await page.getByRole('checkbox',{name:/Read aloud · TTS/}).check();
    await accept.click();
    await expect(page.getByRole('checkbox',{name:/Read aloud · TTS/})).toHaveCount(0);
    const command=side==='phone'?'mobile_service_accounts':'remote_service_accounts_cmd';
    const peer=side==='phone'?{hostId:'paired'}:{deviceId:'paired'};
    expect(await page.evaluate(command=>(window as any).__MOBILE_SETTINGS__.filter((call:any)=>call.command===command).map((call:any)=>call.args),command))
      .toEqual([{...peer,action:'list',ids:[]},{...peer,action:'offer',ids:['search-a']},{...peer,action:'accept',ids:['offer-b']}]);
  });
}

test('open phone editors receive accepted accounts and preserve unrelated drafts', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=web&account-refresh');
  const tavily=page.getByTestId('web-search-source-tavily');
  await tavily.locator('button[aria-controls]').first().click();
  await tavily.locator('input[type=password]').fill('unsaved-tavily');
  await page.evaluate(()=>(window as any).__IMPORT_SERVICE_ACCOUNTS__());
  const brave=page.getByTestId('web-search-source-brave');
  await brave.locator('button[aria-controls]').first().click();
  await expect(brave.locator('input[type=password]')).toHaveValue('__NEXA_SAVED_KEY__');
  await page.getByTestId('web-search-settings').getByRole('button',{name:'Save',exact:true}).click();
  const saved=await page.evaluate(()=>(window as any).__MOBILE_SETTINGS__.findLast((entry:any)=>entry.args.action==='save').args.webSearch.customProviders);
  expect(saved.find((provider:any)=>provider.preset==='tavily').apiKey).toBe('unsaved-tavily');
  expect(saved.find((provider:any)=>provider.preset==='brave').baseUrl).toBe('https://new.search.example/api');
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech&account-refresh');
  const speech=page.getByTestId('phone-speech-settings');
  await speech.locator('select').first().selectOption('cloud');
  await speech.getByLabel('Read-aloud service',{exact:true}).selectOption('cloud');
  await page.getByTestId('phone-cloud-output').locator('input[type=password]').fill('unsaved-output');
  await page.evaluate(()=>(window as any).__IMPORT_SERVICE_ACCOUNTS__());
  await expect(page.getByTestId('phone-cloud-input').getByLabel('Model',{exact:true})).toHaveValue('imported-transcriber');
  await expect(page.getByTestId('phone-cloud-output').locator('input[type=password]')).toHaveValue('unsaved-output');
});

test('phone conversation actions stay compact at narrow widths', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat');
  await page.locator('.mobile-app').getByRole('button', { name: 'Conversation', exact: true }).click();
  const row = page.locator('.mobile-conversation-row').first();
  const bounds = await row.boundingBox();
  expect(bounds!.height).toBeLessThanOrEqual(56);
  const title = await row.getByRole('button', { name: 'Previous work', exact: true }).boundingBox();
  expect(title!.width).toBeGreaterThan(130);
});

test('phone web providers expose usable controls without horizontal overflow', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=web');
  const section = page.getByTestId('web-search-settings');
  // Phone settings should expose the feature instead of burying it in a
  // second desktop accordion inside the settings sheet.
  await expect(section).toBeVisible();
  const provider = page.getByTestId('web-search-source-deepseek');
  await provider.locator('button[aria-controls]').first().click();
  const enabled = provider.getByRole('combobox');
  await enabled.selectOption('enabled');
  const key = provider.locator('input[type=password]');
  await key.fill('fixture-search-key');
  expect((await key.boundingBox())!.width).toBeGreaterThan(200);
  const row = await provider.boundingBox();
  expect(row!.x + row!.width).toBeLessThanOrEqual(360);
  await section.getByRole('button', { name: 'Save', exact: true }).click();
  expect(await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.findLast((call: any) => call.args.action === 'save').args.webSearch.customProviders.find((provider: any) => provider.preset === 'deepseek'))).toMatchObject({ enabled: true, apiKey: 'fixture-search-key' });
  const accounts = page.locator('.mobile-settings-form select');
  await accounts.selectOption('two');
  await page.getByRole('button',{name:'Use DeepSeek for Search & Fetch'}).click();
  await expect(page.locator('.mobile-settings-form').getByRole('status')).toContainText('Already linked');
  expect(await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.find((call:any) => call.args.action === 'use_deepseek').args.connectionId)).toBe('two');
});

test('phone chat switches and restores the default without rewriting the shared account', async ({page}) => {
  await page.setViewportSize({width: 340,height:700});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&field-note=phone&models');
  const chip = page.locator('.mobile-model-chip');
  await expect(chip).toContainText('first');
  await chip.click();
  const model = page.getByRole('button', {name:'Model', exact:true});
  await selectControl(model, 'second');
  await page.getByRole('button',{name:'Set as Default'}).click();
  const reset = page.getByRole('button',{name:/Default Model.*second/i});
  await expect(reset).toBeDisabled();
  await selectControl(model, 'first');
  await reset.click();
  await expect(model).toHaveAttribute('data-value','second');
  await page.getByRole('dialog').getByRole('button', {name:'Close'}).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.getByRole('textbox',{name:'Message',exact:true}).click();
  await page.keyboard.insertText('Check model');
  await page.getByRole('button',{name:'Send',exact:true}).click();
  const actions = () => page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions);
  await expect.poll(async () => (await actions()).find((entry:any) => entry.method === 'chat.start')?.params)
    .toMatchObject({ connectionId:'account',modelSelection:{model:'second'} });
  expect((await actions()).filter((entry:any) => entry.method === 'mobile_connection').map((entry:any) => entry.params))
    .toEqual([{action:'select',id:'account',preference:{provider:'open_ai',baseUrl:null,selection:expect.objectContaining({model:'second'})}}]);
});

test('phone allows custom dictation and read-aloud without an Android recognition engine', async ({page}, info) => {
  await page.setViewportSize({width:360,height:780}); await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech');
  const section=page.getByTestId('phone-speech-settings');
  await section.locator('select').first().selectOption('cloud');
  const input=page.getByTestId('phone-cloud-input');
  await input.locator('input[type=password]').fill('fixture-input-key');
  await section.getByLabel('Read-aloud service',{exact:true}).selectOption('cloud');
  await page.getByTestId('phone-cloud-output').locator('input[type=password]').fill('fixture-output-key');
  await section.getByRole('button',{name:'Save',exact:true}).click();
  const saved=await page.evaluate(()=>(window as any).__MOBILE_SETTINGS__.findLast((call:any)=>call.args.action==='configure').args);
  expect(saved).toMatchObject({mode:'cloud',outputMode:'cloud',speechToText:{apiKey:'fixture-input-key'},textToSpeech:{apiKey:'fixture-output-key'}});
  await section.getByRole('button',{name:'Test microphone',exact:true}).click();
  await section.getByRole('button',{name:'Stop',exact:true}).click();
  await expect(section.getByText('你好，手机自配语音已转写',{exact:true})).toBeVisible();
  expect(await section.evaluate(node=>node.scrollWidth-node.clientWidth)).toBeLessThanOrEqual(1);
  await page.locator('.mobile-dialog').evaluate(node => { node.scrollTop = 0; });
  await page.screenshot({path:info.outputPath('phone-cloud-speech.png')});
});

test('phone cloud dictation and read-aloud reuse synced Bailian accounts', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech&synced');
  const section = page.getByTestId('phone-speech-settings');
  await section.locator('select').first().selectOption('cloud');
  await section.getByLabel('Read-aloud service', {exact:true}).selectOption('cloud');
  const input = section.getByTestId('phone-cloud-input');
  const output = section.getByTestId('phone-cloud-output');
  for (const fields of [input, output]) {
    const account = fields.getByRole('combobox', {name:'Model connection', exact:true});
    await expect(account).toHaveValue('synced-0');
    await expect(account.locator('option:checked')).toHaveText('Personal Bailian');
    await expect(fields.locator('input[type=password]')).toHaveCount(0);
  }
  const model = input.getByLabel('Model', {exact:true});
  const save = section.getByRole('button', {name:'Save', exact:true});
  await expect(model).toHaveValue('');
  await expect(input.getByText('Select a model', {exact:true})).toBeVisible();
  await expect(save).toBeDisabled();
  await expect(section.getByRole('button', {name:'Test microphone', exact:true})).toBeDisabled();
  await expect(output.getByLabel('Model', {exact:true})).not.toHaveValue('');
  await section.getByRole('button', {name:'Read aloud', exact:true}).click();
  const playback = await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.findLast((call:any) => call.args.action === 'configure').args);
  expect(playback).not.toHaveProperty('speechToText');
  expect(playback).not.toHaveProperty('mode');
  await expect(model).toHaveValue('');
  await model.fill('qwen3-asr-flash');
  await expect(input.getByText('Deprecated · 2027-03-01', {exact:true})).toBeVisible();
  await expect(save).toBeEnabled();
  await output.getByLabel('Model connection', {exact:true}).selectOption('synced-1');
  await section.getByRole('button', {name:'Save', exact:true}).click();
  const saved = await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.findLast((call:any) => call.args.action === 'configure').args);
  expect(saved).toMatchObject({speechToText:{connectionId:'synced-0',apiKey:'',apiStyle:'dashscope_asr',model:'qwen3-asr-flash',baseUrl:'https://dashscope.aliyuncs.com/compatible-mode/v1'},textToSpeech:{connectionId:'synced-1',apiKey:'',apiStyle:'dashscope_speech'}});
  await expect(output.getByLabel('Model connection', {exact:true})).toHaveValue('synced-1');
  await expect(model).toHaveValue('qwen3-asr-flash');
  await input.getByLabel('Model connection', {exact:true}).selectOption('');
  await expect(input.locator('input[type=password]')).toBeVisible();
  await expect(output.locator('input[type=password]')).toHaveCount(0);
});

test('existing speech settings retain manual keys and recognize inherited accounts', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech&synced&legacy');
  const input = page.getByTestId('phone-cloud-input');
  const output = page.getByTestId('phone-cloud-output');
  await expect(input.getByLabel('Model connection', {exact:true})).toHaveValue('');
  await expect(input.locator('input[type=password]')).toHaveValue('__NEXA_SAVED_KEY__');
  await expect(output.getByLabel('Model connection', {exact:true})).toHaveValue('synced-0');
  await expect(output.locator('input[type=password]')).toHaveCount(0);
  await expect(output.getByLabel('Model', {exact:true})).toHaveValue('private-tts');
  await expect(output.locator('input[list$="-voices"]')).toHaveValue('private-voice');
});

test('phone storage manager uses a reachable sheet and normal checkboxes',async({page})=>{
  await page.setViewportSize({width:320,height:700});await page.goto('/e2e/fixtures/mobile-shell.html?kind=storage');
  const manager=page.getByTestId('conversation-storage-manager');
  await manager.getByRole('checkbox').check();
  const checkbox=await manager.getByRole('checkbox').boundingBox(); expect(checkbox!.width).toBeLessThanOrEqual(24);
  await manager.getByRole('button',{name:'Archive',exact:true}).click();
  expect(await page.evaluate(()=>(window as any).__MOBILE_SETTINGS__.filter((call:any)=>call.action==='archive'))).toEqual([{action:'archive',ids:['chat']}]);
});

test('changing the UI language keeps an active speech test usable',async({page})=>{
  await page.setViewportSize({width:360,height:780});await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech');
  const section=page.getByTestId('phone-speech-settings');
  await section.locator('select').first().selectOption('cloud');
  await page.getByTestId('phone-cloud-input').locator('input[type=password]').fill('fixture-input-key');
  await section.getByRole('button',{name:'Test microphone',exact:true}).click();
  await expect(section.getByRole('button',{name:'Stop',exact:true})).toBeVisible();
  const cancelled=await page.evaluate(()=>(window as any).__MOBILE_SETTINGS__.filter((call:any)=>call.args?.action==='cancel').length);
  await page.getByRole('button',{name:'Switch UI language'}).click();
  await expect(section.getByRole('button',{name:'停止',exact:true})).toBeVisible();
  expect(await page.evaluate(()=>(window as any).__MOBILE_SETTINGS__.filter((call:any)=>call.args?.action==='cancel').length)).toBe(cancelled);
  await section.getByRole('button',{name:'停止',exact:true}).click();
  await expect(section.getByRole('button',{name:'保存',exact:true})).toBeEnabled();
  await expect(section.getByText('你好，手机自配语音已转写',{exact:true})).toBeVisible();
});

test('phone TTS model changes replace incompatible preset voices and retain private voices',async({page})=>{
  await page.setViewportSize({width:360,height:780});await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech');
  const section=page.getByTestId('phone-speech-settings');
  await section.getByLabel('Read-aloud service',{exact:true}).selectOption('cloud');
  const output=page.getByTestId('phone-cloud-output');
  await output.locator('select').selectOption('dashscope-cosyvoice');
  const model=output.locator('input[list$="-models"]'),voice=output.locator('input[list$="-voices"]');
  await expect(model).toHaveValue('qwen-audio-3.1-tts-flash');
  await expect(voice).toHaveValue('longanhuan_v3.1');
  await model.fill('qwen-audio-3.0-tts-plus');
  await expect(voice).toHaveValue('longanlingxin');
  await voice.fill('private-user-voice');
  await model.fill('qwen-audio-3.0-tts-flash');
  await expect(voice).toHaveValue('private-user-voice');
  await output.locator('select').selectOption('openrouter');
  await model.fill('assemblyai/assemblyai-tts-1-1');
  await output.locator('input[type=password]').fill('fixture-synthesis-key');
  await output.getByRole('button', { name: 'Refresh voices' }).click();
  await expect(output.locator('datalist[id$="-voices"] option')).toHaveCount(1);
  await expect(output.locator('datalist[id$="-voices"] option')).toHaveAttribute('value', 'aai-new-voice');
  const call = await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.find((entry: any) => entry.args?.action === 'publicVoiceCatalog'));
  expect(call.args.textToSpeech.apiKey).toBe('');
  await output.locator('input[type=url]').fill('https://private.example/v1');
  await expect(output.getByRole('button', { name: 'Refresh voices' })).toHaveCount(0);
});

test('phone keeps a withdrawn Orpheus voice visible until explicitly changed', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech');
  const section = page.getByTestId('phone-speech-settings');
  await section.getByLabel('Read-aloud service', { exact: true }).selectOption('cloud');
  const output = section.getByTestId('phone-cloud-output');
  await output.locator('select').selectOption('openrouter');
  await output.locator('input[list$="-models"]').fill('canopylabs/orpheus-3b-0.1-ft');
  await output.locator('input[type=password]').fill('fixture-speech-key');
  const voice = output.locator('input[list$="-voices"]');
  await voice.fill('zoe');
  await expect(voice).toHaveValue('zoe');
  await expect(output.getByText(/Voice zoe is no longer available/)).toBeVisible();
  const save = section.getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeDisabled();
  await expect(section.getByRole('button', { name: 'Read aloud', exact: true })).toBeDisabled();
  await section.locator('select').first().selectOption('cloud');
  await section.getByTestId('phone-cloud-input').locator('input[type=password]').fill('fixture-input-key');
  await section.getByRole('button', { name: 'Test microphone', exact: true }).click();
  await section.getByRole('button', { name: 'Stop', exact: true }).click();
  const micConfig = await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.findLast((call: any) => call.args.action === 'configure').args);
  expect(micConfig).not.toHaveProperty('textToSpeech');
  expect(micConfig).not.toHaveProperty('outputMode');
  await expect(voice).toHaveValue('zoe');
  await output.locator('input[type=url]').fill('https://private.example/v1');
  await expect(voice).toHaveValue('zoe');
  await expect(save).toBeEnabled();
  await output.locator('input[type=url]').fill('https://openrouter.ai/api/v1');
  await expect(save).toBeDisabled();
  await voice.fill('tara');
  await expect(save).toBeEnabled();
  await expect(output.getByText(/Voice zoe is no longer available/)).toHaveCount(0);
});

test('phone excludes a retired official ASR snapshot while retaining private deployments', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=speech');
  const section = page.getByTestId('phone-speech-settings');
  await section.locator('select').first().selectOption('cloud');
  const input = section.getByTestId('phone-cloud-input');
  await input.locator('select').selectOption('alibaba-qwen-asr');
  const retired = 'qwen3-asr-flash-2026-02-10';
  const option = input.locator(`datalist option[value="${retired}"]`);
  await expect(option).toHaveCount(0);
  const model = input.locator('input[list$="-models"]');
  await model.fill(retired);
  await expect(input.getByText(/has been retired on this provider/)).toBeVisible();
  const save = section.getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeDisabled();
  await expect(section.getByRole('button', { name: 'Test microphone', exact: true })).toBeDisabled();
  await section.getByRole('button', { name: 'Read aloud', exact: true }).click();
  const playback = await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.findLast((call: any) => call.args.action === 'configure').args);
  expect(playback).not.toHaveProperty('speechToText');
  expect(playback).not.toHaveProperty('mode');
  await expect(model).toHaveValue(retired);
  await input.locator('input[type=url]').fill('https://private.example/compatible-mode/v1');
  await expect(model).toHaveValue(retired);
  await expect(option).toHaveCount(1);
  await expect(save).toBeEnabled();
  await input.locator('input[type=url]').fill('https://workspace.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1');
  await expect(save).toBeDisabled();
  await model.fill('qwen3-asr-flash');
  await expect(save).toBeEnabled();
});

test('left swipe offers archive without dismissing the history drawer',async({page})=>{
  await page.setViewportSize({width:360,height:780});await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&failed-chat');
  await expect(page.getByRole('alert')).toContainText('Previous question failed');
  await page.locator('.mobile-app').getByRole('button',{name:'Conversation',exact:true}).click();
  const row=page.locator('.mobile-conversation-row').first();await row.hover();const box=(await row.boundingBox())!;
  await page.mouse.move(box.x+135,box.y+24);await page.mouse.down();await page.mouse.move(box.x+85,box.y+24,{steps:4});
  const reveal=row.getByRole('button', {name: 'Archive: Previous work'});
  await expect(row.locator('svg.lucide-archive')).toHaveCount(1);
  const initial=await reveal.evaluate(node=>({width:node.getBoundingClientRect().width,color:getComputedStyle(node).backgroundColor,scale:getComputedStyle(node.querySelector('svg')!).transform}));
  await page.mouse.move(box.x+24,box.y+24,{steps:6});
  const full=await reveal.evaluate(node=>({width:node.getBoundingClientRect().width,color:getComputedStyle(node).backgroundColor,scale:getComputedStyle(node.querySelector('svg')!).transform}));
  expect(full.width).toBeGreaterThan(initial.width);expect(full.color).not.toBe(initial.color);expect(full.scale).not.toBe(initial.scale);
  await page.mouse.up();
  await expect(page.getByRole('dialog',{name:'Archive',exact:true})).toBeVisible();
  await expect(page.getByRole('dialog',{name:'Archive',exact:true}).getByRole('alert')).toHaveCount(0);
  await expect.poll(async () => (await reveal.boundingBox())!.width).toBeCloseTo(box.width, 0);
  // Capture rendered frames so an instant unmount cannot pass as a transition.
  const collapse = row.evaluate(element => new Promise<boolean>(resolve => {
    const wrapper = element.closest('.mobile-swipe-row')!;
    const start = wrapper.getBoundingClientRect().height;
    let shrank = false;
    const frame = () => {
      if (!wrapper.isConnected) { resolve(shrank); return; }
      const height = wrapper.getBoundingClientRect().height;
      if (height > 0 && height < start - 1) shrank = true;
      requestAnimationFrame(frame);
    };
    frame();
  }));
  await page.getByRole('dialog',{name:'Archive',exact:true}).getByRole('button',{name:'Archive',exact:true}).click();
  await expect(page.getByRole('dialog',{name:'Conversation',exact:true})).toBeVisible();
  await expect(page.getByRole('button',{name:'Archive: Previous work',exact:true})).toHaveCount(0);
  expect(await collapse).toBe(true);
  await page.keyboard.press('Escape');
  await expect(page.getByText('Previous question failed')).toHaveCount(0);
});


test('phone control settings name the active computer and allow revocation after permissions change', async ({page}) => {
  await page.setViewportSize({width:320,height:640});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=all&control');
  const settings = page.getByTestId('mobile-computer-use');
  await expect(settings.getByText('Execution target · Desk')).toBeInViewport();
  const old = settings.getByRole('checkbox',{name:/Desk/});
  await expect(old).toBeChecked();
  await expect(settings.getByRole('checkbox',{name:/Studio/})).toBeDisabled();
  await old.click();
  await expect(old).not.toBeChecked();
  await expect(old).toBeDisabled();
  await settings.getByRole('button',{name:/Task permissions/}).click();
  await expect(page.getByRole('button',{name:'Phone control access',exact:true})).toBeInViewport();
  const calls = await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.filter((item:any) =>
    ['mobile_permission','mobile_phone_control','mobile_overlay','mobile_set_computer_use_mode'].includes(item.command)));
  expect(calls).toEqual([{command:'mobile_phone_control',args:{hostId:'0',enabled:false}}]);
});

test('phone settings search reveals matching sections and keeps other groups collapsed',async({page},info)=>{
  await page.setViewportSize({width:360,height:780});await page.goto('/e2e/fixtures/mobile-shell.html?kind=all');
  const search=page.getByRole('searchbox',{name:'Search settings'});
  await expect(search).toBeVisible();
  await expect(page.getByText('/phone/data', {exact:true})).toHaveCount(0);
  await page.getByRole('button', {name:'Data & Privacy', exact:true}).click();
  await expect(page.getByText('/phone/data', {exact:true})).toBeVisible();
  await expect(page.getByText('/phone/cache', {exact:true})).toBeVisible();
  await page.locator('.mobile-settings-tabs button').first().click();
  await expect(page.locator('.mobile-settings-group[open]:visible')).toHaveCount(1);
  const connections = page.locator('.mobile-settings-group > summary').filter({hasText:'Model connections'});
  await expect(page.getByRole('button', {name:'Test Connection', exact:true})).toBeVisible();
  await expect(page.getByRole('button', {name:'Provider', exact:true})).not.toBeVisible();
  await page.locator('.mobile-connection-editor > summary').click();
  await expect(page.getByRole('button', {name:'Provider', exact:true})).toHaveText('legacy_protocol');
  await connections.click();
  await expect(page.getByRole('button', {name:'Test Connection', exact:true})).not.toBeVisible();
  await expect(page.getByTestId('phone-speech-settings')).not.toBeVisible();
  await search.fill('computer use');
  const modes = page.getByTestId('computer-use-modes');
  await expect(modes.getByRole('radio', {name:'Standard'})).toBeChecked();
  await expect(modes).toContainText('tokens');
  await page.screenshot({path:info.outputPath('phone-computer-use.png')});
  await expect(modes).toContainText('Controls the selected device');
  await expect(modes.getByRole('radio', {name:'Nexa Mode'}))
    .toHaveAccessibleDescription(/submit forms without asking at each step.*Stop to interrupt/);
  const phoneScope = page.getByTestId('mobile-computer-use').getByText('This setting applies to tasks run on this phone.', { exact: false });
  await expect(phoneScope).toBeVisible();
  await expect(phoneScope).toContainText('Paired tasks use the computer’s setting.');
  await modes.getByText('Nexa Mode', {exact:true}).click();
  await expect(modes.getByRole('radio', {name:'Nexa Mode',exact:true})).toBeChecked();
  await expect.poll(() => page.evaluate(() => (window as any).__MOBILE_SETTINGS__
    .filter((item: any) => item.command === 'mobile_set_computer_use_mode'))).toEqual([
      {command:'mobile_set_computer_use_mode',args:{mode:'fast'}},
    ]);
  expect(await modes.evaluate(node => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
  await search.fill('voice');
  await expect(page.getByTestId('phone-speech-settings')).toBeVisible();
  const duplex = page.getByTestId('duplex-model-setup');
  await expect(duplex).toBeVisible();
  await expect(page.locator('.mobile-settings-group:visible')).toHaveCount(2);
  await selectControl(duplex.getByRole('combobox', {name:'Live model', exact:true}), 'gemini-4-live');
  await duplex.getByRole('button', {name:'Save', exact:true}).click();
  await expect(duplex.getByRole('status')).toHaveText('Voice settings saved');
  await search.fill('unmatched-fixture');await expect(page.getByText('No matching settings.')).toBeVisible();
  await search.fill('');
  const duplexGroup = page.locator('.mobile-settings-group > summary').filter({hasText:'Duplex voice models'});
  await expect(duplex).toHaveCount(0);
  await duplexGroup.click();
  await expect(duplex.getByRole('combobox', {name:'Live model', exact:true})).toContainText('gemini-4-live');
  await duplexGroup.click();
  await page.locator('.mobile-settings-group > summary').filter({hasText:/^Voice$/}).click();
  await expect(page.getByTestId('phone-speech-settings')).toBeVisible();
  expect(await page.locator('.mobile-dialog').evaluate(node=>node.scrollWidth-node.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({path:info.outputPath('mobile-settings-search.png')});
  await page.setViewportSize({width:360,height:460});
  const sheet = page.locator('.mobile-sheet');
  const reopen = page.getByRole('button', {name:'Search settings'});
  await sheet.evaluate(node => { node.scrollTop = 0; });
  await expect(reopen).toHaveAttribute('aria-expanded','true');
  await sheet.hover();
  await page.mouse.wheel(0, 220);
  await expect(reopen).toHaveAttribute('aria-expanded','false');
  await reopen.click();
  await expect(search).toBeFocused();
  // Browser/IME scroll adjustment after focus must not fold the field again.
  await sheet.evaluate(async node => {
    node.scrollTop += 52;
    await new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => done())));
  });
  await expect(search).toBeFocused();
  await search.fill('LLM');
  await expect(page.locator('form.mobile-settings-form')).toBeVisible();
});

test('phone links the selected speech routes to the newly saved account and retries without creating it again', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=all&link=1');
  await page.locator('.mobile-add-connection').click();
  await page.getByRole('button', {name:'Provider', exact:true}).click();
  await page.locator('[role="option"][data-value="alibaba-model-studio"]').click();
  await page.locator('form input[type=password]').fill('fixture-account-key');
  await page.locator('form.mobile-settings-form').getByRole('button', {name:'Save', exact:true}).click();
  const alternatives = page.getByRole('checkbox', {name:/Speech to Text/});
  await expect(alternatives).toHaveCount(2);
  await expect(alternatives.first()).toHaveAccessibleName(/Replaces prior-model/);
  await page.getByRole('button', {name:'Select All', exact:true}).click();
  await alternatives.nth(1).check();
  await expect(alternatives.first()).not.toBeChecked();
  const apply = page.getByRole('button', {name:'Link selected'});
  await apply.click();
  await expect(page.getByRole('alert')).toContainText('speech_busy');
  await apply.click();
  await expect(apply).toHaveCount(0);
  const calls = await page.evaluate(() => (window as any).__MOBILE_SETTINGS__);
  expect(calls.filter((call: any) => call.command === 'mobile_save_settings')).toHaveLength(1);
  expect(calls.findLast((call: any) => call.args?.action === 'configure').args).toMatchObject({
    mode:'cloud', outputMode:'cloud', speechToText:{connectionId:'new-account',apiStyle:'dashscope_audio_asr',apiKey:''},
    textToSpeech:{connectionId:'new-account',apiKey:''},
  });
});

test('phone settings save a self-hosted model window and show its seamless compaction threshold', async ({page}) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=all&self-hosted');
  await page.locator('.mobile-connection-editor > summary').click();
  await page.getByRole('button', { name: 'Context & compaction' }).click();
  const panel = page.getByTestId('context-policy-panel');
  await expect(panel.getByRole('button', { name: 'Balanced · 80%' })).toBeVisible();
  await expect(panel.getByTestId('context-policy-threshold')).toHaveAttribute('max', '80');
  await panel.getByRole('button', { name: 'Custom', exact: true }).click();
  await panel.getByTestId('context-policy-capacity').fill('4096');
  await panel.getByTestId('context-policy-effort').fill('false');
  await panel.getByTestId('context-policy-save').click();
  await expect(panel.getByRole('status')).toHaveText('Saved. Ready for the next turn.');
  expect(await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.findLast(
    (call: any) => call.args?.action === 'modelContextPolicy').args.input)).toMatchObject({
    connectionId: 'local', model: 'team/assistant', policy: { contextWindow: 4096, manualReasoningEffort: 'false' },
  });
});

test('phone model defaults skip gated models and preserve saved selections', async ({page}) => {
  await page.setViewportSize({width:360,height:780});
  await page.emulateMedia({colorScheme:'light'});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=all&gated=1');
  await selectControl(page.getByRole('button',{name:'Default Model',exact:true}),'claude-fable-5-2');
  expect(await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.find((call:any) => call.args.action === 'select').args.preference.selection.model)).toBe('claude-fable-5-2');
  await page.locator('.mobile-connection-editor > summary').click();
  const model = page.getByRole('button', {name:'Model connection', exact:true});
  await expect(model).toHaveAttribute('data-value','claude-mythos-5-2');
  await page.locator('.mobile-add-connection').click();
  await expect(model).toHaveAttribute('data-value','gpt-6.2-sol');
  await model.click();
  await expect(page.locator('[cmdk-item][role="option"]').nth(1)).toHaveAttribute('data-value','gpt-6.3-astra');
  await page.keyboard.press('Escape');
  await expect(page.locator('.nexa-combobox-content')).toHaveCount(0);
  await page.getByRole('button', {name:'Provider', exact:true}).click();
  const gateway = page.locator('[role="option"][data-value="vercel-ai-gateway"] [title="Vercel AI Gateway"] span');
  await expect(gateway).toHaveCSS('mask-image', /provider-icons\/vercel\.svg/);
  const ink = await gateway.evaluate(node => getComputedStyle(node).backgroundColor);
  await page.emulateMedia({colorScheme:'dark'});
  await expect.poll(() => gateway.evaluate(node => getComputedStyle(node).backgroundColor)).not.toBe(ink);
  const providerSearch = page.getByRole('combobox', {name:/^Provider · /});
  await providerSearch.fill('custom');
  await providerSearch.press('ControlOrMeta+a');
  await providerSearch.pressSequentially('ollama');
  const ollama = page.locator('[role="option"][data-value="ollama"]');
  await expect(ollama).toHaveAttribute('aria-selected','true');
  await expect(ollama).toBeInViewport({ratio:0.95});
  await expect(providerSearch).toHaveAttribute('aria-activedescendant', (await ollama.getAttribute('id'))!);
  await providerSearch.fill('openrouter');
  await providerSearch.press('Enter');
  await expect(page.getByRole('button', {name:'Provider', exact:true})).toHaveAttribute('data-value','openrouter');
  await expect(page.locator('.nexa-combobox-content')).toHaveCount(0);
  await model.click();
  await page.locator('.nexa-combobox-content[data-state="open"] [cmdk-input]').fill('Solar Pro 4 Contributor');
  const disclosure = page.getByRole('option').getByText(/^Data sharing: Solar Pro 4 Contributor/);
  await expect(disclosure).toHaveCSS('white-space', 'normal');
  await page.keyboard.press('Escape');
  await expect(page.locator('.nexa-combobox-content')).toHaveCount(0);
  await page.getByRole('button', {name:'Provider', exact:true}).click();
  await page.locator('[role="option"][data-value="qwen-token-plan-cn"]').click();
  // This subscription requires an explicit model choice for the account.
  await expect(model).toHaveAttribute('data-value','');
  const save = page.locator('form.mobile-settings-form').getByRole('button', {name:'Save', exact:true});
  await expect(save).toBeDisabled();
  await page.getByRole('button', {name:'Use custom model ID', exact:true}).click();
  const customId = page.getByRole('textbox', {name:'Model connection', exact:true});
  await customId.fill('qwen3.8-max-preview');
  await expect(page.getByRole('status').filter({hasText:'qwen3.8-max-preview'})).toContainText('retired');
  await expect(save).toBeDisabled();
  await customId.fill('tenant-only-model');
  await expect(save).toBeEnabled();
  await page.getByRole('button', {name:'Choose from preset models', exact:true}).click();
  await expect(save).toBeDisabled();
  expect(await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.some((call: any) => call.command === 'mobile_save_settings'))).toBe(false);
  await page.getByRole('button', {name:'Provider', exact:true}).click();
  await page.getByRole('option', {name:/^Anthropic/}).click();
  await expect(page.locator('.nexa-combobox-content')).toHaveCount(0);
  await expect(model).toHaveAttribute('data-value','claude-opus-5-5');
  await model.click();
  await page.locator('.nexa-combobox-content[data-state="open"] [cmdk-input]').fill('Fable 5.2');
  await page.getByRole('option').filter({hasText:'claude-fable-5-2'}).click();
  await page.locator('form.mobile-settings-form').getByRole('button', {name:'Save', exact:true}).click();
  expect(await page.evaluate(() => (window as any).__MOBILE_SETTINGS__.findLast((call: any) => call.command === 'mobile_save_settings').args.settings.model)).toBe('claude-fable-5-2');
  await page.getByRole('combobox', {name:'Model connections', exact:true}).selectOption('imported');
  await expect(model).toHaveAttribute('data-value','claude-mythos-5-2');
});

test('touch swipes restore archived rows to the right and confirm deletion to the left',async({page})=>{
  await page.setViewportSize({width:360,height:780});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat');
  await expect(page.locator('.mobile-app')).toBeVisible();
  await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.seedArchives());
  await page.getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByRole('button',{name:'Archived conversations',exact:true}).click();
  const touch = await page.context().newCDPSession(page);
  const swipe = async (id: string, dx: number) => {
    const row = page.locator(`[data-conversation-id="${id}"]`).last();
    const box = (await row.boundingBox())!;
    const x = box.x + box.width / 2, y = box.y + box.height / 2;
    await touch.send('Input.dispatchTouchEvent', {type:'touchStart',touchPoints:[{x,y}]});
    for (let step=1;step<=8;step++) await touch.send('Input.dispatchTouchEvent', {type:'touchMove',touchPoints:[{x:x+dx*step/8,y}]});
    await touch.send('Input.dispatchTouchEvent', {type:'touchEnd',touchPoints:[]});
  };
  await swipe('a',95);
  await expect(page.getByRole('button',{name:'Archived a',exact:true})).toBeVisible();
  await swipe('b',-95);
  const confirm=page.getByRole('dialog',{name:'Delete',exact:true});
  await expect(confirm).toBeVisible();
  await confirm.getByRole('button',{name:'Delete',exact:true}).click();
  await expect(page.getByRole('button',{name:'Unarchive: Archived b'})).toHaveCount(0);
});

test('delete all archived chats includes unloaded pages and preserves active chats',async({page})=>{
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat');
  await expect(page.locator('.mobile-app')).toBeVisible();
  await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.seedArchives());
  await page.locator('.mobile-app').getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByText('Archived conversations',{exact:true}).click();
  await expect(page.getByRole('button',{name:'Unarchive: Archived a',exact:true})).toBeVisible();
  await expect(page.getByRole('button',{name:'Unarchive: Archived e',exact:true})).toHaveCount(0);
  await page.getByRole('button',{name:'Delete All',exact:true}).click();
  const confirm=page.getByRole('dialog',{name:'Delete All',exact:true});
  await expect(confirm.getByText(/all 5 conversations/)).toBeVisible();
  await page.evaluate(()=>{const app=(window as any).__MOBILE_CONTINUITY__;app.restoreArchived('c');app.removeArchived('d');});
  await confirm.getByRole('button',{name:'Delete All',exact:true}).click();
  await expect(confirm).not.toBeVisible();
  await expect(page.getByRole('button',{name:'Previous work',exact:true})).toBeVisible();
  await expect(page.getByRole('button',{name:'Archived c',exact:true})).toBeVisible();
  expect(await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.actions.filter((action:any)=>action.method==='chat.deleteArchived').map((action:any)=>action.params.conversationId))).toEqual(['a','b','c','d','e']);
});


test('the first phone tap accepts input, long press keeps editing and the microphone owns dictation',async({page})=>{
  await page.setViewportSize({width:320,height:740});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer=1');
  const input=page.getByRole('textbox',{name:'Message',exact:true});
  const plan=page.getByRole('button',{name:'Plan',exact:true});
  const mic=page.getByRole('button',{name:'Voice input',exact:true});
  await expect(plan).toHaveAttribute('aria-pressed','false');
  await plan.focus(); await page.keyboard.press('Space'); await expect(plan).toHaveAttribute('aria-pressed','true');
  await page.emulateMedia({reducedMotion:'reduce'});
  expect(await plan.locator('svg').evaluate(node=>getComputedStyle(node).transform)).toBe('none');
  for (const width of [320,360]) {
    await page.setViewportSize({width,height:740});
    for (const control of [plan,mic,page.getByRole('button',{name:'Send',exact:true})]) {
      const bounds=(await control.boundingBox())!; expect(bounds.x).toBeGreaterThanOrEqual(0); expect(bounds.x+bounds.width).toBeLessThanOrEqual(width);
    }
  }
  const plus=page.locator('.native-composer-actions').getByRole('button',{name:'Attach files',exact:true});await plus.click();
  await expect(page.getByRole('combobox',{name:'Execution mode'})).toHaveCount(0); await plus.first().click();
  const driver=await page.context().newCDPSession(page);
  const touchStart=async()=>{
    const box=(await input.boundingBox())!;
    // Press blank editing space; pressing directly on a word retains the native selection menu.
    await driver.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x:box.x+box.width-15,y:box.y+14}]});
  };
  const release=(type:'touchEnd'|'touchCancel')=>driver.send('Input.dispatchTouchEvent',{type,touchPoints:[]});
  const count=(method:string)=>page.evaluate(method=>(window as any).__MOBILE_CONTINUITY__.actions.filter((a:any)=>a.method===method).length,method);
  await touchStart();await release('touchEnd');expect(await count('speech.listen')).toBe(0);
  await expect(input).toBeFocused();
  await driver.send('Input.insertText', {text:'draft'});
  await expectDraft(input, 'draft');
  await touchStart(); await page.waitForTimeout(650); await release('touchEnd');
  expect(await count('speech.listen')).toBe(0);
  expect(await input.evaluate(el => el.dispatchEvent(new MouseEvent('contextmenu', {bubbles:true,cancelable:true})))).toBe(true);
  await page.emulateMedia({reducedMotion:'no-preference'});
  await mic.click();await expect.poll(()=>count('speech.listen')).toBe(1);
  const waveform = page.getByTestId('microphone-waveform');
  await expect(waveform).toBeVisible();
  await page.evaluate(() => (window as any).__PHONE_SPEECH_SAMPLE__({level:.82, text:'Hello'}));
  await expectDraft(input, 'draft Hello');
  await expect(waveform.locator('span').last()).toHaveAttribute('style', /scaleY\(0\.82/);
  await page.evaluate(() => (window as any).__PHONE_SPEECH_SAMPLE__({level:0}));
  await expect(waveform.locator('span').last()).toHaveAttribute('style', /scaleY\(0\.06/);
  await page.getByRole('button',{name:'Stop',exact:true}).click();
  await expectDraft(input, 'draft Hello from dictation');
  await page.getByRole('button',{name:'Send',exact:true}).click();
  const started=await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.actions.find((a:any)=>a.method==='chat.start'));
  expect(started.params.executionMode).toBe('plan');
});


test('phone task navigation isolates drafts and meeting notes and prompt upgrades require an explicit choice', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer=1');
  const input = page.getByRole('textbox',{name:'Message',exact:true});
  await input.fill('Compare both options');
  await page.getByRole('button',{name:/Improve prompt/}).click();
  await expectDraft(input, 'Compare both options');
  await page.getByRole('button',{name:'Use this prompt'}).click();
  await expectDraft(input, 'Compare the supplied options against the stated requirements.');
  await page.getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByRole('button',{name:'Task Center'}).click();
  await page.getByRole('button',{name:/Previous task/}).click();
  await expectDraft(input, '');
  await input.fill('/sum');
  await page.getByRole('button',{name:'summarize',exact:true}).click();
  await expectDraft(input, '/summarize ');
  await input.fill('');
  await page.getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByRole('button',{name:'Meeting notes'}).click();
  const meeting = page.getByRole('dialog',{name:'Meeting notes'});
  await meeting.getByRole('button',{name:'Voice input'}).click();
  await meeting.getByRole('button',{name:'Stop',exact:true}).click();
  await meeting.getByRole('textbox', { name: 'Summary instructions' }).fill('List decisions by owner.');
  await expect(meeting.getByRole('textbox', { name: 'Live record' })).toHaveValue('Hello from dictation');
  await meeting.getByRole('button', {name: 'Close', exact: true}).click();
  await expect(meeting).not.toBeVisible();
  await page.reload();
  await page.getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByRole('button',{name:'Meeting notes'}).click();
  await expect(meeting.getByRole('textbox', { name: 'Live record' })).toHaveValue('Hello from dictation');
  await meeting.getByRole('button',{name:'Create summary'}).click();
  await expectDraft(input, /List decisions by owner\.[\s\S]*Hello from dictation/);
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions.filter((item:any)=>item.method==='chat.start').length)).toBe(0);
});

test('phone schedules are created in the selected chat and changes carry its revision', async ({page}) => {
  await page.setViewportSize({width:360,height:780});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat');
  await page.getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByRole('button',{name:'Scheduled tasks',exact:true}).click();
  const sheet=page.getByRole('dialog',{name:'Scheduled tasks',exact:true});
  await sheet.getByRole('button',{name:'Create automation'}).click();
  await sheet.getByLabel('Name',{exact:true}).fill('Morning check');
  await sheet.getByLabel('Prompt',{exact:true}).fill('Summarize the overnight changes.');
  await sheet.getByLabel('Timezone (IANA)',{exact:true}).fill('Asia/Shanghai');
  await sheet.getByRole('button',{name:'Save automation'}).click();
  await expect(sheet.getByText('Morning check',{exact:true})).toBeVisible();
  await sheet.getByRole('button',{name:/pause/i}).click();
  await expect(sheet.getByText('Paused',{exact:true})).toBeVisible();
  const calls=await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.actions.filter((x:any)=>x.method==='chat.schedules'));
  const created=calls.find((x:any)=>x.params.input.action==='create').params;
  expect(created.conversationId).toBeTruthy();
  expect(calls.find((x:any)=>x.params.input.action==='pause').params).toEqual({conversationId:created.conversationId,input:{action:'pause',id:'job',expectedRevision:1}});
});
