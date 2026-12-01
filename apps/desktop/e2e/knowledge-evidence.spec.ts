import { selectControl } from './select-control';
import { expect, test } from '@playwright/test';

test('practice opens targeted search only for a reversal, hides rule identity until voting and checks a cited answer', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale','en'));
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=practice');
  await page.getByText('Compare two pricing plans').click();
  const comparison=page.getByTestId('decision-comparison');
  await comparison.getByLabel('Usage unit').fill('GB');
  await comparison.getByRole('checkbox').check();
  for (const [label,value] of [
    ['A · fixed charge','1000'],['A · price per unit','2'],['B · fixed charge','300'],
    ['B · price per unit','4'],['Minimum expected usage','400'],['Maximum expected usage','500'],
  ]) await comparison.getByLabel(label).fill(value);
  await expect(comparison).toContainText('A costs less throughout this range.');
  await expect(comparison.getByRole('button')).toHaveCount(0);
  await comparison.getByLabel('Minimum expected usage').fill('300');
  await expect(comparison).toContainText('Equal price at 350 GB.');
  await comparison.getByRole('textbox').last().fill('July usage');
  await comparison.getByRole('button').click();
  await expect(page.getByTestId('targeted-search')).toHaveText('July usage');

  await page.getByText('Test this rule on previous tasks').click();
  await selectControl(page.getByRole('combobox'), 'model');
  await page.getByRole('checkbox',{name:/Weekly report/}).check();
  await page.getByRole('button', {name:'Compare answers (2 model calls)'}).click();
  await expect(page.getByText('Short answer')).toBeVisible();
  await expect(page.getByText('With rule', {exact:false})).toHaveCount(0);
  await page.getByRole('button',{name:'No preference'}).click();
  await expect(page.getByText(/^[AB] With rule$/)).toBeVisible();
  await page.getByRole('button',{name:'Open historical evidence'}).click();
  const reader=page.getByTestId('evidence-reader');
  await reader.getByText('Rehearse this passage').click();
  await selectControl(reader.getByRole('combobox'), 'model');
  await reader.getByText('Compare with another passage').click();
  await selectControl(reader.getByRole('combobox').nth(1), 'collection');
  const other = reader.getByRole('combobox',{name:'Compare with another passage'});
  await other.click();
  await page.getByRole('option',{name:/Trial population/}).click();
  await reader.getByRole('button',{name:'Generate three questions'}).click();
  await reader.getByLabel('Your answer').fill('500 yuan');
  await reader.getByRole('button',{name:'Review my answer'}).click();
  await expect(reader).toContainText('Later limits are unknown');
  await expect(reader.locator('blockquote')).toHaveText(['500 yuan','New users only.']);
  await reader.getByRole('button',{name:'Next question'}).click();
  await expect(reader).toContainText('2/3 · Which period?');
  await page.evaluate(() => { (window as any).__failEvidence=true; });
  await reader.getByRole('button',{name:'Continue in chat or voice'}).click();
  await expect(reader.getByRole('alert')).toContainText('Context temporarily unavailable');
  await page.evaluate(() => { (window as any).__failEvidence=false; });
  await reader.getByRole('button',{name:'Continue in chat or voice'}).click();
  await expect(page.getByTestId('practice-chat')).toContainText('"rehearsalConnectionId":"model"');
  await expect(page.getByTestId('practice-chat')).toContainText('Original limit: 500 yuan.');
  await expect(page.getByTestId('practice-chat')).toContainText('"rehearsalComparison"');
});

test('DOCX citations retain native paragraph identity when empty paragraphs are omitted', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale','en'));
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=docx');
  const paragraphs=page.getByTestId('file-preview-structured-document').locator('article p');
  await expect(paragraphs).toHaveCount(2);
  await expect(paragraphs.nth(0)).toHaveAttribute('data-evidence-anchor','true');
  await expect(paragraphs.nth(1)).not.toHaveAttribute('data-evidence-anchor','true');
});

