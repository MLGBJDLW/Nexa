import { test, expect } from '@playwright/test';

test.use({
  hasTouch: true,
  launchOptions: { args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'] },
  viewport: { width: 360, height: 760 },
});
for (const target of ['phone', 'computer']) {
  test(
    'Nexa Mode on ' + target + ' isolates control, accepts voice corrections and stops exact runs',
    async ({ page }, info) => {
      await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=' + target);
      const open = page.getByTestId('mobile-fast-open');
      await expect(open).toBeVisible({ timeout: 90000 });
      await expect(page.locator('.mobile-model-chip')).toContainText('text');
      await open.tap();
      const panel = page.getByTestId('mobile-fast-panel');
      await expect(panel).toBeVisible();
      await expect(panel).toContainText(target === 'phone' ? 'This phone' : 'Office PC');
      const log = () => page.evaluate(() => (window as any).phoneDuplex.actions);
      const recording = () => page.evaluate(() => (window as any).phoneDuplex.listening());
      const say = (text: string) => page.evaluate((text) => (window as any).phoneDuplex.say(text), text);
      const state = (value: string) =>
        page.evaluate((value) => (window as any).phoneDuplex.changeFast(value), value);
      const launches = async () =>
        (await log()).filter((item: any) => ['chat.fastStart', 'chat.start'].includes(item.method));
      expect(await recording()).toBe(false);
      for (const width of [320, 390]) {
        await page.setViewportSize({ width, height: 720 });
        expect(await panel.evaluate((n) => n.scrollWidth <= n.clientWidth + 1)).toBe(true);
      }
      await panel.getByRole('textbox').fill('Open the test app');
      await panel.getByRole('button', { name: 'Send', exact: true }).tap();
      await expect.poll(launches).toHaveLength(1);
      await expect(panel.locator('.mf-reply-pending')).toBeVisible();
      await expect(panel.locator('.mf-activity')).toHaveCount(0);
      await expect(panel).not.toContainText('Checking the result');
      const first = (await launches())[0];
      expect(first.method).toBe(target === 'phone' ? 'chat.start' : 'chat.fastStart');
      expect(first.input.conversationId).toBe('control');
      if (target === 'phone') expect(first.input.options).toMatchObject({ fastMode: true, spoken: false, executionMode:'normal' });
      else {
        expect(first.input).not.toHaveProperty('toolApprovalMode');
        expect(first.input.readOnly).toBe(false);
      }
      await panel.locator('button.mf-mic').tap();
      await expect.poll(recording).toBe(true);
      await expect(panel.locator('.mf-activity strong')).toHaveText('Listening');
      await page.evaluate(() => (window as any).phoneDuplex.partial('Delete'));
      await expect(panel.locator('.mf-partial')).toHaveText('Delete');
      await page.evaluate(() => (window as any).phoneDuplex.noMatch());
      await expect.poll(recording).toBe(true);
      await say('叮叮当当！');
      await expect.poll(recording).toBe(true);
      await page.evaluate(() => (window as any).phoneDuplex.say('Delete it', 0.04));
      await expect.poll(recording).toBe(true);
      await expect(panel.getByRole('alert')).toHaveCount(0);
      expect((await log()).filter((item: any) => item.method === 'chat.stop')).toEqual([]);
      expect(await launches()).toHaveLength(1);
      await say('Write Thursday in the draft');
      await expect.poll(launches).toHaveLength(2);
      expect((await log()).filter((item: any) => item.method === 'chat.stop')).toEqual([
        { method: 'chat.stop', input: { conversationId: 'control', runId: 'control-1' } },
      ]);
      await expect.poll(recording).toBe(true);
      await state('waiting_approval');
      await expect(panel).toContainText('Review one click');
      await expect.poll(recording).toBe(false);
      await panel.getByRole('button', { name: /Allow once/i }).tap();
      await expect.poll(log).toContainEqual(
        expect.objectContaining({
          input: expect.objectContaining({ decision: 'allow_once', requestId: 'approval-one' }),
        }),
      );
      await state('completed');
      await expect(panel).toContainText('The fixture is ready.');
      await panel.locator('.mf-answer button').tap();
      await expect
        .poll(() => page.evaluate(() => (window as any).phoneDuplex.spoken))
        .toEqual(['The fixture is ready.']);
      await page.screenshot({ path: info.outputPath('fast-' + target + '.png') });
      await panel.locator('.mf-mic').tap();
      await expect.poll(recording).toBe(true);
      await say('Next field');
      await expect.poll(launches).toHaveLength(3);
      await expect.poll(recording).toBe(true);
      await page.evaluate(() => (window as any).phoneDuplex.say('停', 0.1));
      await expect.poll(recording).toBe(false);
      await expect
        .poll(log)
        .toContainEqual({ method: 'chat.stop', input: { conversationId: 'control', runId: 'control-3' } });
      expect(await launches()).toHaveLength(3);
      await page.keyboard.press('Escape');
      await expect(panel).toHaveCount(0);
      expect(
        await page.evaluate(
          (value) =>
            localStorage.getItem('nexa.remote.chat.' + (value === 'phone' ? 'local-phone' : 'desktop')),
          target,
        ),
      ).toBe('chat');
    },
  );
}
test('Nexa Mode survives the Android permission sheet without opening audio in the background', async ({
  page,
}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone&permission-sheet&no-notifications');
  await page.getByTestId('mobile-fast-open').tap({ timeout: 90000 });
  const bar = page.getByTestId('mobile-fast-panel');
  await expect(bar.getByRole('button', { name: /Task notifications/ })).toBeVisible();
  const listen = () => page.evaluate(() => (window as any).phoneDuplex.listening());
  const hide = async (hidden: boolean) =>
    page.evaluate((hidden) => {
      Object.defineProperty(document, 'hidden', { get: () => hidden, configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    }, hidden);
  const answer = (granted: boolean) =>
    page.evaluate((ok) => (window as any).phoneDuplex.answerPermission(ok), granted);
  const ask = async () => {
    await bar.locator('.mf-mic').tap();
    await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.permissionPending())).toBe(true);
    await hide(true);
    expect(await listen()).toBe(false);
  };
  await ask();
  await answer(false);
  await hide(false);
  await expect(bar.getByRole('alert')).toContainText(/microphone/i);
  expect(await listen()).toBe(false);
  await ask();
  await answer(true);
  expect(await listen()).toBe(false);
  await hide(false);
  await expect.poll(listen).toBe(true);
  await hide(true);
  await expect.poll(listen).toBe(false);
  await hide(false);
  await ask();
  await hide(false);
  await bar.locator('.mf-stop').tap();
  await answer(true);
  await expect(bar.locator('.mf-mic')).toHaveAttribute('aria-pressed', 'false');
  expect(await listen()).toBe(false);
});

test('Nexa Mode shows the exact local package and keeps the full approval inspectable', async ({ page }) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone&phone-launch');
  await page.getByTestId('mobile-fast-open').tap({ timeout: 90000 });
  const bar = page.getByTestId('mobile-fast-panel');
  await bar.getByRole('textbox').fill('Open the test timer');
  await bar.locator('.mf-send').tap();
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).phoneDuplex.actions.filter((v: any) => v.method === 'chat.start').length,
      ),
    )
    .toBe(1);
  await page.evaluate(() => (window as any).phoneDuplex.changeFast('waiting_approval'));
  const review = bar.locator('.mf-approval');
  await expect(review.locator('h3')).toHaveText('Open this app on this phone?');
  await expect(review.locator('.mf-package')).toHaveText('org.example.timer');
  await review.locator('summary').tap();
  await expect(review.locator('pre')).toContainText('"action":"open_app"');
  await review.getByRole('button', { name: 'Deny', exact: true }).tap();
  await expect
    .poll(() =>
      page.evaluate(() => (window as any).phoneDuplex.actions.some((a: any) => a.input?.decision === 'deny')),
    )
    .toBe(true);
});

