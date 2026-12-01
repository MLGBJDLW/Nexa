import { test, expect } from '@playwright/test';
import JSZip from 'jszip';
import { sharedIdentifiers } from '../src/features/knowledge/collectionReview';

test('source leads preserve the full report number including year and revision', () => {
  const source = 'Report ID: AB-123/2025.v2';
  expect(sharedIdentifiers(source, ['Report ID: AB-123/2026.v2'])).toEqual([]);
  expect(sharedIdentifiers(source, ['Report ID: AB-123/2025.v1'])).toEqual([]);
  expect(sharedIdentifiers(source, ['报告编号：AB-123/2025.v2。'])).toEqual(['AB-123/2025.V2']);
});

test('Collections records a quoted origin and exports a real bookmarked Word report', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nexa-locale', 'en'));
  await page.goto('/e2e/fixtures/collection-review.html');
  await page.getByText('Statement review and tracked DOCX').click();
  await page.getByLabel('Statement to track').fill('Delivery & setup in 7 days.');
  await page.getByRole('checkbox', { name: /Survey/ }).check();
  await page.getByRole('checkbox', { name: /Brief/ }).check();
  await page.getByRole('button', { name: 'Save statement' }).click();
  await expect(page.getByText('Confirmed observations: 0 · Retellings: 0 · Unknown: 2')).toBeVisible();
  await page.getByText('Review observation origins').click();
  await expect(page.getByText(/Shared identifier to investigate/)).toHaveCount(2);
  await page.getByLabel('Origin of this observation').nth(0).selectOption('0');
  await page.getByLabel('Copy the words').fill('interviewed participants');
  await page.getByRole('button', { name: 'Save', exact: true }).first().click();
  await expect(page.getByText('Confirmed observations: 1 · Retellings: 0 · Unknown: 1')).toBeVisible();
  await page.getByLabel('Origin of this observation').nth(1).selectOption('0');
  await page.getByLabel('Copy the words').nth(1).fill('cites NCT12345678');
  await page.getByRole('button', { name: 'Save', exact: true }).nth(1).click();
  await expect(page.getByText('Confirmed observations: 1 · Retellings: 1 · Unknown: 0')).toBeVisible();
  await page.getByRole('button', { name: 'Export tracked DOCX' }).click();
  await page.waitForFunction(() => Boolean((window as any).reportBytes));
  const zip = await JSZip.loadAsync(Buffer.from(await page.evaluate(() => (window as any).reportBytes)));
  const xml = await zip.file('word/document.xml')!.async('string');
  expect(xml).toMatch(/w:name="NexaR[a-f0-9]{32}"/);
  expect(xml).toContain('w:name="NexaC931bd98dafc8429b9f636591e7806319"');
  expect(xml).toContain('Delivery &amp; setup in 7 days.');
  const notes = await zip.file('word/endnotes.xml')!.async('string');
  expect(notes).toContain('We interviewed participants');
  expect(notes).toContain('This brief cites');
  await page.getByRole('button', { name: 'Check this report' }).click();
  await expect(page.getByText('Delivery & setup in 7 days. Pending review.')).toBeVisible();
  await expect(page.getByText('The revised quote says 14 days.')).toBeVisible();
  await page.getByRole('button', { name: 'Paragraph 4' }).click();
  expect(await page.evaluate(() => (window as any).opened)).toMatchObject({
    path: 'C:/reports/Delivery.docx',
    position: { expectedHash: 'checked-hash', locator: { kind: 'document', paragraph: 4 } },
  });
});
