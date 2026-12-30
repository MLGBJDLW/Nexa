// Render only the bundled test page in an isolated browser. No personal
// profile, external URLs, native input, or real desktop capture is involved.
import { chromium } from '@playwright/test';
import { mkdir, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import assert from 'node:assert/strict';

const output = resolve(process.argv[2]);
await mkdir(output, { recursive: true });
const target = new URL('../e2e/fixtures/usage-dashboard.html', import.meta.url);
const browser = await chromium.launch({ headless: true });
try {
  for (const width of [1024, 1280]) {
    const page = await browser.newPage({
      viewport: { width, height: 720 },
      deviceScaleFactor: 1, javaScriptEnabled: false,
    });
    await page.route('**/*', route =>
      route.request().url() === target.href ? route.continue() : route.abort());
    await page.goto(target.href);
    const reference = {};
    for (const name of ['plan', 'usage_detail', 'remaining']) {
      const step = page.locator('[data-reference="' + name + '"]');
      assert.equal(await step.isVisible(), true);
      const amount = page.locator('[data-reference="amount"]');
      assert.equal(await amount.isVisible(), name === 'remaining');
      if (name === 'remaining') assert.equal(await amount.innerText(), '8,740.25');
      const box = await step.boundingBox();
      assert.ok(box && box.x >= 0 && box.y >= 0 && box.x + box.width <= width && box.y + box.height <= 720);
      reference[name] = box;
      await page.screenshot({ path: join(output, width + '-' + name + '.png') });
      if (name !== 'remaining') await step.click();
    }
    await page.getByText('返回订阅管理', { exact: true }).filter({visible: true}).click();
    assert.ok(await page.locator('#overview').isVisible());
    await writeFile(join(output, width + '.json'), JSON.stringify(reference, null, 2) + '\n', {flag:'wx'});
    await page.close();
  }
} finally {
  await browser.close();
}