test('DOCX citations highlight the native data row and its copied header context', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale','en'));
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=docx&table=1');
  await expect(page.locator('[data-docx-table="2"] [data-docx-row="2"]')).toHaveAttribute('data-evidence-anchor','true');
  await expect(page.locator('[data-docx-table="2"] [data-docx-row="1"]')).toHaveAttribute('data-evidence-context-anchor','true');
});

test('citations expose read failures, recover on retry and fit a small viewport', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale', 'en'));
  await page.setViewportSize({ width: 280, height: 240 });
  await page.goto('/e2e/fixtures/knowledge-evidence.html');
  const citation = page.getByRole('button', { name: 'Read citation' });
  await citation.click();
  await expect(page.getByRole('alert')).toContainText('Temporary evidence read failure');
  await page.getByRole('button', { name: 'Retry' }).click();
  const popup = page.getByRole('dialog');
  await expect(popup).toContainText('Evidence restored');
  await expect(popup).toContainText('Page 2 · extracted lines 7–9');
  const bounds = await popup.boundingBox();
  expect(bounds).not.toBeNull();
  expect(bounds!.x).toBeGreaterThanOrEqual(0);
  expect(bounds!.y).toBeGreaterThanOrEqual(0);
  expect(bounds!.x + bounds!.width).toBeLessThanOrEqual(280);
  expect(bounds!.y + bounds!.height).toBeLessThanOrEqual(240);
  await page.keyboard.press('Escape');
  await expect(popup).toHaveCount(0);
  await expect(citation).toBeFocused();
});

test('historical reader preserves original text, rejects late sections and opens current files without old anchors', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale', 'en'));
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=reader');
  await page.getByRole('button', {name:'Open historical evidence'}).click();
  const reader = page.getByTestId('evidence-reader');
  await expect(reader.getByTestId('selected-evidence-block')).toContainText('Original limit: 500 yuan.');
  await reader.getByRole('button', {name:'Slow section'}).click();
  await expect.poll(() => page.evaluate(() => typeof (window as any).__resolveSlow)).toBe('function');
  await reader.getByRole('button', {name:'Fast section'}).click();
  await expect(reader.getByTestId('selected-evidence-block')).toContainText('Evidence section fast');
  await page.evaluate(() => (window as any).__resolveSlow());
  await expect(reader.getByTestId('selected-evidence-block')).toContainText('Evidence section fast');
  await reader.getByRole('button', {name:'More sections'}).click();
  await reader.getByRole('button', {name:'Appendix'}).click();
  await expect(reader.getByTestId('selected-evidence-block')).toContainText('Evidence section appendix');
  await page.screenshot({path:'.artifacts/knowledge-reader-final.png',fullPage:true});
  await reader.getByRole('button', {name:'Open current source'}).click();
  await expect(reader).toHaveCount(0);
  await expect(page.getByTestId('opened-position')).toContainText('current-file-without-historical-anchor');
});

test('evidence context errors remain recoverable', async ({ page }) => {
  await page.addInitScript(() => { localStorage.setItem('nexa-locale', 'en'); (window as any).__failEvidence=true; });
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=reader');
  await page.getByRole('button', {name:'Open historical evidence'}).click();
  await expect(page.getByRole('alert')).toContainText('Context temporarily unavailable');
  await page.evaluate(() => { (window as any).__failEvidence=false; });
  await page.getByRole('button', {name:'Retry'}).click();
  await expect(page.getByTestId('selected-evidence-block')).toContainText('500 yuan');
});

test('multi-page extracted evidence explains its location limit and opens without a false PDF page', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale', 'en'));
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=reader&extracted=1');
  await page.getByRole('button', {name:'Open historical evidence'}).click();
  const reader=page.getByTestId('evidence-reader');
  await expect(reader.getByText('Extracted text; an exact source location is unavailable.', {exact:true})).toBeVisible();
  await reader.getByRole('button', {name:'Open current source'}).click();
  await expect(page.getByTestId('opened-position')).toContainText('"kind":"extracted"');
  await expect(page.getByTestId('opened-position')).not.toContainText('"page":');
});


