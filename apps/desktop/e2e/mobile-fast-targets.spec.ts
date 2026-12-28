import { test, expect } from '@playwright/test';

test.use({ hasTouch: true, viewport: { width: 360, height: 760 } });
test.beforeEach(async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=duplex&fast&target=phone&destinations');
  await page.getByTestId('mobile-fast-open').tap({timeout:30000});
  await expect(page.getByTestId('fast-destination')).toBeVisible();
});

test('verified Fast target switches cancel the old owner before another computer receives a command', async ({page}) => {
  const panel = page.getByTestId('mobile-fast-panel');
  const picker = page.getByTestId('fast-destination');
  const route = (id:string) => JSON.stringify([id,'desktop-'+id,'phone-'+id]);
  const calls = () => page.evaluate(() => (window as any).phoneDuplex.routed.filter((e:any) => ['chat.fastStart','chat.stop'].includes(e.method)));
  await expect(picker).toHaveValue('phone');
  await panel.getByRole('textbox').fill('must stay on this device');
  await picker.selectOption(route('office'));
  await expect(panel.getByRole('textbox')).toHaveValue('');
  await expect(page.getByTestId('fast-capabilities')).toContainText('Verified');
  await panel.getByRole('textbox').fill('inspect office');
  await panel.locator('.mf-send').tap();
  await expect.poll(calls).toHaveLength(1);
  expect((await calls())[0]).toMatchObject({host:'office',params:{targetId:'desktop-office',message:'inspect office'}});
  await page.evaluate(() => (window as any).phoneDuplex.holdNextStop());
  await picker.selectOption(route('studio'));
  await expect.poll(calls).toHaveLength(2);
  await expect(picker).toHaveValue(route('office'));
  await expect(picker).toBeDisabled();
  expect((await calls())[1]).toMatchObject({host:'office',method:'chat.stop',params:{runId:'control-1'}});
  await page.evaluate(() => (window as any).phoneDuplex.expireAndRelease());
  await expect(picker).toHaveValue(route('studio'));
  await expect(panel.locator('.mf-request')).toHaveCount(0);
  await expect(page.getByTestId('fast-capabilities')).toContainText('Verified');
  await panel.getByRole('textbox').fill('inspect studio');
  await panel.locator('.mf-send').tap();
  await expect.poll(calls).toHaveLength(3);
  expect((await calls())[2]).toMatchObject({host:'studio',params:{targetId:'desktop-studio',message:'inspect studio'}});
  await picker.selectOption('phone');
  await expect(picker).toHaveValue('phone');
  await expect(panel.getByRole('textbox')).toHaveValue('');
  expect(await page.evaluate(() => (window as any).phoneDuplex.actions.some((v:any)=>v.method==='chat.start'))).toBe(false);
});

test('a changed target or failed negotiation blocks Fast input without a local fallback', async ({page}) => {
  const panel=page.getByTestId('mobile-fast-panel');
  const picker=page.getByTestId('fast-destination');
  const status=page.getByTestId('fast-capabilities');
  await picker.selectOption({index:1});
  await expect(status).toContainText('Verified');
  await page.evaluate(() => (window as any).phoneDuplex.setNegotiation('mismatch'));
  await panel.getByRole('textbox').fill('do not forward');
  await panel.locator('.mf-send').tap();
  await expect(status).toContainText('Unable to verify');
  await expect(panel.locator('.mf-send')).toBeDisabled();
  await expect(picker).not.toHaveValue('phone');
  await page.evaluate(() => (window as any).phoneDuplex.setNegotiation('disabled'));
  await panel.getByRole('button',{name:'Retry', exact:true}).tap();
  await expect(panel).toContainText('Enable Nexa Mode on the paired computer');
  await page.evaluate(() => (window as any).phoneDuplex.setNegotiation('unreachable'));
  await panel.getByRole('button',{name:'Retry', exact:true}).tap();
  await expect(status).toContainText('Unable to verify');
  await picker.selectOption({index:3});
  await expect(status).toContainText('Legacy host');
  for (const width of [320,390]) {
    await page.setViewportSize({width,height:720});
    expect(await panel.evaluate(node => node.scrollWidth<=node.clientWidth+1)).toBe(true);
  }
  expect(await page.evaluate(() => (window as any).phoneDuplex.actions.filter((v:any) => ['chat.fastStart','chat.start'].includes(v.method)))).toHaveLength(0);
  await panel.getByRole('textbox').fill('for the legacy host');
  await panel.locator('.mf-send').tap();
  const started = () => page.evaluate(() => (window as any).phoneDuplex.routed.filter((e:any) => e.method==='chat.fastStart'));
  await expect.poll(started).toHaveLength(1);
  expect((await started())[0].host).toBe('older');
  expect((await started())[0].params).not.toHaveProperty('targetId');
});