test('opted-in Android dictation keeps one call across apps and one microphone after read-aloud', async ({page})=>{
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  const open=page.getByTestId('mobile-fast-open');
  await open.tap({timeout:90000});
  const panel=page.getByTestId('mobile-fast-panel');
  const background=panel.getByRole('checkbox',{name:/voice active in the background/i});
  const listening=()=>page.evaluate(()=>(window as any).phoneDuplex.listening());
  const log=()=>page.evaluate(()=>(window as any).phoneDuplex.voiceLog as Array<{id:string;action:string}>);
  await expect(background).not.toBeChecked();
  await background.check();
  await panel.getByRole('checkbox',{name:'Read replies automatically'}).check();
  expect(await log()).toEqual([]);
  await panel.locator('.mf-mic').tap();
  await expect.poll(listening).toBe(true);
  const first=(await log())[0];
  expect(first.action).toBe('start');
  expect(first).not.toHaveProperty('hostId',expect.any(String));
  await page.evaluate(()=>{
    const app=(window as any).phoneDuplex;
    app.setHidden(true);
    app.noMatch();
  });
  await expect.poll(listening).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.say('Check the timer'));
  await expect(panel.locator('.mf-request')).toHaveText('Check the timer');
  await expect.poll(listening).toBe(true);
  await page.evaluate(async()=>{
    const app=(window as any).phoneDuplex;
    app.holdPlayback();
    await app.changeFast('completed');
  });
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.spoken)).toEqual(['The fixture is ready.']);
  expect(await listening()).toBe(false);
  await page.evaluate(()=>(window as any).phoneDuplex.finishPlayback());
  await expect.poll(listening).toBe(true);
  const starts=()=>page.evaluate(()=>(window as any).phoneDuplex.recognitionCount());
  expect(await starts()).toBe(4);
  await page.evaluate(async()=>{
    const app=(window as any).phoneDuplex;
    app.setHidden(false);
    await app.refreshAccounts(true);
  });
  await expect.poll(listening).toBe(true);
  expect(await starts()).toBe(4);
  expect((await log()).every(v=>v.id===first.id)).toBe(true);
  expect((await log()).filter(v=>v.action==='start')).toHaveLength(1);
  await page.evaluate(()=>(window as any).phoneDuplex.speechFailure('speech_busy'));
  await expect.poll(starts).toBe(5);
  await page.evaluate(()=>(window as any).phoneDuplex.notificationStop());
  await expect.poll(listening).toBe(false);
  await page.keyboard.press('Escape');
  await open.tap();
  await expect(background).toBeChecked();
  expect(await listening()).toBe(false);
  await panel.locator('.mf-mic').tap();
  await expect.poll(listening).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.staleStop());
  expect(await listening()).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.refreshAccounts(false));
  await expect.poll(listening).toBe(false);
  await panel.locator('.mf-mic').tap();
  await expect.poll(listening).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.speechFailure('speech_timeout'));
  await expect(panel.getByRole('alert')).toBeVisible();
  await expect(panel.locator('.mf-mic')).toHaveAttribute('aria-pressed','false');
  expect(await listening()).toBe(false);
});

