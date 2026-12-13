import { expectDraft } from './draft-editor';
import { expect, test, type Locator, type Page } from '@playwright/test';

const fixture = '/e2e/fixtures/mobile-shell.html?kind=chat&projects';
const project = 'Field notes';
const root = 'Ungrouped chats';
const button = (scope: Page | Locator, name: string) => scope.getByRole('button', {name, exact:true});
test.use({viewport:{width:360, height:780}, reducedMotion:'reduce'});

async function openDrawer(page: Page) {
  await page.locator('.mobile-app').getByRole('button', { name: 'Conversation', exact: true }).click();
  return page.getByRole('dialog', { name: 'Conversation', exact: true });
}

async function createProject(page: Page, name: string) {
  await page.getByRole('button', { name: 'New Project', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'New Project', exact: true });
  await dialog.getByRole('textbox').fill(name);
  await dialog.getByRole('button', { name: 'Create', exact: true }).click();
  await expect(dialog).not.toBeVisible();
}

test('phone project icons show the localized tooltip and selected accessible name', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('fixture.chatProjects.phone', JSON.stringify({
      projects: [{ id: 'photos', name: '相册', icon: 'camera' }], memberships: {},
    }));
  });
  await page.goto(fixture + '&locale=zh-CN');
  await button(page.locator('.mobile-app'), '对话').click();
  const appearance = button(page.getByRole('dialog', { name: '对话', exact: true }), '外观 · 相册');
  await expect(appearance.getByTitle('摄影', { exact: true })).toBeVisible();
  await appearance.click();
  const picker = page.getByRole('dialog', { name: '外观', exact: true });
  const photography = button(picker, '摄影');
  await expect(photography).toHaveAttribute('title', '摄影');
  await expect(photography).toHaveAttribute('aria-pressed', 'true');
  await expect(button(picker, '音乐')).toHaveAttribute('title', '音乐');
});

test('dragging a chat into a Project persists on this phone and keeps paired hosts separate', async ({page}) => {
  await page.goto(fixture);
  const drawer = await openDrawer(page);
  await createProject(page, project);
  const folder = button(drawer, project);
  const chat = button(drawer, 'Previous work');
  await button(drawer, root).click();
  const grip = (await button(drawer, 'Move to Project: Previous work').boundingBox())!;
  const destination = (await folder.boundingBox())!;
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
  await page.mouse.down();
  await page.mouse.move(destination.x + destination.width / 2, destination.y + destination.height / 2, {steps:12});
  await page.mouse.up();
  await expect(chat).toHaveCount(0);
  await folder.click();
  await expect(chat).toBeVisible();
  await page.goto(fixture + '&host=another-computer');
  await openDrawer(page);
  await expect(button(drawer, 'New Project')).toBeVisible();
  await expect(folder).toHaveCount(0);
  await expect(chat).toBeVisible();
  await page.goto(fixture);
  await openDrawer(page);
  await expect(chat).toHaveCount(0);
  await folder.click();
  await expect(chat).toBeVisible();
  await button(drawer, 'Move to Project: Previous work').press('Enter');
  await button(page.getByRole('dialog', {name:'Move to Project',exact:true}), 'Remove from Project').click();
  await expect(chat).toHaveCount(0);
  await button(drawer, root).click();
  await expect(chat).toBeVisible();
});

