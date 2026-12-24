import { delayDraftEditor, expectDraft } from './draft-editor';
import { devices, test, expect, type Page } from '@playwright/test';

test.describe('Android keyboard', () => {
  const { userAgent, viewport, hasTouch, isMobile } = devices['Pixel 7'];
  test.use({ userAgent, viewport, hasTouch, isMobile });

  test('the first composition reaches the draft after a reply and in a new conversation', async ({ page }) => {
    const loadEditor = await delayDraftEditor(page);
    await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer=1');
    const message = page.getByRole('textbox', { name: 'Message', exact: true });
    const send = page.getByRole('button', { name: 'Send', exact: true });
    const keyboard = await page.context().newCDPSession(page);
    const compose = async (pinyin: string, text: string) => {
      await keyboard.send('Input.imeSetComposition', { text: pinyin, selectionStart: pinyin.length, selectionEnd: pinyin.length });
      await keyboard.send('Input.insertText', { text });
      await expectDraft(message, text);
      await expect(send).toBeEnabled();
    };

    await message.tap();
    await keyboard.send('Input.imeSetComposition', { text: 'nihao', selectionStart: 5, selectionEnd: 5 });
    await loadEditor();
    await expect(message).toHaveValue('nihao');
    await keyboard.send('Input.insertText', { text: '你好' });
    await expect(message).toHaveAttribute('contenteditable', 'true');
    await expect(message).toBeFocused();
    await expectDraft(message, '你好');
    await send.tap();
    await expect(page.getByRole('button', { name: 'Stop', exact: true })).toBeVisible();
    await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.finish());
    await expect(page.getByTestId('followup-suggestions')).toBeVisible();
    await message.tap();
    await compose('huifu', '回复');

    await page.locator('.native-chat-header').getByRole('button', { name: 'New conversation' }).tap();
    await expect(message).toBeFocused();
    await compose('xin', '新');
    await page.keyboard.press('Control+z');
    await expectDraft(message, '');
    await page.keyboard.press('Control+z');
    await expectDraft(message, '');
    await page.getByRole('button', { name: 'Conversation', exact: true }).tap();
    await page.getByRole('dialog').getByRole('button', { name: 'New conversation' }).tap();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(message).toBeFocused();
    await compose('xinduihua', '新对话');
    await send.tap();
    await expect.poll(() => page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions
      .filter((action: any) => action.method === 'chat.start').map((action: any) => action.params.message)))
      .toEqual(['你好', '新对话']);
  });
});

test('phone steers its active run and accepts a follow-up into an editable draft', async ({page}) => {
  await page.setViewportSize({width:360,height:780});
  const loadEditor = await delayDraftEditor(page);
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat');
  const input = page.getByRole('textbox', {name:'Message', exact:true});
  const source = '**Review** this report';
  await page.context().grantPermissions(['clipboard-write'], { origin: new URL(page.url()).origin });
  await input.focus();
  await page.evaluate(text => navigator.clipboard.writeText(text), source);
  await input.press('ControlOrMeta+v');
  await expect(input).toHaveValue(source);
  await loadEditor();
  await expectDraft(input, source);
  await expect(input.locator('.draft-strong').filter({hasText: 'Review'})).toBeVisible();
  await page.getByRole('button', {name:'Send', exact:true}).click();
  await expect(input).toHaveAttribute('aria-placeholder', 'Steering message');
  await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.emit('toolStarted',{run:{
    callId:'control',toolName:'computer_use',status:'running',
    arguments:JSON.stringify({target:{kind:'phone'},action:'set_text',text:'Private value'}),
  }},{label:'Private value'}));
  await expect(page.getByTestId('remote-control-status')).toHaveText('Device screen');
  await expect(page.getByTestId('remote-run-status')).not.toContainText('Private value');
  await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.emit('toolCompleted',{run:{callId:'control',toolName:'computer_use',status:'completed'}}));
  await expect(page.getByTestId('remote-control-status')).toHaveCount(0);
  await input.fill('Check the totals first.');
  await expect(page.getByRole('button',{name:'Stop',exact:true})).toBeVisible();
  await page.getByRole('button', {name:'Steering message',exact:true}).click();
  await expect(page.locator('article.remote-steering')).toContainText('Check the totals first.');
  await expectDraft(input, '');
  await expect(page.getByRole('button',{name:'Stop',exact:true})).toBeVisible();
  const next = 'Compare the two report sections.';
  const content = 'All done.\n\n```nexa-followup json\n' + JSON.stringify([{label:'Compare sections',prompt:next}]) + '\n```';
  await page.evaluate(value => {
    (window as any).__MOBILE_CONTINUITY__.emit('outputSnapshot',{channel:'answer',blockId:'answer',text:value.slice(0,-3)});
  }, content);
  await expect(page.locator('[data-timeline-kind="answer"]')).toContainText('All done.');
  await expect(page.locator('pre')).toHaveCount(0);
  await page.evaluate(value => (window as any).__MOBILE_CONTINUITY__.finish(value), content);
  await expect(page.getByTestId('followup-suggestions').getByRole('button',{name:'Compare sections'})).toBeVisible();
  await expect(input).toHaveAttribute('aria-placeholder', next);
  await page.getByRole('button', {name:'Edit draft',exact:true}).click();
  await expectDraft(input, next);
  await expect(input).toBeFocused();
  await input.press('End');
  await page.keyboard.insertText(' Include totals.');
  await expectDraft(input, next + ' Include totals.');
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions.filter((call:any) => call.method === 'chat.start').length)).toBe(1);
});

