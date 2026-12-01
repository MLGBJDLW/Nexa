import { expect, test, type Locator } from '@playwright/test';

async function pick(control: Locator, value: string) {
  await control.click();
  await control.page().locator('[role=option]').filter({ hasText: value }).first().click();
}

test('teach a field, preview unseen rows, review the exception and export the restored decision', async ({
  page,
}) => {
  test.setTimeout(90_000);
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    const seed = {
      id: 'batch',
      title: 'Venue quotes',
      sourceId: 'fixture-source',
      revision: 1,
      state: {
        documents: ['sample', 'north', 'west'],
        fields: [
          { id: 'price', label: 'Total', kind: 'amount', unit: 'USD', missing: 'review', examples: [] },
        ],
        decisions: {},
        previewed: '',
        released: '',
      },
    };
    let saved = JSON.parse(localStorage.getItem('field-test-state') ?? JSON.stringify(seed));
    (window as any).__TAURI_INTERNALS__ = {
      invoke: async (cmd: string, args: any) => {
        if (cmd === 'list_sources') return [{ id: 'fixture-source', rootPath: 'Quotes' }];
        if (cmd === 'list_research_sets') return [];
        if (cmd === 'list_extraction_batches') return [saved];
        if (cmd === 'save_extraction_batch') {
          saved = { ...args.batch, revision: saved.revision + 1 };
          localStorage.setItem('field-test-state', JSON.stringify(saved));
          return saved;
        }
        if (cmd === 'read_extraction_document') {
          const { id } = args;
          const text =
            id === 'west'
              ? 'Total: EUR 8'
              : id === 'sample'
                ? 'Total: USD 10\nBase: USD 8'
                : 'Total: USD 20';
          const reference = {
            sourceId: 'fixture-source',
            documentId: id,
            revision: 'r1',
            documentHash: 'hash',
            blockId: id + '-block',
            contentHash: 'content',
            status: 'current',
            locator: { kind: 'pdf', page: 2 },
            extractionMethod: 'text',
          };
          return {
            id,
            title: id,
            path: id + '.pdf',
            revision: 'r1',
            incomplete: false,
            cards: [
              {
                documentId: id,
                documentTitle: id,
                documentPath: id + '.pdf',
                chunkId: id + '-block',
                evidenceRef: reference,
                content: text,
              },
            ],
          };
        }
        if (cmd === 'save_evidence_report') {
          (window as any).__exportBytes = args.length;
          return;
        }
        return null;
      },
    };
  });
  async function open() {
    await page.goto('/e2e/fixtures/knowledge-evidence.html?mode=research');
    await page.getByTestId('research-workspace').locator('summary').click();
    const panel = page.getByTestId('field-extraction');
    await panel.getByRole('button', { name: 'Extract fields from documents' }).click();
    await pick(panel.getByRole('combobox').nth(1), 'Venue quotes');
    return panel;
  }
  const panel = await open();
  await pick(panel.getByRole('combobox').nth(3), 'sample');
  await pick(panel.getByRole('combobox').nth(4), 'Total: USD 10');
  await panel.getByRole('button', { name: 'Use as positive example' }).click();
  await pick(panel.getByRole('combobox').nth(4), 'Base: USD 8');
  await panel.getByRole('button', { name: 'Exclude this example' }).click();
  await panel.getByRole('button', { name: 'Preview unseen documents' }).click();
  await expect(panel.getByRole('cell', { name: '20', exact: false }).first()).toBeVisible();
  await panel.getByRole('button', { name: 'Process the batch' }).click();
  await panel.getByRole('button', { name: 'Type or unit conflict' }).click();
  await panel.getByRole('button', { name: 'Accept a blank value' }).click();
  await expect(panel.getByRole('button', { name: 'Type or unit conflict' })).toHaveCount(0);
  const reopened = await open();
  await reopened.getByRole('checkbox', { name: 'Show exceptions only' }).uncheck();
  await expect(reopened.getByRole('button', { name: 'Reviewed', exact: true })).toBeVisible();
  const northCell = page.getByRole('cell', { name: 'north', exact: true });
  const north = reopened.getByRole('row').filter({ has: northCell });
  await north.getByRole('button', { name: 'Extracted' }).click();
  const amount = reopened.getByRole('textbox', { name: 'Value (USD)' });
  const saveAmount = amount.locator('../..').getByRole('button', { name: 'Save', exact: true });
  await expect(amount).toHaveValue('20');
  await saveAmount.click();
  await north.getByRole('button', { name: 'Reviewed' }).click();
  await expect(amount).toHaveValue('20');
  await amount.fill('EUR 21');
  await saveAmount.click();
  await expect(reopened.getByRole('alert')).toBeVisible();
  await amount.fill('21');
  await saveAmount.click();
  await expect(north.getByRole('cell', { name: /21/ })).toBeVisible();
  const restored = await open();
  await restored.getByRole('checkbox', { name: 'Show exceptions only' }).uncheck();
  const restoredNorth = restored.getByRole('row').filter({ has: northCell });
  await restoredNorth.getByRole('button', { name: 'Reviewed' }).click();
  await expect(restored.getByRole('textbox', { name: 'Value (USD)' })).toHaveValue('21');
  await restored.getByRole('button', { name: 'Export XLSX with evidence' }).click();
  await expect
    .poll(() => page.evaluate(() => (window as any).__exportBytes ?? 0), { timeout: 45000 })
    .toBeGreaterThan(500);
});