test('touch drag files a conversation without opening it, and archive and restore retain its Project', async ({page}) => {
  await page.goto(fixture);
  const drawer = await openDrawer(page);
  await createProject(page, project);
  await button(drawer, root).click();
  const folder = button(drawer, project);
  const chat = button(drawer, 'Previous work');
  const from = (await chat.boundingBox())!;
  const to = (await folder.boundingBox())!;
  const session = await page.context().newCDPSession(page);
  const start = { x:from.x + from.width / 2, y:from.y + from.height / 2 };
  const end = { x:to.x + to.width / 2, y:to.y + to.height / 2 };
  await session.send('Input.dispatchTouchEvent', {type:'touchStart',touchPoints:[start]});
  await page.waitForTimeout(500); // Long press on the title, like a phone user.
  for (let step = 1; step <= 6; step++) {
    const x = start.x + (end.x - start.x) * step / 6, y = start.y + (end.y - start.y) * step / 6;
    await session.send('Input.dispatchTouchEvent', {type:'touchMove',touchPoints:[{x,y}]});
  }
  await session.send('Input.dispatchTouchEvent', {type:'touchEnd',touchPoints:[]});
  await expect(drawer).toBeVisible();
  await expect(chat).toHaveCount(0);
  await folder.click();
  await expect(chat).toBeVisible();
  await button(drawer, 'Archive: Previous work').click();
  await button(page.getByRole('dialog',{name:'Archive',exact:true}), 'Archive').click();
  await expect(chat).toHaveCount(0);
  await drawer.getByText('Archived conversations',{exact:true}).click();
  await button(drawer, 'Unarchive: Previous work').click();
  await expect(chat).toBeVisible();
  await button(drawer, 'More options').click();
  await button(page.getByRole('dialog', {name:project,exact:true}), 'Edit project').click();
  const editor = page.getByRole('dialog', {name:'Edit project',exact:true});
  await editor.getByRole('textbox').fill('Checked reports');
  await button(editor, 'Save').click();
  await expect(button(drawer, 'Checked reports')).toBeVisible();
  await button(drawer, 'More options').click();
  await button(page.getByRole('dialog', {name:'Checked reports',exact:true}), 'Delete Project').click();
  await button(page.getByRole('dialog', {name:'Delete Project',exact:true}), 'Delete').click();
  await expect(button(drawer, 'Checked reports')).toHaveCount(0);
  await expect(chat).toBeVisible();
});

test('opening a Project finds older chats and retrying a first send preserves the new chat and its Project', async ({page}) => {
  await page.goto(fixture + '&host=paired&paged&interrupt');
  let drawer = await openDrawer(page);
  await createProject(page, project);
  await button(drawer, root).click();
  await button(drawer, 'More conversations').click();
  await expect(button(drawer, 'Middle chat')).toBeVisible();
  await button(drawer, 'More conversations').click();
  await button(drawer, 'Move to Project: Earliest chat').click();
  await button(page.getByRole('dialog',{name:'Move to Project',exact:true}), project).click();
  await page.reload();
  drawer = await openDrawer(page);
  await button(drawer, project).click();
  await expect(button(drawer, 'Earliest chat')).toBeVisible();
  await expect(button(drawer, 'Middle chat')).toHaveCount(0);
  await button(drawer, 'New conversation').click();
  await expect(drawer).not.toBeVisible();
  const composer = page.getByRole('textbox', {name:'Message',exact:true});
  await composer.fill('Save this in the project');
  await expectDraft(composer, 'Save this in the project');
  await button(page, 'Send').click();
  await expect(page.getByRole('alert').filter({hasText:'Project move interrupted'})).toBeVisible();
  await expectDraft(composer, 'Save this in the project');
  const launches = () => page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions
    .map((event: {method:string}) => event.method).filter((method:string) => method === 'chat.start' || method === 'chat.create'));
  expect(await launches()).toEqual(['chat.create']);
  await button(page, 'Send').click();
  await expect(button(page, 'Stop')).toBeVisible();
  expect(await launches()).toEqual(['chat.create','chat.start']);
  await openDrawer(page);
  await expect(button(drawer, 'New work')).toBeVisible();
  await button(drawer, root).click();
  await expect(button(drawer, 'New work')).toHaveCount(0);
});

test('opening an archive preview while a draft file is loading preserves the active attachment', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer=1');
  await expect(page.locator('.native-plus')).toBeVisible();
  await page.evaluate(() => {
    (window as any).__MOBILE_CONTINUITY__.seedArchives();
    const encrypt = SubtleCrypto.prototype.encrypt;
    SubtleCrypto.prototype.encrypt = async function (...args) {
      await new Promise<void>(resolve => { (window as any).finishDraftWrite = resolve; });
      return encrypt.apply(this, args);
    };
  });
  await page.locator('.native-plus').click();
  await page.locator('#remote-composer-options input[type=file]').first().setInputFiles({
    name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('draft notes'),
  });
  await openDrawer(page);
  await button(page,'Archived conversations').click();
  await button(page,'Archived a').click();
  await expect(page.locator('.native-chat-heading')).toHaveText('Archived a');
  await page.waitForFunction(() => typeof (window as any).finishDraftWrite === 'function');
  await page.evaluate(() => (window as any).finishDraftWrite());
  await page.locator('.native-chat-header button').first().click();
  await page.keyboard.press('Escape');
  await expect(page.locator('.native-plus')).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByTestId('remote-draft-files')).toContainText('notes.txt');
});