test('a delayed Stop belongs only to its original mobile chat and leaves the correction draft editable', async ({page}) => {
  await page.setViewportSize({width:320,height:640});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer=1');
  const input = page.getByRole('textbox',{name:'Message',exact:true});
  await input.fill('Check my calendar');
  await page.getByRole('button',{name:'Send',exact:true}).click();
  const stop = page.getByRole('button',{name:'Stop',exact:true});
  await expect(stop).toBeEnabled();
  await page.evaluate(() => { (window as any).__MOBILE_CONTINUITY__.holdStop = true; });
  await input.fill('只标出下周的日期');
  await stop.click();
  await expect(stop).toBeDisabled();
  await expectDraft(input,'只标出下周的日期');
  await page.getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByRole('button',{name:'Previous work',exact:true}).click();
  await expect(page.getByRole('dialog',{name:'Conversation',exact:true})).toHaveCount(0);
  await expect(stop).toHaveCount(0);
  await input.click();
  await input.fill('Other chat draft');
  await expectDraft(input,'Other chat draft');
  await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.rejectStop());
  await expectDraft(input,'Other chat draft');
  await expect(page.getByRole('alert')).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions.filter((a:any)=>a.method==='chat.stop')))
    .toEqual([{method:'chat.stop',params:{conversationId:'created'}}]);
});

