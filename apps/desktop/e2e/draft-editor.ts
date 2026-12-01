import { expect, type Locator, type Page } from '@playwright/test';

export function draftText(editor: Locator) {
  return editor.evaluate(element => element instanceof HTMLTextAreaElement ? element.value
    : Array.from(element.querySelectorAll('.cm-line'), line => line.textContent).join('\n'));
}

export async function delayDraftEditor(page: Page) {
  let release!: () => void;
  const hold = new Promise<void>(resolve => { release = resolve; });
  const url = '**/RichMarkdownDraftEditor.tsx*';
  await page.route(url, async route => { await hold; await route.continue(); });
  return async () => {
    const loaded = page.waitForResponse(url);
    release();
    await loaded;
  };
}

export async function expectDraft(editor: Locator, expected: string | RegExp) {
  await expect(editor).toBeVisible();
  const text = expect.poll(() => draftText(editor));
  if (typeof expected === 'string') await text.toBe(expected);
  else await text.toMatch(expected);
}