async function savePackFromComputer(dialog: import('@playwright/test').Locator) {
  await dialog.locator('select').first().selectOption('pc');
  await dialog.getByRole('button',{name:'Save collection offline · Notebook'}).click();
  await expect(dialog.getByRole('status')).toHaveText('Saved');
  await dialog.locator('select').first().selectOption('');
}

test('accepts a desktop pack and searches the phone workspace after leaving the computer', async ({page})=>{
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&working-set');
  const dialog=page.getByRole('dialog',{name:'Working sets'});
  await savePackFromComputer(dialog);
  await expect(dialog.getByText('Amber sandstone')).toBeVisible();
  await dialog.getByRole('button',{name:'Field report'}).click();
  const preview = page.getByRole('dialog', {name:'File Preview'});
  await expect(preview.getByText('Private document body')).toBeVisible();
  await expect(preview.getByRole('button',{name:'Download'})).toHaveCount(0);
  await page.evaluate(() => (window as any).__POCKET__.revise('protected'));
  await expect(preview).toHaveCount(0);
  await expect(dialog.getByText('Amber sandstone')).toHaveCount(0);
  await expect(dialog.getByText('Notebook · 1')).toHaveCount(0);
  await expect(dialog.getByText(/Save the collection again/)).toBeVisible();
  await savePackFromComputer(dialog);
  await expect(dialog.getByText('Permitted passage',{exact:true})).toBeVisible();
  await dialog.getByText('Original protected by privacy rules').click();
  await expect(dialog.getByText(/Office document or PDF/)).toBeVisible();
  await expect(dialog.getByRole('button',{name:'Field report'})).toHaveCount(0);
  await dialog.getByRole('textbox',{name:'Search',exact:true}).fill('Amber');
  await dialog.getByRole('button',{name:'Search',exact:true}).click();
  await expect(dialog.getByText('Permitted passage',{exact:true})).toHaveCount(0);
  await page.evaluate(() => (window as any).__POCKET__.revise('unavailable'));
  await savePackFromComputer(dialog);
  await expect(dialog.getByText(/The original is unavailable/)).toBeVisible();
  await expect(dialog.getByRole('button',{name:'Field report'})).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__POCKET__.calls.map((c:any)=>c.relativePath))).toEqual(['pocket://fixture-citation/field.txt']);
});

test('privacy clears an open offline image and a late image read cannot restore the preview', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&working-set=image');
  const dialog=page.getByRole('dialog',{name:'Working sets'});
  await savePackFromComputer(dialog);
  const title=dialog.getByRole('button',{name:'Field report'});
  await title.click();
  const preview=page.getByRole('dialog',{name:'File Preview'});
  const image=preview.getByRole('img',{name:'field.png'});
  await expect.poll(()=>image.evaluate((n:HTMLImageElement)=>n.naturalWidth)).toBe(1);
  await page.evaluate(()=> (window as any).__POCKET__.revise('protected'));
  await expect(preview).toHaveCount(0);
  await expect(page.locator('img[src^="data:image/png"]')).toHaveCount(0);
  await page.evaluate(()=> (window as any).__POCKET__.revise('available'));
  await savePackFromComputer(dialog);
  await page.evaluate(()=> (window as any).__POCKET__.hold());
  await title.click();
  await expect.poll(()=>page.evaluate(()=> (window as any).__POCKET__.pending())).toBe(true);
  await page.evaluate(()=> (window as any).__POCKET__.revise('protected'));
  await expect(preview).toHaveCount(0);
  await page.evaluate(()=> (window as any).__POCKET__.release());
  await expect(dialog.getByText(/Save the collection again/)).toBeVisible();
  await expect(page.locator('img[src^="data:image/png"]')).toHaveCount(0);
});