test('native phone groups activity once per turn during the run and after reloading history', async ({page}, info) => {
  test.slow();
  await page.setViewportSize({width:360,height:780});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&activity');
  const groups = page.getByTestId('remote-turn-activity');
  const earlierAnswer = page.getByText('第一份报表的合计金额一致。', {exact:true});
  const latestAnswer = page.getByText('第二份报表有三个部分。', {exact:true});
  const approval = page.getByRole('button', {name:'允许本次',exact:true});
  await expect(earlierAnswer).toBeVisible({timeout:45_000});
  await expect(latestAnswer).toBeVisible();
  await expect(approval).toBeVisible();
  const checkCollapsed = async () => {
    await expect(groups).toHaveCount(2);
    await expect(groups.first()).toHaveJSProperty('open', false);
    await expect(groups.last()).toHaveJSProperty('open', false);
    await expect(groups.first().locator(':scope > summary')).toContainText('核对表格里的金额。');
    await expect(groups.last().locator(':scope > summary')).toContainText('读取第二份报表的目录。');
    const steering = page.getByText('请重点核对合计金额。', {exact:true});
    await expect(steering).toBeVisible();
    // The clarification arrived after the first tool call.
    expect(await steering.evaluate(node => Boolean(node.compareDocumentPosition(
      document.querySelector('[data-testid="remote-turn-activity"]')!,
    ) & Node.DOCUMENT_POSITION_PRECEDING))).toBe(true);
    await expect(groups.getByText('请重点核对合计金额。', {exact:true})).toHaveCount(0);
    await expect(earlierAnswer).toBeVisible();
    await expect(latestAnswer).toBeVisible();
    await expect(groups.getByText('第一份报表的合计金额一致。', {exact:true})).toHaveCount(0);
    await expect(groups.getByText('第二份报表有三个部分。', {exact:true})).toHaveCount(0);
  };
  const checkExpansion = async (capture?: string) => {
    for (const [index, expected] of [['first', ['thinking','tool','thinking','tool']], ['last', ['thinking','tool']]] as const) {
      const group = index === 'first' ? groups.first() : groups.last();
      await group.locator(':scope > summary').click();
      const rows = group.locator('[data-timeline-kind]');
      await expect.poll(() => rows.evaluateAll(items => items.map(item => item.getAttribute('data-timeline-kind')))).toEqual(expected);
      const labels = index === 'first'
        ? ['读取第一份报表。', 'read_file', '核对表格里的金额。', 'search_table']
        : ['读取第二份报表的目录。', 'read_section'];
      for (const [i, label] of labels.entries()) await expect(rows.nth(i).getByText(label, {exact:true})).toBeVisible();
      if (capture) await group.screenshot({path:info.outputPath(`${capture}-expanded-${index}.png`)});
      await group.locator(':scope > summary').click();
    }
  };
  await checkCollapsed();
  await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.resetHistoryReads());
  for (let index = 1; index <= 4; index++) {
    const text = `第二份报表有三个部分。 ${index}`;
    await page.evaluate(value => (window as any).__MOBILE_CONTINUITY__.emit('outputSnapshot', {
      channel: 'answer', blockId: 'answer', text: value,
    }), text);
    await expect(page.locator('[data-timeline-kind="answer"]')).toHaveText(`Nexa${text}`);
  }
  // Live output must not regroup, recount or render the persisted answer.
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.historyReads())).toBe(0);
  await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.emit('outputSnapshot', {
    channel: 'answer', blockId: 'answer', text: '第二份报表有三个部分。',
  }));
  await expect(latestAnswer).toBeVisible();
  await page.screenshot({path:info.outputPath('live-activity-and-approval.png')});
  await checkExpansion('live');
  await approval.click();
  await expect(approval).toHaveCount(0);
  await expect(page.getByTestId('remote-run-status')).toContainText('已完成');
  await checkCollapsed();
  await checkExpansion();
  // Completed messages expose a reuse action. Typing must not recreate it for every old turn.
  await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.resetHistoryReads());
  await page.getByRole('textbox').first().pressSequentially('change the input');
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.historyReads())).toBe(0);
  await page.reload();
  await checkCollapsed();
  await page.screenshot({path:info.outputPath('stored-turns.png')});
  await checkExpansion('stored');
});

test('paged tool activity joins live replay only for the same prompt', async ({page}) => {
  for (const owner of ['same','different']) {
    await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&pagedActivity=' + owner);
    const groups = page.getByTestId('remote-turn-activity');
    await expect(groups).toHaveCount(owner === 'same' ? 1 : 2);
    await groups.first().locator(':scope > summary').click();
    await expect(groups.first().getByText('saved_step', {exact:true})).toHaveCount(30);
    if (owner === 'different') {
      await expect(groups.first().getByText('active_step', {exact:true})).toHaveCount(0);
      await groups.last().locator(':scope > summary').click();
    }
    await expect(groups.last().getByText('active_step', {exact:true})).toBeVisible();
  }
});