test('workbook evidence locates actual cell coordinates when the used range starts at B3', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale', 'en'));
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=workbook');
  const selected=page.locator('[data-cell-address="C4"]');
  await expect(selected).toHaveAttribute('data-evidence-anchor','true');
  await expect(selected).toContainText('17');
  await expect(page.locator('[data-cell-address="B3"]')).toContainText('金额(元)');
  await expect(page.locator('[data-cell-address="B3"]')).toHaveAttribute('data-evidence-context-anchor','true');
  await expect(page.locator('[data-cell-address="C3"]')).toHaveAttribute('data-evidence-context-anchor','true');
  await expect(page.locator('[data-cell-address="A1"]')).toHaveCount(0);
  await page.screenshot({path:'.artifacts/knowledge-sheet-anchor.png',fullPage:true});
});

test('research saves a comparison, reviews cited evidence and restores stale state after remount', async ({page}) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale','en');
    let stored:any=null;
    (window as any).__TAURI_INTERNALS__={invoke:async(command:string,args:any={})=>{
      if(command==='list_research_sets')return stored ? [stored.summary] : [];
      if(command==='create_research_set') {
        stored={summary:{id:'research-one',title:args.input.title,revision:1,updatedAt:'2026-10-03'},questions:args.input.questions,documents:[{reference:args.input.documents[0],title:'Evidence restored',path:'C:/notes/report.md',cells:[{questionIndex:0,reviewState:'pending',stale:false,note:'',evidence:[]}]}]};
      }
      if(command==='refresh_research_set') {
        stored.summary.revision++;
        const doc=stored.documents[0];
        const updated=Boolean((window as any).__fixtureChanged);
        doc.reference={...doc.reference,revision:updated?'revision-2026-10':'revision-2026-09',status:'current'};
        doc.cells[0]={...doc.cells[0],reviewState:'needs_review',stale:false,evidence:[{chunkId:'old',documentId:'fixture-doc',sourceId:'fixture-source',sourceName:'Reports',documentPath:doc.path,documentTitle:doc.title,content:updated?'Updated limit: 600 yuan.':'Original limit: 500 yuan.',score:0.8,headingPath:[],highlights:[],evidenceRef:doc.reference}]};
        (window as any).__fixtureChanged=false;
      }
      if(command==='review_research_cell') {
        if(args.input.expectedRevision!==stored.summary.revision)throw new Error('Concurrent change');
        stored.summary.revision++;stored.documents[0].cells[0].reviewState=args.input.reviewState;stored.documents[0].cells[0].note=args.input.note;
      }
      if(command==='get_research_set' && (window as any).__fixtureChanged)stored.documents[0].cells[0].stale=true;
      if(command==='delete_research_set'){stored=null;return null;}
      return structuredClone(stored);
    }};
  });
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=research');
  const workspace=page.getByTestId('research-workspace');
  await workspace.locator('summary').click();
  await workspace.getByRole('checkbox',{name:'Evidence restored Reports'}).check();
  await workspace.getByRole('textbox',{name:'Research name'}).fill('Expense policy comparison');
  await workspace.getByRole('textbox',{name:'Questions (one per line, up to 6)'}).fill('What is the limit?');
  await workspace.getByRole('button',{name:'Save research set'}).click();
  await expect(workspace.getByText('Pending search',{exact:true})).toBeVisible();
  await workspace.getByRole('button',{name:'Refresh / continue'}).click();
  await expect(workspace.getByRole('button',{name:'Original limit: 500 yuan.'})).toBeVisible();
  await workspace.getByRole('button',{name:'Original limit: 500 yuan.'}).click();
  await expect(page.getByTestId('research-opened')).toContainText('revision-2026-09');
  await workspace.getByRole('button',{name:'Review',exact:true}).click();
  const dialog=page.getByRole('dialog');
  await dialog.getByRole('textbox',{name:'Your conclusion / notes'}).fill('Limit confirmed at 500 yuan.');
  await selectControl(dialog.getByRole('combobox',{name:'Review'}), 'supported');
  await dialog.getByRole('button',{name:'Save',exact:true}).click();
  await expect(workspace.getByText('Supported (reviewed)',{exact:true})).toBeVisible();
  await page.evaluate(()=>{(window as any).__fixtureChanged=true;});
  await page.getByRole('button',{name:'Toggle workspace'}).click();
  await page.getByRole('button',{name:'Toggle workspace'}).click();
  await workspace.locator('summary').click();
  await expect(workspace.getByText('Evidence changed — refresh required',{exact:true})).toBeVisible();
  await expect(workspace.getByRole('button',{name:'Review',exact:true})).toBeDisabled();
  await workspace.getByRole('button',{name:'Refresh / continue'}).click();
  await expect(workspace.getByRole('button',{name:'Updated limit: 600 yuan.'})).toBeVisible();
  await expect(workspace.getByText('Needs review',{exact:true})).toBeVisible();
  await page.screenshot({path:'.artifacts/knowledge-research-final.png',fullPage:true});
});