test('paired background realtime uses native PCM, mutes its own reply and obeys notification Stop', async ({page})=>{
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=computer');
  await page.getByTestId('mobile-fast-open').tap({timeout:90000});
  const panel=page.getByTestId('mobile-fast-panel');
  await panel.getByRole('checkbox',{name:/voice active in the background/i}).check();
  await panel.getByRole('checkbox',{name:'Read replies automatically'}).check();
  await panel.locator('.mf-selector select').selectOption({index:1});
  const log=()=>page.evaluate(()=>(window as any).phoneDuplex.voiceLog as Array<{id:string;action:string;muted?:boolean}>);
  const requests=()=>page.evaluate(()=>(window as any).phoneDuplex.actions.filter((v:any)=>v.method==='chat.fastStart'));
  await panel.locator('.mf-mic').tap();
  await expect.poll(log).toContainEqual(expect.objectContaining({
    action:'start',sessionId:'control-mic',hostId:'fixture',connectionId:expect.any(String),
  }));
  const utterance=(turn:number,text:string)=>page.evaluate(({turn,text})=>{
    const push=(window as any).phoneDuplex.controlVoice;
    push({kind:'begin',turn});
    push({kind:'final',turn,text});
  },{turn,text});
  await page.evaluate(()=>(window as any).phoneDuplex.setHidden(true));
  await utterance(1,'Check this application');
  await expect.poll(requests).toHaveLength(1);
  await page.evaluate(async()=>{
    const app=(window as any).phoneDuplex;
    app.holdPlayback();
    await app.changeFast('completed');
  });
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.spoken)).toEqual(['The fixture is ready.']);
  await utterance(2,'This is an echo');
  await page.evaluate(()=>(window as any).phoneDuplex.finishPlayback());
  await expect.poll(async()=>(await log()).filter(v=>v.action==='mute').map(v=>v.muted)).toEqual([true,false]);
  await utterance(3,'Read the next line');
  await expect.poll(requests).toHaveLength(2);
  expect((await requests())[1].input.message).toBe('Read the next line');
  await page.evaluate(()=>(window as any).phoneDuplex.notificationStop());
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.actions.filter((v:any)=>v.method==='chat.stop')))
    .toEqual([{method:'chat.stop',input:{conversationId:'control',runId:'control-2'}}]);
  await utterance(4,'Ignore this late transcript');
  await page.evaluate(()=>(window as any).phoneDuplex.setHidden(false));
  await expect(panel.locator('.mf-mic')).toHaveAttribute('aria-pressed','false');
  expect(await requests()).toHaveLength(2);
  expect(await page.evaluate(()=>(window as any).phoneDuplex.tracks())).toEqual([]);
  expect(await page.evaluate(()=>(window as any).phoneDuplex.audio())).toBe(0);
  expect((await log()).filter(v=>v.action==='start')).toHaveLength(1);
});