for (const width of [320, 360, 412, 720]) test(`mobile markdown and charts fit ${width}px`, async ({page}, info) => {
  await page.setViewportSize({width,height:width >= 700 ? 360 : 820});
  await page.goto('/e2e/fixtures/mobile-rendering.html');
  await expect(page.getByTestId('generative-ui')).toBeVisible();
  if (width === 360) {
    const group = page.getByTestId('remote-turn-activity').last();
    await expect(group).toHaveJSProperty('open', false);
    await page.getByRole('tab', {name:'比较与后续计划'}).click();
    await group.locator(':scope > summary').click();
    await group.locator(':scope > summary').click();
    await expect(page.getByRole('tab', {name:'比较与后续计划'})).toHaveAttribute('aria-selected','true');
    await expect(page.getByTestId('generative-ui')).toHaveCount(1);
  }
  await expect(page.getByTestId('mermaid-surface').locator('svg')).toBeVisible();
  expect(await page.locator('.native-chat-content').evaluate(node=>node.scrollWidth-node.clientWidth)).toBeLessThanOrEqual(1);
  expect(await page.locator('.nexa-ui').evaluate(node=>node.scrollWidth-node.clientWidth)).toBeLessThanOrEqual(1);
  const table = page.locator('.prose-chat > div > table').nth(1);
  const widths = await table.evaluate(node => ({table:node.getBoundingClientRect().width, header:node.querySelector('thead')!.getBoundingClientRect().width, row:node.querySelector('tbody tr')!.getBoundingClientRect().width, container:node.parentElement!.clientWidth}));
  expect(Math.abs(widths.table-widths.container)).toBeLessThanOrEqual(1);
  expect(Math.abs(widths.header-widths.table)).toBeLessThanOrEqual(2);
  expect(Math.abs(widths.row-widths.table)).toBeLessThanOrEqual(2);
  const bars = page.locator('.nexa-ui-bar-track');
  expect((await bars.first().boundingBox())!.width).toBeGreaterThan(100);
  const frame=page.getByTestId('html-preview').locator('iframe').contentFrame();
  await expect(frame.getByRole('heading',{name:'HTML 图表'})).toBeVisible();
  expect(await frame.locator('body').evaluate(node=>node.scrollWidth-node.clientWidth)).toBeLessThanOrEqual(1);
  await page.getByTestId('generative-ui').screenshot({path:info.outputPath(`mobile-chart-${width}.png`)});
});


test('a short sent message keeps its bubble compact and its copy button touchable', async ({page, context}) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.setViewportSize({width:390, height:800});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer&media');
  const draft = page.getByRole('textbox', {name:'Message', exact:true});
  await draft.fill('好');
  await page.getByRole('button', {name:'Send', exact:true}).click();
  const message = page.locator('article.remote-message-user').filter({hasText:'好'}).last();
  const copy = message.getByRole('button', {name:'Copy', exact:true});
  await expect(copy).toBeVisible();
  for (const width of [390, 320]) {
    await page.setViewportSize({width,height:800});
    const bounds = await message.evaluate(row => {
      const bubble = (row.querySelector('.remote-user-bubble') ?? row).getBoundingClientRect();
      const content = row.querySelector('.user-markdown')!.getBoundingClientRect();
      const controls = row.querySelector('.remote-user-actions')!.getBoundingClientRect();
      return { width:bubble.width, height:bubble.height, textHeight:content.height,
        edge:row.getBoundingClientRect().right - bubble.right, sameRow:Math.abs(controls.y - bubble.y) };
    });
    expect(bounds.width, JSON.stringify(bounds)).toBeLessThan(60);
    expect(bounds.height - bounds.textHeight).toBeLessThanOrEqual(24);
    expect(bounds.edge).toBeLessThanOrEqual(1);
    expect(bounds.sameRow).toBeLessThan(8);
    const hit = await copy.boundingBox();
    expect(hit!.width).toBeGreaterThanOrEqual(44);
    expect(hit!.height).toBeGreaterThanOrEqual(44);
  }
  await copy.click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe('好');
});