test('direct file links open the original path and pass a hash-bound line range', async ({ page }) => {
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=file-links');
  await page.getByRole('button', { name: /Budget/ }).click();
  const target = page.getByTestId('file-link-target');
  await expect(target).toHaveText(JSON.stringify({
    path: 'C:/notes/cost #%.md',
    position: { expectedHash: 'b'.repeat(64), locator: { kind: 'text', lineStart: 2, lineEnd: 4 } },
  }));
  await page.getByRole('button', { name: 'old.md' }).click();
  await expect(target).toHaveText(JSON.stringify({ path: '/tmp/old.md' }));
  await page.getByRole('button', { name: 'PDF p. 3' }).click();
  await expect(target).toHaveText(JSON.stringify({
    path: '/tmp/report.pdf', position: { expectedHash: 'b'.repeat(64), locator: { kind: 'pdf', page: 3 } },
  }));
});

test('offline citations only open in the phone preview that owns their private address', async ({page}) => {
  const link=page.getByRole('button',{name:'Offline field report'});
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=file-links');
  await expect(page.getByText('Offline field report')).toBeVisible();
  await expect(link).toHaveCount(0);
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=file-links&pocket');
  await link.click();
  await expect(page.getByTestId('file-link-target')).toHaveText(JSON.stringify({path:'pocket://9ca477bd-8cc8-42b9-b345-cd8cb7145a96/Field Report.txt'}));
});

test('structured PDF preview highlights only the cited extracted lines', async ({ page }) => {
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=pdf-lines');
  const selected = page.locator('[data-evidence-anchor="true"]');
  await expect(selected).toHaveCount(1);
  await expect(selected).toHaveAttribute('data-pdf-line', '7');
  await expect(selected).toHaveText('selected\nafter');
  const dense = page.locator('[data-preview-page="1"] p');
  await expect(dense).toContainText('row 512');
  await expect(dense.locator('span')).toHaveCount(1);
  await page.getByRole('button', { name: 'Clear citation' }).click();
  await expect(page.locator('[data-pdf-line]')).toHaveCount(0);
  await expect(dense.locator('span')).toHaveCount(1);
});

test('phone PDF citations fall back to the original page when native text is missing or clipped', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale', 'en'));
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=pdf-lines&remote=1');
  await page.getByRole('button', { name: 'Open page 2', exact: true }).click();
  await expect(page.locator('[data-evidence-anchor="true"]')).toHaveText('selected');
  await expect(page.locator('iframe')).toHaveCount(0);
  await page.getByRole('button', { name: 'Close', exact: true }).click();
  for (const number of [3, 4, 81]) {
    await page.getByRole('button', { name: `Open page ${number}`, exact: true }).click();
    await expect(page.locator('iframe[title="Report"]')).toHaveAttribute('src', new RegExp(`#page=${number}$`));
    await page.getByRole('button', { name: 'Close', exact: true }).click();
  }
});

test('focused PowerPoint previews retain the original slide number and speaker notes', async ({ page }) => {
  await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=slide');
  const selected = page.locator('[data-evidence-anchor="true"]');
  await expect(selected).toHaveAttribute('data-preview-page', '91');
  await expect(selected.getByText('Quarterly totals')).toBeVisible();
  await expect(selected.getByText('Revenue excludes tax')).toBeVisible();
});