test('Android Stop retires waiting voice corrections even before the notification reaches the page', async ({page})=>{
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  await page.getByTestId('mobile-fast-open').tap({timeout:90000});
  const panel=page.getByTestId('mobile-fast-panel');
  const listening=()=>page.evaluate(()=>(window as any).phoneDuplex.listening());
  const launches=()=>page.evaluate(()=>(window as any).phoneDuplex.actions.filter((v:any)=>v.method==='chat.start'));
  await panel.getByRole('checkbox',{name:/voice active in the background/i}).check();
  await panel.locator('.mf-mic').tap();
  await expect.poll(listening).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.say('Inspect the timer'));
  await expect.poll(launches).toHaveLength(1);
  await expect.poll(listening).toBe(true);
  await page.evaluate(()=>{
    const app=(window as any).phoneDuplex;
    app.holdNextStop();
    app.say('Open the calendar instead');
  });
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.stopPending())).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.expireAndRelease());
  await expect(panel.locator('.mf-mic')).toHaveAttribute('aria-pressed','false');
  expect(await launches()).toHaveLength(1);
  await panel.locator('.mf-mic').tap();
  await expect.poll(listening).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.speechFailure('speech_cancelled'));
  await expect(panel.locator('.mf-mic')).toHaveAttribute('aria-pressed','false');
  await expect(panel.getByRole('alert')).toHaveCount(0);
  await panel.locator('.mf-mic').tap();
  await expect.poll(listening).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.say('Check the second timer'));
  await expect.poll(launches).toHaveLength(2);
  await expect.poll(listening).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.speechFailure('speech_interrupted',true));
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.actions.filter((v:any)=>v.method==='chat.stop').at(-1)?.input.runId))
    .toBe('control-2');
  await expect(panel.locator('.mf-mic')).toHaveAttribute('aria-pressed','false');
  await expect(panel.getByRole('alert')).toHaveCount(0);
});

test('Nexa Mode uses normal requests and keeps current task restrictions in the original words', async ({page})=>{
  await page.addInitScript(()=>localStorage.setItem('nexa.approval.local-phone','allow_all'));
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  await page.getByTestId('mobile-fast-open').tap();
  const panel=page.getByTestId('mobile-fast-panel');
  await expect(panel.getByRole('checkbox',{name:'Observe only'})).toHaveCount(0);
  const modes=()=>page.evaluate(()=>(window as any).phoneDuplex.actions.filter((v:any)=>v.method==='chat.start')
    .map((v:any)=>[v.input.options.executionMode,v.input.options.toolApprovalMode]));
  await panel.getByRole('textbox').fill('Open the test app');
  await panel.locator('.mf-send').tap();
  await expect.poll(modes).toEqual([['normal','allow_all']]);
  await page.evaluate(()=>(window as any).phoneDuplex.changeFast('completed'));
  await expect(panel.locator('.mf-answer')).toBeVisible();
  await panel.getByRole('textbox').fill('只看当前标题，不要点击');
  await panel.locator('.mf-send').tap();
  await expect.poll(modes).toEqual([['normal','allow_all'],['normal','allow_all']]);
  expect(await page.evaluate(()=>(window as any).phoneDuplex.actions.filter((v:any)=>v.method==='chat.start').at(-1).input.message))
    .toBe('只看当前标题，不要点击');
  await page.evaluate(()=>(window as any).phoneDuplex.changeFast('failed','Enable task notifications before using phone control.'));
  await expect(panel.getByRole('alert')).toContainText('Enable task notifications on the phone');
});