test('phone image and camera attachments appear in chat and survive reloading history', async ({page}) => {
  await page.setViewportSize({width:360,height:780});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer&media');
  await page.getByRole('button',{name:'Attach files',exact:true}).click();
  const image = {name:'photo.png',mimeType:'image/png',buffer:Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=','base64')};
  const picker = page.waitForEvent('filechooser');
  await page.getByRole('button',{name:'Attach image',exact:true}).click();
  await (await picker).setFiles(image);
  await expect(page.locator('.native-plus')).toHaveAttribute('aria-expanded','false');
  await expect(page.getByTestId('remote-draft-files').getByRole('img',{name:'photo.png'})).toBeVisible();
  await page.locator('.native-plus').click();
  const camera = page.locator('input[capture="environment"]');
  await expect(camera).toHaveAttribute('accept','image/*');
  const capture = page.waitForEvent('filechooser');
  await page.getByRole('button',{name:'Camera',exact:true}).click();
  await (await capture).setFiles({...image,name:'camera.png'});
  await page.getByRole('textbox',{name:'Message',exact:true}).fill('Photo');
  await page.getByRole('button',{name:'Send',exact:true}).click();
  for (const name of ['photo.png','camera.png']) {
    const thumbnail=page.locator('article.remote-message-user').getByRole('img',{name,exact:true});
    await expect(thumbnail).toBeVisible();
    await expect.poll(()=>thumbnail.evaluate((node:HTMLImageElement)=>node.naturalWidth)).toBeGreaterThan(0);
  }
  await page.reload();
  const restored=page.locator('article.remote-message-user').getByRole('img',{name:'photo.png',exact:true});
  await expect(restored).toBeVisible();
  await restored.click();
  await expect(page.getByTestId('image-lightbox')).toBeVisible();
});

const fieldPhoto = 'Photo-1730000000000.png';
const fieldHash = '62439026688e1c3693767c6bbe3763b232867f9f111f2f35e00f912b480ce149';
const originalLink = '![Camera](' + fieldHash + '-' + fieldPhoto + ')';
const pngData = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';

async function openFieldNote(page: Page) {
  await page.getByRole('button', {name:'Conversation', exact:true}).click();
  await page.getByRole('button', {name:'Meeting notes', exact:true}).click();
  return page.getByRole('dialog', {name:'Meeting notes'});
}

async function restoreComputerFieldNote(page: Page, text: string) {
  await page.setViewportSize({width:360,height:780});
  await page.addInitScript(note => localStorage.setItem('nexa.meeting.' + JSON.stringify(['mobile-fixture','']),note), text);
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer&field-note=computer');
}

test('field note saves a sibling link and opens its verified Inbox image from the sent phone message', async ({page}) => {
  await page.setViewportSize({width:360,height:780});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer&field-note=phone');
  const note = await openFieldNote(page);
  await note.getByRole('textbox', { name: 'Live record' }).fill('Plant observation');
  await note.locator('.mobile-field-camera input').setInputFiles({
    name:'original.png', mimeType:'image/png', buffer:Buffer.from(pngData,'base64'),
  });
  await expect(note.getByRole('textbox', { name: 'Live record' })).toHaveValue(/!\[Camera\]\(Inbox\/[a-f0-9]{64}-Photo-\d+\.png\)/);
  const path: string = await page.evaluate(() => (window as any).__FIELD_NOTES__.saved[0].path);
  const basename = path.split('/').pop()!;
  const original = await note.getByRole('textbox', { name: 'Live record' }).inputValue();
  const savedMarkdown = original.replace(']('+path+')', ']('+basename+')');
  await note.getByRole('button', {name:'Save',exact:true}).click();
  await expect(note.getByRole('status')).toContainText('.md');
  expect(await page.evaluate(() => (window as any).__FIELD_NOTES__.saved[1].content)).toBe(savedMarkdown);
  await page.reload();
  await openFieldNote(page);
  await expect(note.getByRole('textbox', { name: 'Live record' })).toHaveValue(original);
  // Old plain-text drafts contain the same sibling link as an exported .md.
  await note.getByRole('textbox', { name: 'Live record' }).fill(savedMarkdown);
  await note.getByRole('button', {name:'Continue in chat'}).click();
  const message = page.getByRole('textbox', {name:'Message',exact:true});
  await expectDraft(message, original);
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions.some((a:any) => a.method === 'chat.start'))).toBe(false);
  const changed = path.replace(fieldHash, 'b'.repeat(64));
  const examples = ['![Old capture]('+basename+')', '![Changed]('+changed+')', '![Network](https://example.org/image.png)', '![Other](Inbox/other.png)', ''].join('\n');
  await message.focus();
  await message.press('Control+Home');
  await message.evaluate((element, text) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData('text/plain', text);
    element.dispatchEvent(new ClipboardEvent('paste', {clipboardData, bubbles:true, cancelable:true}));
  }, examples);
  await expectDraft(message, examples + original);
  await page.getByRole('button', {name:'Send',exact:true}).click();
  const sent = page.locator('article.remote-message-user');
  await expect(sent.getByText('Network',{exact:true})).toBeVisible();
  await expect(sent.getByText('Other',{exact:true})).toBeVisible();
  await expect(sent.getByRole('button',{name:/Preview (Network|Other)/})).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__FIELD_NOTES__.reads)).toEqual([]);
  await sent.getByRole('button',{name:'Preview Changed',exact:true}).click();
  await expect(sent.getByRole('alert')).toContainText('The file changed');
  await expect(sent.locator('img')).toHaveCount(0);
  for (const label of ['Camera','Old capture']) {
    await sent.getByRole('button',{name:'Preview '+label,exact:true}).click();
    const image = sent.getByRole('img',{name:label,exact:true});
    await expect.poll(() => image.evaluate((node:HTMLImageElement) => node.naturalWidth)).toBe(1);
    await image.click();
    await expect(page.getByTestId('image-lightbox')).toBeVisible();
    await page.getByTestId('image-lightbox').getByRole('button',{name:'Close',exact:true}).click();
  }
  expect(await page.evaluate(() => (window as any).__FIELD_NOTES__.reads)).toEqual([
    {path:changed,expectedHash:'b'.repeat(64)}, {path,expectedHash:fieldHash}, {path,expectedHash:fieldHash},
  ]);
});

