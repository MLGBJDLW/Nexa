import { expect, test } from '@playwright/test';

test('phone settings animate the selection, keep drafts and respect reduced motion', async ({page}) => {
  await page.setViewportSize({width: 320, height: 680});
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=all');
  const tabs = page.locator('.mobile-settings-tabs');
  const sheet = page.locator('.mobile-sheet');
  const edit = page.locator('.mobile-connection-editor > summary');
  const field = page.locator('.mobile-settings-form input[type=password]');
  await edit.click();
  await field.fill('draft-key');
  await sheet.evaluate(node => { node.scrollTop = 0; });
  const movement = await tabs.evaluate(async nav => {
    const button = nav.querySelectorAll('button')[1];
    const position = () => new DOMMatrix(getComputedStyle(nav, '::before').transform).m41;
    const start = position();
    button.click();
    const frames: number[] = [];
    for (let i = 0; i < 24; ++i) {
      await new Promise(requestAnimationFrame);
      frames.push(position());
    }
    return frames.some(x => x > start && x < button.offsetWidth - 1);
  });
  expect(movement).toBe(true);
  await expect(page.getByTestId('storage-usage')).toBeVisible();
  expect(await sheet.evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
  await page.emulateMedia({reducedMotion: 'reduce'});
  await tabs.locator('button').first().click();
  await expect(field).toHaveValue('draft-key');
  expect(await tabs.evaluate(el => getComputedStyle(el, '::before').transitionDuration)).toBe('0s');
  expect(await edit.evaluate(el => getComputedStyle(el.closest('.mobile-settings-group')!).animationName)).toBe('none');
});