test('Nexa Mode never silently downgrades an older paired device', async ({ page }) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=computer&legacy');
  await page.getByTestId('mobile-fast-open').tap();
  const panel = page.getByTestId('mobile-fast-panel');
  await expect(panel.getByRole('alert')).toBeVisible();
  await expect(panel.locator('.mf-mic')).toBeDisabled();
  await panel.getByRole('textbox').fill('Do not send');
  await expect(panel.getByRole('button', { name: 'Send', exact: true })).toBeDisabled();
});

test('phone realtime accepts only the current final transcript and retires its capture', async ({ page }) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  const open = page.getByTestId('mobile-fast-open');
  await expect(open).toBeVisible({ timeout: 90000 });
  await open.tap();
  const panel = page.getByTestId('mobile-fast-panel');
  await panel.locator('.mf-selector select').selectOption({ index: 1 });
  await panel.locator('.mf-mic').tap();
  const launches = () =>
    page.evaluate(() => (window as any).phoneDuplex.actions.filter((x: any) => x.method === 'chat.start'));
  await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.audio())).toBeGreaterThan(0);
  await page.evaluate(() => {
    const push = (window as any).phoneDuplex.controlVoice;
    push({ kind: 'begin', turn: 1 });
    push({ kind: 'partial', turn: 1, text: '七加五' });
  });
  await expect(panel.locator('.mf-hint')).toHaveText('Estimate · 12');
  expect(await launches()).toEqual([]);
  await page.evaluate(() => {
    const push = (window as any).phoneDuplex.controlVoice;
    push({ kind: 'partial', turn: 1, text: 'do not act yet' });
    push({ kind: 'recognizing', turn: 1 });
  });
  await expect(panel).toContainText('Recognizing speech');
  await expect(panel.locator('.mf-hint')).toHaveCount(0);
  await page.evaluate(() => {
    const push = (window as any).phoneDuplex.controlVoice;
    push({ kind: 'begin', turn: 2 });
    push({ kind: 'final', turn: 1, text: 'old' });
  });
  expect(await launches()).toEqual([]);
  await page.evaluate(() => {
    const push = (window as any).phoneDuplex.controlVoice;
    push({ kind: 'final', turn: 2, text: 'What is here?', readOnly: true });
    push({ kind: 'final', turn: 2, text: 'duplicate' });
  });
  await expect.poll(launches).toHaveLength(1);
  expect((await launches())[0].input).toMatchObject({
    message: 'What is here?',
    options: { executionMode: 'normal', spoken: true, fastMode: true },
  });
  await page.evaluate(() => {
    const push = (window as any).phoneDuplex.controlVoice;
    push({ kind: 'begin', turn: 3 });
    push({ kind: 'partial', turn: 3, text: 'Change' });
    push({ kind: 'discarded', turn: 3 });
    push({ kind: 'begin', turn: 4 });
    push({ kind: 'final', turn: 4, text: '[background noise]' });
  });
  const stops = () => page.evaluate(() =>
    (window as any).phoneDuplex.actions.filter((x: any) => x.method === 'chat.stop'));
  expect(await stops()).toEqual([]);
  expect(await launches()).toHaveLength(1);
  await page.evaluate(() => {
    const push = (window as any).phoneDuplex.controlVoice;
    push({ kind: 'begin', turn: 5 });
    push({ kind: 'stop', turn: 5 });
  });
  await expect.poll(stops).toEqual([{method:'chat.stop',input:{conversationId:'control',runId:'control-1'}}]);
  await expect.poll(() => page.evaluate(() => (window as any).phoneDuplex.closedControl())).toBe(1);
  await page.evaluate(() => {
    const push = (window as any).phoneDuplex.controlVoice;
    push({ kind: 'begin', turn: 6 });
    push({ kind: 'final', turn: 6, text: 'late' });
  });
  expect(await launches()).toHaveLength(1);
});