test('field note brings phone photo bytes into a computer draft for editing and explicit send', async ({page}) => {
  const unrelated = '![external](https://example.org/Photo-1.png) and `![example](Photo-2.jpg)`';
  await restoreComputerFieldNote(page, ['Look at the leaf.', originalLink, originalLink.replace('](','](Inbox/'), unrelated].join('\n'));
  const message = page.getByRole('textbox', {name:'Message',exact:true});
  await message.fill('My introduction');
  await page.getByRole('button',{name:'Attach files',exact:true}).click();
  await page.locator('.composer-options input[type=file]').first().setInputFiles({
    name:'earlier.png', mimeType:'image/png',
    buffer:Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGP4z8Dwn4EBAAj+Af9IxWaQAAAAAElFTkSuQmCC','base64'),
  });
  const remove = page.getByRole('button', {name:'Remove attachment', exact:true});
  await expect(remove).toHaveCount(1);
  const note = await openFieldNote(page);
  await note.getByRole('button', {name:'Create summary'}).click();
  await expectDraft(message, /My introduction[\s\S]+Look at the leaf\./);
  await expectDraft(message, /Camera \(Photo-1730000000000\.png\)\nCamera \(Photo-1730000000000\.png\)/);
  await expectDraft(message, /!\[external\]\(https:\/\/example.org\/Photo-1.png\) and `!\[example\]\(Photo-2.jpg\)`/);
  await expect(remove).toHaveCount(2);
  const fieldAttachment = page.getByTestId('remote-draft-files').locator('.remote-draft-file').filter({hasText:fieldPhoto});
  const preview = fieldAttachment.locator('img');
  await expect(preview).toBeVisible();
  await expect.poll(() => preview.evaluate((image: HTMLImageElement) => [image.naturalWidth, image.naturalHeight])).toEqual([1, 1]);
  const previewBytes = await preview.evaluate(async (image: HTMLImageElement) => {
    const response = await fetch(image.currentSrc);
    return Array.from(new Uint8Array(await response.arrayBuffer()));
  });
  expect(Buffer.from(previewBytes).toString('base64')).toBe(pngData);
  expect(await page.evaluate(() => (window as any).__FIELD_NOTES__.reads)).toEqual([{path:'Inbox/'+fieldHash+'-'+fieldPhoto, expectedHash:fieldHash}]);
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions.filter((a:any) => a.method === 'chat.start' || a.method.startsWith('files.')))).toEqual([]);
  await remove.first().click();
  await expect(remove).toHaveCount(1);
  const finalPrompt = 'Final user-approved prompt\n![Typed remote capture](Inbox/'+fieldHash+'-'+fieldPhoto+')';
  await message.fill(finalPrompt);
  await page.getByRole('button',{name:'Send',exact:true}).click();
  await expect.poll(() => page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions.find((a:any) => a.method === 'chat.start')?.params)).toMatchObject({
    message:finalPrompt,
    attachments:[{originalName:fieldPhoto,mediaType:'image/png',base64Data:pngData}],
  });
  const sent = page.locator('article.remote-message-user');
  await expect(sent.getByText('Typed remote capture',{exact:true})).toBeVisible();
  await expect(sent.getByRole('button',{name:'Preview Typed remote capture'})).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__FIELD_NOTES__.reads)).toHaveLength(1);
});

