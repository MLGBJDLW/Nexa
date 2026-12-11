import { expect, test, type Page } from '@playwright/test';
import { expectDraft } from './draft-editor';
import { selectControl } from './select-control';

async function openNotes(page: Page) {
  await page.getByRole('button', { name: 'Conversation', exact: true }).click();
  await page.getByRole('button', { name: 'Meeting notes', exact: true }).click();
  return page.getByRole('dialog', { name: 'Meeting notes', exact: true });
}

test('phone notes retain the title, markers and translation choice until an explicit draft handoff', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer&field-note=phone');
  const sheet = await openNotes(page);
  const body = sheet.getByRole('textbox', { name: 'Live record' });
  await sheet.getByRole('textbox', { name: 'Meeting title' }).fill('Launch review');
  await body.fill('Ready 🟢');
  await expect(sheet.getByText('6 characters')).toBeVisible();
  await sheet.getByRole('button', { name: 'Key point', exact: true }).click();
  await body.pressSequentially('Keep notes');
  await sheet.getByRole('button', { name: 'Action item', exact: true }).click();
  await body.pressSequentially('Check dates');
  await expect(body).toHaveValue(/Ready 🟢\n\[.+?\] \[Key point\] Keep notes\n\[.+?\] \[Action item\] Check dates/);
  const skills = sheet.getByTestId('meeting-skills');
  const tasks = skills.locator('button[aria-pressed]');
  await expect(tasks).toHaveCount(4);
  await skills.getByRole('button', { name: 'Live translation' }).click();
  await selectControl(skills.getByRole('combobox'), 'ja');
  await sheet.getByRole('textbox', { name: 'Additional instructions' }).fill('Preserve the product name.');
  await sheet.getByRole('button', { name: 'Close', exact: true }).click();
  await page.reload();
  await openNotes(page);
  await expect(sheet.getByRole('textbox', { name: 'Meeting title' })).toHaveValue('Launch review');
  await expect(tasks.nth(1)).toHaveAttribute('aria-pressed', 'true');
  await expect(skills.getByRole('combobox')).toHaveText(/日本語/);
  await sheet.getByRole('button', { name: 'Prepare chat draft' }).click();
  await expectDraft(page.getByRole('textbox', { name: 'Message', exact: true }),
    /Preserve the product name\.[\s\S]*Translate[\s\S]*Write in ja\.[\s\S]*Launch review[\s\S]*Check dates/);
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions.some((a: any) => a.method === 'chat.start'))).toBe(false);
  await openNotes(page);
  await expect(sheet.getByRole('textbox', { name: 'Meeting title' })).toHaveValue('');
  await expect(body).toHaveValue('');
});

test('dictation timer and controls fit a narrow phone and the original notes omit the task prompt', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 660 });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer=1');
  const sheet = await openNotes(page);
  const body = sheet.getByRole('textbox', { name: 'Live record' });
  await sheet.getByRole('button', { name: 'Voice input' }).click();
  await expect(sheet.locator('time')).toHaveText(/0:0[1-9]/);
  await expect(sheet.getByRole('button', { name: 'Continue in chat' })).toBeDisabled();
  expect(await sheet.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
  const heights = await sheet.locator('.mobile-meeting-marks button, .mobile-meeting-files button').evaluateAll(nodes =>
    nodes.map(button => button.getBoundingClientRect().height));
  expect(Math.min(...heights)).toBeGreaterThanOrEqual(44);
  await sheet.getByRole('button', { name: 'Stop', exact: true }).click();
  await expect(body).toHaveValue('Hello from dictation');
  await sheet.getByRole('button', { name: 'Timestamp' }).click();
  await expect(body).toHaveValue(/Hello from dictation\n\[.+\] /);
  const original = (await body.inputValue()).trim();
  await sheet.getByTestId('meeting-skills').getByRole('button', { name: 'Action items' }).click();
  await sheet.getByRole('button', { name: 'Continue in chat' }).click();
  await expectDraft(page.getByRole('textbox', { name: 'Message', exact: true }), original);
});