test('Nexa Mode never displays or speaks an unbound mobile final message', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone&missing-final-id');
  await page.getByTestId('mobile-fast-open').tap({timeout:90000});
  const panel=page.getByTestId('mobile-fast-panel');
  await panel.getByRole('checkbox',{name:'Read replies automatically'}).check();
  await panel.locator('.mf-mic').tap();
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.listening())).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.say('Inspect my draft'));
  await expect(panel.locator('.mf-reply-pending')).toBeVisible();
  await page.evaluate(async () => {
    const fixture = (window as any).phoneDuplex;
    await fixture.controlEvent('status',{code:'control_task_continuation',content:'Internal note'});
    await fixture.controlEvent('outputDelta',{channel:'thinking',delta:'Working draft',blockId:'b',offset:0});
    await fixture.changeFast('completed','Earlier draft, unverified.');
  });
  await expect(panel.locator('.mf-reply-pending')).toHaveCount(0);
  await expect(panel.locator('.mf-answer')).toHaveCount(0);
  await expect(panel).not.toContainText(/Internal note|Working draft|Earlier draft|The fixture is ready/);
  expect(await page.evaluate(()=>(window as any).phoneDuplex.spoken)).toEqual([]);
});

test('Nexa Mode keeps long answers expandable and never reads tool or plan records aloud', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  await page.getByTestId('mobile-fast-open').tap({timeout:90000});
  const panel=page.getByTestId('mobile-fast-panel');
  await panel.getByRole('checkbox',{name:'Read replies automatically'}).check();
  await panel.locator('.mf-mic').tap();
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.listening())).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.say('Check my draft'));
  await expect(panel.locator('.mf-request')).toHaveText('Check my draft');
  const content='<proposed_plan>Private plan</proposed_plan>\nTool use: computer_use\nDraft ready. Review the attachment. Cannot confirm delivery.';
  await page.evaluate(text=>(window as any).phoneDuplex.changeFast('completed',text),content);
  const answer=panel.locator('.mf-answer');
  await expect(answer.locator('p')).toHaveText('Draft ready. Cannot confirm delivery.');
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.spoken)).toEqual(['Draft ready. Cannot confirm delivery.']);
  await answer.getByRole('button',{name:'Show more'}).tap();
  await expect(answer.locator('p')).toHaveText('Draft ready. Review the attachment. Cannot confirm delivery.');
  await answer.getByRole('button',{name:'Show less'}).tap();
  await expect(answer).not.toContainText(/Private plan|computer_use|tool use|attachment/i);
});

test('Nexa Mode checks the last Unicode page before displaying and speaking a long reply', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone&paged-answer');
  await page.getByTestId('mobile-fast-open').tap({timeout:90000});
  const panel=page.getByTestId('mobile-fast-panel');
  await panel.getByRole('checkbox',{name:'Read replies automatically'}).check();
  await panel.locator('.mf-mic').tap();
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.listening())).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.say('Check delivery'));
  await expect(panel.locator('.mf-request')).toHaveText('Check delivery');
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.actions.some(
    (a:any)=>a.method==='chat.fastStart' || a.method==='chat.start'))).toBe(true);
  await page.evaluate(()=>(window as any).phoneDuplex.changeFast('completed','Truncated'));
  await expect(panel.locator('.mf-answer p')).toContainText('Cannot confirm delivery.');
  await expect.poll(()=>page.evaluate(()=>(window as any).phoneDuplex.spoken)).toEqual(['Done. Cannot confirm delivery.']);
  await panel.getByRole('button',{name:'Show more'}).tap();
  await expect(panel.locator('.mf-answer p')).toHaveText('Done. '+'A test. '.repeat(999)+'📌. Cannot confirm delivery.');
});