test('field note keeps its source on read failure and discards a late photo after switching chats', async ({page}) => {
  await restoreComputerFieldNote(page, originalLink);
  const note = await openFieldNote(page);
  await page.evaluate(() => { (window as any).__FIELD_NOTES__.fail = true; });
  const insert = note.getByRole('button', {name:'Continue in chat',exact:true});
  await insert.click();
  await expect(note.getByRole('alert')).toContainText('Phone photo is missing');
  await expect(note.getByRole('textbox', { name: 'Live record' })).toHaveValue(originalLink);
  await page.evaluate(() => { const field = (window as any).__FIELD_NOTES__; field.fail = false; field.hold = true; });
  await insert.click();
  await expect.poll(() => page.evaluate(() => (window as any).__FIELD_NOTES__.reads.length)).toBe(2);
  await note.getByRole('button',{name:'Close',exact:true}).click();
  await page.getByRole('button', {name:'Conversation',exact:true}).click();
  await page.getByRole('button', {name:'Previous work',exact:true}).click();
  await page.evaluate(() => (window as any).__FIELD_NOTES__.release());
  await expectDraft(page.getByRole('textbox',{name:'Message',exact:true}), '');
  await page.getByRole('button',{name:'Attach files',exact:true}).click();
  await expect(page.getByRole('button',{name:'Remove attachment'})).toHaveCount(0);
  expect(await page.evaluate(() => localStorage.getItem('nexa.meeting.'+JSON.stringify(['mobile-fixture',''])))).toBe(originalLink);
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions.some((a:any) => a.method === 'chat.start' || a.method.startsWith('files.')))).toBe(false);
});

test('long phone history keeps offscreen turns out of the DOM and scrolls to the final answer', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await page.goto('/e2e/fixtures/mobile-rendering.html?long=1');
  await expect(page.locator('[data-message-id="history-0"]')).toBeVisible();
  expect(await page.locator('[data-message-id]').count()).toBeLessThan(32);
  const scroll = page.locator('.native-chat-content');
  await scroll.evaluate(element => { element.scrollTop = element.scrollHeight; });
  await expect(page.locator('[data-message-id="final"]')).toBeVisible();
  await expect(page.locator('[data-message-id="history-0"]')).toHaveCount(0);
});

