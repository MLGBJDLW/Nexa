import { test, expect } from '@playwright/test';

test('only verified window-task requests offer a reusable computer_control grant', async ({ page }) => {
  await page.addInitScript(() => { localStorage.setItem('nexa-locale', 'en'); });
  await page.goto('/');
  const render = (kind: string) => page.evaluate(async (kind) => {
    const path = '/e2e/fixtures/approval-dialog.tsx';
    (await import(/* @vite-ignore */ path)).renderApproval(kind);
  }, kind);
  await render('desktop_action');
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('button', { name: /session/i })).toHaveCount(0);
  await render('desktop_window_task');
  await expect(dialog.getByRole('button', { name: /session/i })).toBeVisible();
  await expect(dialog.getByText('verified-scope')).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: /advanced/i })).toHaveCount(0);
});

test('Nexa Mode offers session access for viewing and navigation, with one-shot input review', async ({ page }) => {
  await page.addInitScript(() => { localStorage.setItem('nexa-locale', 'zh-CN'); });
  await page.goto('/');
  const dialog = page.getByRole('dialog');
  for (const kind of ['desktop_session_view', 'desktop_view_action', 'desktop_session_control', 'desktop_submission']) {
    await page.evaluate(async (kind) => {
      const path = '/e2e/fixtures/approval-dialog.tsx';
      (await import(/* @vite-ignore */ path)).renderApproval(kind, 'nexa_desktop');
    }, kind);
    await expect(dialog.getByRole('heading', { name: 'Nexa Mode' })).toBeVisible();
    await expect(dialog.getByRole('button', { name: '本次允许' })).toBeVisible();
    await expect(dialog.getByRole('button', { name: '本会话允许' })).toHaveCount(kind.startsWith('desktop_session_') ? 1 : 0);
    await expect(dialog.getByRole('button', { name: '高级' })).toHaveCount(0);
    await expect(dialog.getByText('verified-scope')).toHaveCount(0);
  }
});

test('native agent questions show exact choices without reusable or default approval', async ({ page }, testInfo) => {
  await page.addInitScript(() => { localStorage.setItem('nexa-locale', 'en'); });
  await page.goto('/');
  await page.evaluate(async () => {
    const path = '/e2e/fixtures/approval-dialog.tsx';
    (await import(/* @vite-ignore */ path)).renderApproval('external_agent_choice');
  });
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('button', { name: 'First answer', exact: true })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Second answer', exact: true })).toBeVisible();
  await expect(dialog.getByRole('button', { name: /allow|session|advanced/i })).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath('native-agent-choices.png') });
});

for (const stage of ['before','after','invalid'] as const) {
  test('control review ' + stage + ' keeps the action boundary and never exposes raw input',async({page})=>{
    await page.addInitScript(()=>localStorage.setItem('nexa-locale','zh-CN'));
    await page.goto('/');
    await page.evaluate(async stage=>{
      const owner=window as any;
      owner.__decisions=[];
      const host=owner.__TAURI_INTERNALS__ ??= {};
      const invoke=host.invoke;
      host.invoke=(command:string,args:unknown) => {
        if(command==='approve_tool_call_cmd') { owner.__decisions.push(args); return Promise.resolve(); }
        return invoke?.(command,args) ?? Promise.resolve(null);
      };
      const path='/e2e/fixtures/approval-dialog.tsx';
      (await import(/* @vite-ignore */ path)).renderApproval('desktop_'+stage+'_review','desktop_review',
        JSON.stringify({stage,action:'click',reason:'submit',frame:21,text:'do-not-show'}));
    },stage);
    const card=page.getByTestId('desktop-review');
    await expect(card).toBeVisible();
    await expect(card).not.toContainText('do-not-show');
    await expect(card.getByRole('button',{name:'本会话允许'})).toHaveCount(0);
    if(stage==='before') {
      await expect(card).toContainText('本步尚未执行');
      await card.getByRole('button',{name:'本次允许'}).click();
    } else {
      if(stage==='after') {
        await expect(card).toContainText('无法撤销');
        await expect(card.getByRole('button',{name:'继续'})).toBeVisible();
      } else {
        await expect(card.getByRole('button')).toHaveCount(1);
      }
      await card.getByRole('button',{name:'接管并停止'}).click();
    }
    await expect.poll(()=>page.evaluate(()=>(window as any).__decisions)).toEqual([{
      requestId:'desktop_'+stage+'_review',decision:stage==='before'?'select_option:0':stage==='after'?'select_option:1':'deny',
    }]);
  });
}