test('Nexa Mode pauses dictation for playback and only resumes if still open', async ({ page }) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  await page.getByTestId('mobile-fast-open').tap({ timeout: 90000 });
  const panel = page.getByTestId('mobile-fast-panel');
  await panel.getByRole('checkbox', { name: 'Read replies automatically' }).check();
  const recording = () => page.evaluate(() => (window as any).phoneDuplex.listening());
  await panel.locator('.mf-mic').tap();
  await expect.poll(recording).toBe(true);
  await page.evaluate(() => {
    const app = (window as any).phoneDuplex;
    app.holdPlayback();
    app.say('Say hello');
  });
  await expect(panel.locator('.mf-request')).toHaveText('Say hello');
  await expect.poll(recording).toBe(true);
  await page.evaluate(() => (window as any).phoneDuplex.controlEvent('toolCompleted', {run: {
    toolName:'phone_control',isError:false,artifacts:{kind:'phoneObservation',sideEffect:'may_have_occurred',
      result:{actionAccepted:true,actionPerformed:true,actionOutcomeUnknown:false,verified:true,
        inputMethod:'accessibility_scroll',nativeEffect:'target_scrolled'}},
  }}));
  await page.evaluate(() => (window as any).phoneDuplex.changeFast('completed'));
  await expect
    .poll(() => page.evaluate(() => (window as any).phoneDuplex.spoken))
    .toEqual(['The fixture is ready.']);
  await expect.poll(recording).toBe(false);
  await page.evaluate(() => (window as any).phoneDuplex.finishPlayback());
  await expect.poll(recording).toBe(true);
  await page.evaluate(() => (window as any).phoneDuplex.say('The fixture is ready'));
  await expect.poll(recording).toBe(true);
  expect(await page.evaluate(() => (window as any).phoneDuplex.actions
    .filter((x: any) => x.method === 'chat.start'))).toHaveLength(1);
  const diag = panel.getByTestId('fast-diagnostics');
  await diag.locator('summary').tap();
  await expect(diag).toContainText('P90');
  await expect(diag).toContainText('Read-aloud playback start');
  await expect(diag).not.toContainText('Say hello');
  await page.keyboard.press('Escape');
  await expect.poll(recording).toBe(false);
});

test('Nexa Mode reads the last input receipt before reporting success', async ({ page }) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone&paged-receipt');
  await page.getByTestId('mobile-fast-open').tap();
  const panel = page.getByTestId('mobile-fast-panel');
  await panel.getByRole('textbox').fill('Tap the test button');
  await panel.getByRole('button', { name: 'Send', exact: true }).tap();
  await expect(panel.locator('.mf-reply-pending')).toBeVisible();
  await page.evaluate(() => (window as any).phoneDuplex.changeFast('completed'));
  await expect(panel.getByRole('alert')).toContainText('unconfirmed');
  await expect(panel.locator('.mf-answer')).toHaveCount(0);
});

test('Nexa Mode keeps an unfinished correction across task completion and cancels a silence retry on Stop', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  await page.getByTestId('mobile-fast-open').tap();
  const panel = page.getByTestId('mobile-fast-panel');
  const recording = () => page.evaluate(() => (window as any).phoneDuplex.listening());
  await panel.getByRole('checkbox', { name: 'Read replies automatically' }).check();
  await panel.locator('.mf-mic').tap();
  await expect.poll(recording).toBe(true);
  await page.evaluate(() => (window as any).phoneDuplex.say('Start the timer'));
  await expect(panel.locator('.mf-request')).toHaveText('Start the timer');
  await expect.poll(recording).toBe(true);
  await page.evaluate(() => (window as any).phoneDuplex.partial('Change the'));
  await expect(panel.locator('.mf-partial')).toHaveText('Change the');
  await page.evaluate(() => (window as any).phoneDuplex.changeFast('completed'));
  await expect(panel.locator('.mf-answer')).toContainText('The fixture is ready.');
  expect(await page.evaluate(() => (window as any).phoneDuplex.spoken)).toEqual([]);
  await page.evaluate(() => (window as any).phoneDuplex.say('Change the timer to five minutes'));
  await expect(panel.locator('.mf-request')).toHaveText('Change the timer to five minutes');
  await expect.poll(recording).toBe(true);
  await page.clock.install();
  await page.evaluate(() => (window as any).phoneDuplex.noMatch());
  await panel.locator('.mf-stop').tap();
  await page.clock.fastForward(1000);
  expect(await recording()).toBe(false);
  expect(await page.evaluate(() => (window as any).phoneDuplex.recognitionCount())).toBe(3);
});