test('a large scrolling screenshot is prepared locally, stays readable and fits the wire limit', async ({ page }) => {
  await page.setViewportSize({width: 360, height: 730});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer');
  await page.getByRole('textbox',{name:'Message',exact:true}).fill('Review the screenshot');
  await page.locator('.native-plus').click();
  const files = page.getByTestId('remote-draft-files');
  const size = await page.locator('.composer-options input[type=file]').first().evaluate(async field => {
    // A valid image with high-entropy content, long enough to exercise the real canvas encoder.
    const canvas = document.createElement('canvas');
    canvas.width = 720; canvas.height = 14400;
    const context = canvas.getContext('2d')!;
    const pixels = context.createImageData(720, 360);
    for (let i = 0; i < pixels.data.length; i += 4) {
      pixels.data[i] = Math.random() * 255;
      pixels.data[i + 1] = Math.random() * 255;
      pixels.data[i + 3] = 255;
    }
    for (let row = 0; row < 40; row++) context.putImageData(pixels, 0, row * 360);
    const png = await new Promise<Blob>(resolve => canvas.toBlob(blob => resolve(blob!), 'image/png'));
    canvas.width = canvas.height = 0;
    // Hold the encoder so the test also exercises the slow-device state.
    const encode = HTMLCanvasElement.prototype.toBlob;
    const resume = new Promise<void>(resolve => { (window as any).__resumeEncoding = resolve; });
    HTMLCanvasElement.prototype.toBlob = function (...args) {
      HTMLCanvasElement.prototype.toBlob = encode;
      void resume.then(() => encode.apply(this, args));
    };
    const transfer = new DataTransfer();
    transfer.items.add(new File([png], 'scroll.png', {type:'image/png'}));
    (field as HTMLInputElement).files = transfer.files;
    field.dispatchEvent(new Event('change',{bubbles:true}));
    return png.size;
  });
  expect(size).toBeGreaterThan(8 * 1024 * 1024);
  await expect(page.locator('.native-plus')).toHaveAttribute('aria-expanded','false');
  await expect(files.getByRole('status')).toContainText('scroll.png');
  await expect(page.getByRole('button',{name:'Send',exact:true})).toBeDisabled();
  // The encoder may finish after the user has already moved to another chat.
  await page.getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByRole('button',{name:'Previous work',exact:true}).click();
  await expect(page.getByRole('dialog',{name:'Conversation',exact:true})).not.toBeVisible();
  await expect(files).toHaveCount(0);
  await page.evaluate(() => (window as any).__resumeEncoding());
  await page.getByRole('textbox',{name:'Message',exact:true}).fill('Separate draft');
  await expect(files).toHaveCount(0);
  await page.getByRole('button',{name:'New conversation',exact:true}).click();
  await expectDraft(page.getByRole('textbox',{name:'Message',exact:true}), 'Review the screenshot');
  await expect(files).toContainText('Compressed');
  const image = files.getByRole('img', {name:'scroll.jpg'});
  await expect.poll(() => image.evaluate((img:HTMLImageElement) => img.naturalHeight / img.naturalWidth)).toBeCloseTo(20,1);
  await image.click();
  const preview = page.getByTestId('image-lightbox');
  await expect.poll(() => preview.getByRole('img').evaluate(img => img.getBoundingClientRect().width)).toBeGreaterThan(280);
  await preview.getByRole('button',{name:'Close'}).click();
  await page.getByRole('button',{name:'Send',exact:true}).click();
  await expect(files).toHaveCount(0);
  const sent = await page.evaluate(() => {
    const [item] = (window as any).__MOBILE_CONTINUITY__.actions.find((action:any) => action.method === 'chat.start').params.attachments;
    return {name:item.originalName, type:item.mediaType, bytes:atob(item.base64Data).length};
  });
  expect(sent).toMatchObject({name:'scroll.jpg', type:'image/jpeg'});
  expect(sent.bytes).toBeGreaterThan(0);
  expect(sent.bytes).toBeLessThanOrEqual(8 * 1024 * 1024);
});

test('phone draft attachments are independent of the menu and stay editable after a failed selection', async ({ page }) => {
  await page.setViewportSize({width:320, height:458});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer');
  const input = page.getByRole('textbox',{name:'Message',exact:true});
  const files = page.getByTestId('remote-draft-files');
  const plus = page.locator('.native-plus');
  await input.fill('Please review');
  // The lazy editor replaces the initial textarea. Dispatch to the mounted
  // editor so the synthetic clipboard event reaches the form's paste handler.
  await expect(input).toHaveAttribute('contenteditable', 'true');
  await input.evaluate(node => {
    const clipboardData = new DataTransfer();
    clipboardData.items.add(new File(['A'], 'draft.txt', {type:'text/plain'}));
    node.dispatchEvent(new ClipboardEvent('paste',{clipboardData,bubbles:true,cancelable:true}));
  });
  await expect(files).toContainText('draft.txt');
  await plus.click();
  const menu = page.locator('#remote-composer-options');
  await expect(menu).toBeInViewport({ratio:1});
  await page.keyboard.press('Escape');
  await expect(plus).toBeFocused();
  await plus.click();
  await menu.locator('input[type=file]').first().setInputFiles({name:'bad.exe',mimeType:'application/octet-stream',buffer:Buffer.from('A')});
  await expect(files.getByRole('alert')).toContainText('bad.exe');
  await expect(plus).toHaveAttribute('aria-expanded','false');
  await expect(files).toContainText('draft.txt');
  await files.getByRole('button',{name:'Close'}).click();
  await files.getByRole('button',{name:'Remove attachment'}).click();
  await expect(files).toHaveCount(0);
  await expectDraft(input, 'Please review');
});
