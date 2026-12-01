import { test, expect } from '@playwright/test';
const base = () =>
  process.env.PLAYWRIGHT_TEST_BASE_URL + 'e2e/fixtures/field-practice.html';
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale', 'en'));
});
test('field order is durable offline, then requires explicit review before exporting', async ({
  page,
  context,
}) => {
  await page.goto(base());
  await page.getByRole('button', { name: 'Field work orders' }).click();
  await page.getByRole('combobox', { name: 'Field to collect' }).click();
  await page.getByRole('option', { name: 'Serial' }).click();
  await page.getByRole('button', { name: 'Find empty cells' }).click();
  await page.getByRole('button', { name: /Copy to phone/ }).click();
  await expect(page.getByRole('status')).toHaveText('Sent');
  await page.goto(base() + '#phone');
  await page.reload();
  await page.getByText('Field work orders', { exact: true }).click();
  await page.getByRole('button', { name: 'Check assigned orders' }).click();
  await page.getByRole('button', { name: /Save offline/ }).click();
  await context.setOffline(true);
  await page.getByRole('textbox', { name: 'Serial' }).fill('SX-212');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('Saved on this phone')).toBeVisible();
  await page
    .getByRole('button', { name: 'Send saved answers to computer' })
    .click();
  await expect(page.getByRole('alert')).toContainText('offline');
  await context.setOffline(false);
  await page.reload();
  await page.getByText('Field work orders', { exact: true }).click();
  await page.getByRole('button', { name: /Assets.xlsx/ }).click();
  await expect(page.getByRole('textbox', { name: 'Serial' })).toHaveValue(
    'SX-212',
  );
  await page
    .getByRole('button', { name: 'Send saved answers to computer' })
    .click();
  await expect(page.getByText('Sent', { exact: true })).toBeVisible();
  await page.goto(base() + '#desktop');
  await page.reload();
  await page.getByRole('button', { name: 'Field work orders' }).click();
  await page.getByRole('button', { name: 'Review returned answers' }).click();
  const exportButton = page.getByRole('button', {
    name: /Export reviewed workbook/,
  });
  await expect(exportButton).toBeDisabled();
  await page.getByRole('checkbox', { name: /SX-212/ }).check();
  await page.evaluate(() =>
    localStorage.setItem('fixture.workbookHash', 'b'.repeat(64)),
  );
  await exportButton.click();
  await expect(page.getByRole('alert')).toHaveText(
    'The workbook changed. Review it again before exporting.',
  );
  await expect(exportButton).toHaveCount(0);
  await page.getByRole('button', { name: 'Review returned answers' }).click();
  await expect(exportButton).toBeDisabled();
  await page.getByRole('checkbox', { name: /SX-212/ }).check();
  await exportButton.click();
  await expect(page.getByRole('status')).toHaveText('draft.xlsx');
  expect(
    await page.evaluate(() =>
      JSON.parse(localStorage.getItem('fixture.approved')!),
    ),
  ).toEqual(['A']);
});
test('author from a host receipt, retry a wrong exception choice, reopen the saved exercise', async ({
  page,
}) => {
  await page.goto(base() + '#lesson');
  await page.getByRole('button', { name: 'Handoff practice' }).click();
  await page
    .getByRole('button', { name: /Build from completed actions/ })
    .click();
  await page.getByLabel('Practice title').fill('Returns practice');
  await page.getByRole('checkbox', { name: /Archive record/ }).check();
  const forms = page.getByLabel('Situation or instruction');
  await forms.nth(0).fill('A settled invoice');
  await forms.nth(1).fill('The invoice was refunded');
  for (const [label, values] of [
    ['Correct action or value', ['Archive', 'Reverse']],
    ['Alternative action', ['Delete', 'Pay']],
    ['Feedback after a mistake', ['Keep the invoice', 'Record the refund']],
    ['Business record field', ['Status', 'Status']],
    ['Value written by this action', ['Settled', 'Refunded']],
  ] as const) {
    for (let i = 0; i < 2; i++)
      await page.getByLabel(label).nth(i).fill(values[i]);
  }
  await page.getByLabel('Normal target record').fill('Status=Settled');
  await page.getByLabel('Exception target record').fill('Status=Refunded');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await page
    .getByRole('button', { name: 'Exception case', exact: true })
    .click();
  const foreignRequests: string[] = [];
  page.on('request', (request) => {
    if (new URL(request.url()).origin !== new URL(base()).origin)
      foreignRequests.push(request.url());
  });
  await page.getByRole('button', { name: 'Pay', exact: true }).click();
  await expect(page.getByText('Record the refund')).toBeVisible();
  await page.getByRole('button', { name: 'Reverse', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Business record matches' }),
  ).toBeVisible();
  await expect(
    page.getByRole('cell', { name: 'Refunded', exact: true }),
  ).toBeVisible();
  await expect(page.getByRole('status')).toContainText(
    'First difference at step 1',
  );
  await page
    .getByRole('button', { name: 'Export practice', exact: true })
    .click();
  const exported = await page.evaluate(() =>
    localStorage.getItem('fixture.training-export'),
  );
  expect(exported).toBeTruthy();
  expect(exported).not.toContain('secret-for-training-test');
  await page
    .getByLabel('Import practice file')
    .setInputFiles({
      name: 'Lesson.json',
      mimeType: 'application/json',
      buffer: Buffer.from(exported!),
    });
  await expect(
    page.getByRole('heading', { name: 'A settled invoice' }),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Archive', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Business record matches' }),
  ).toBeVisible();
  expect(foreignRequests).toEqual([]);
  await page.reload();
  await page.getByRole('button', { name: 'Handoff practice' }).click();
  await page
    .getByRole('button', { name: /Returns practice/ })
    .first()
    .click();
  await page.getByRole('button', { name: 'Archive', exact: true }).click();
  await expect(page.getByRole('status')).toContainText('0 mistakes');
});