test('Nexa Mode phone displays only a host-confirmed answer prefix and retires it', async ({ page }) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  await page.getByTestId('mobile-fast-open').tap({ timeout: 90000 });
  const panel = page.getByTestId('mobile-fast-panel');
  await panel.getByRole('textbox').fill('Answer only, what time is it?');
  await panel.locator('.mf-send').tap();
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).phoneDuplex.actions.filter((v: any) => v.method === 'chat.start').length,
      ),
    )
    .toBe(1);
  const event = (kind: string, payload: Record<string, unknown>) =>
    page.evaluate(([k, p]) => (window as any).phoneDuplex.controlEvent(k, p), [kind, payload]);
  await event('status', { code: 'fast_answer_only' });
  await event('outputDelta', { channel: 'thinking', blockId: 'thought', offset: 0, delta: 'Hidden!' });
  await event('outputDelta', { channel: 'answer', blockId: 'answer', offset: 0, delta: '时间' });
  await event('outputDelta', { channel: 'answer', blockId: 'answer', offset: 6, delta: '到了。第二句未完' });
  await expect(panel.locator('.mf-answer')).toHaveText('时间到了。');
  await expect(panel).not.toContainText('Hidden!');
  await event('streamReset', { reason: 'test' });
  await expect(panel.locator('.mf-answer')).toHaveCount(0);
  await event('outputSnapshot', { channel: 'answer', blockId: 'answer', text: 'Do not display!' });
  await panel.locator('.mf-stop').tap();
  await expect(panel).not.toContainText('Do not display!');
});

for (const target of ['phone', 'computer']) {
  test('Nexa Mode local reply never speaks, outlives Stop or answers for another device ' + target, async ({ page }) => {
    await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=' + target);
    await page.getByTestId('mobile-fast-open').tap({ timeout: 90000 });
    const panel = page.getByTestId('mobile-fast-panel');
    const send = async (text:string) => {
      await panel.getByRole('textbox').fill(text);
      await panel.locator('.mf-send').tap();
    };
    await send('六乘七');
    const actions = () => page.evaluate(() => (window as any).phoneDuplex.actions.map((item:any)=>item.method));
    await expect.poll(actions).toContain(target === 'phone' ? 'chat.start' : 'chat.fastStart');
    if (target === 'phone') {
      await expect(panel.locator('.mf-answer')).toHaveText('42');
      await expect(panel.locator('.mf-answer button')).toHaveCount(0);
      expect(await page.evaluate(() => (window as any).phoneDuplex.spoken)).toEqual([]);
      await panel.locator('.mf-stop').tap();
      await expect(panel.locator('.mf-answer')).toHaveCount(0);
      await expect(panel.locator('.mf-stop')).toHaveCount(0);
      await send('七乘十二');
      await expect.poll(async () => (await actions()).filter((m:string)=>m==='exactControlAnswer')).toHaveLength(2);
      await panel.locator('.mf-stop').tap();
      await expect(panel.locator('.mf-stop')).toHaveCount(0);
      await page.evaluate(() => (window as any).phoneDuplex.finishLocal());
      await expect(panel.locator('.mf-answer')).toHaveCount(0);
    } else {
      expect(await actions()).not.toContain('exactControlAnswer');
      await expect(panel.locator('.mf-answer')).toHaveCount(0);
    }
  });
}

for (const [width, height] of [[384, 900], [384, 854], [320, 640]]) {
test('Nexa Mode mounts timing details before observing the first local phone guide ' + width + 'x' + height, async ({ page }) => {
  await page.setViewportSize({width,height});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone');
  await page.getByTestId('mobile-fast-open').tap({ timeout: 90000 });
  const panel = page.getByTestId('mobile-fast-panel');
  await panel.getByRole('textbox').fill('语音输入按钮在哪？');
  await panel.locator('.mf-send').tap();
  await expect(panel.locator('.mf-stop')).toBeVisible();
  await expect(panel.getByTestId('fast-diagnostics')).toBeVisible();
  await expect(panel.locator('.mf-reply-pending')).toBeVisible();
  await expect(panel.locator('.mf-answer')).toHaveCount(0);
  const micY = () => panel.locator('.mf-mic').evaluate((node) => node.getBoundingClientRect().top);
  const before = await micY();
  await page.evaluate(() => (window as any).phoneDuplex.changeFast('completed'));
  await expect(panel.locator('.mf-stop')).toHaveCount(0);
  await expect(panel.locator('.mf-answer')).toBeVisible();
  await expect(panel.locator('.mf-reply-pending')).toHaveCount(0);
  expect(Math.abs((await micY()) - before)).toBeLessThan(2);
});
}
