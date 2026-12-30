// From the repository root:
// node apps/desktop/scripts/capture-browser-handoff.mjs .artifacts/browser-handoff/fixture
// One viewport PNG per stage and a {stage: {reference: {x,y,width,height}}} JSON
// file per width. CSS pixels equal image pixels. The labels are test oracles only.
import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';

const target = new URL('../e2e/fixtures/browser-handoff.html', import.meta.url);
const site = new URL('?surface=console', target);
const dashboard = new URL('usage-dashboard.html', target);
const allowed = new Set([target.href, site.href, dashboard.href]);
const output = resolve(process.argv[2] || fileURLToPath(new URL('../../../.artifacts/browser-handoff/fixture', import.meta.url)));
await mkdir(output, { recursive: true });
const browser = await chromium.launch({ headless: true, args: ['--disable-background-networking'] });
try {
  for (const width of [1024, 1280]) {
    const context = await browser.newContext({
      viewport: { width, height: 720 }, deviceScaleFactor: 1, locale: 'zh-CN',
      offline: true, serviceWorkers: 'block', acceptDownloads: false, reducedMotion: 'reduce',
    });
    const unexpected = [];
    await context.route('**/*', route => {
      const url = new URL(route.request().url());
      url.hash = '';
      if (allowed.has(url.href)) return route.continue();
      unexpected.push(url.protocol);
      return route.abort();
    });
    const page = await context.newPage();
    page.setDefaultTimeout(4500);
    page.on('pageerror', err => unexpected.push(err.message));
    // Hold the simulated loading state even on slow CI machines.
    await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') });
    await page.clock.pauseAt(new Date('2026-01-01T00:01:00Z'));
    await page.addInitScript(() => {
      Object.defineProperty(document, 'fixtureIdentity', {value:crypto.randomUUID()});
    });
    const identity = () => page.evaluate(() => document.fixtureIdentity);
    const ref = name => page.locator('[data-reference="' + name + '"]');
    const boxes = {};
    async function capture(stage, names, other = {}) {
      const refs = { ...Object.fromEntries(names.map(name => [name, ref(name)])), ...other };
      const bounds = {};
      for (const [name, element] of Object.entries(refs)) {
        await element.waitFor({ state: 'visible' });
        const box = await element.boundingBox();
        assert.ok(box && box.width > 0 && box.height > 0 && box.x >= 0 && box.y >= 0 &&
          box.x + box.width <= width && box.y + box.height <= 720, stage + '.' + name);
        bounds[name] = box;
      }
      assert.ok((await page.locator('body').innerText()).includes('模拟数据'));
      assert.equal(await page.evaluate(() => window.scrollY), 0, stage);
      await page.mouse.move(0, 0);
      await page.screenshot({ path: join(output, width + '-' + stage + '.png'), caret: 'hide' });
      boxes[stage] = bounds;
    }
    await page.goto(target.href);
    const webDocument = await identity();
    assert.ok(webDocument);
    assert.equal(await ref('query').inputValue(), '百炼');
    assert.equal(await ref('official').isVisible(), false);
    assert.equal(await page.locator(':focus').getAttribute('data-reference'), 'query');
    await capture('suggestions', ['query', 'submit', 'suggestion']);
    // Exercise both real submission paths, never type the web query again.
    if (width === 1024) await page.keyboard.press('Enter');
    else await ref('submit').click();
    await capture('loading', ['query', 'loading']);
    assert.equal(await ref('submit').isDisabled(), true);
    assert.equal(await ref('official').isVisible(), false);
    await page.clock.fastForward(799);
    assert.equal(await ref('official').isVisible(), false);
    await page.clock.fastForward(1);
    await capture('results', ['query', 'submit', 'ad', 'official', 'community']);
    assert.equal(await ref('suggestion').isVisible(), false);
    await ref('ad').click();
    assert.equal(page.url(), target.href);
    assert.equal(await identity(), webDocument);
    await ref('official').click();
    await capture('console', ['site_query', 'site_submit']);
    const siteDocument = await identity();
    assert.ok(siteDocument && siteDocument !== webDocument);
    assert.equal(await ref('site_query').inputValue(), '');
    await ref('site_query').fill('Token Plan');
    assert.equal(await ref('plan').isVisible(), false);
    await capture('typed', ['site_query', 'site_submit']);
    if (width === 1024) await ref('site_submit').click();
    else await page.keyboard.press('Enter');
    await capture('matches', ['site_query', 'site_submit', 'plan', 'plan_decoy']);
    await ref('plan_decoy').click();
    assert.equal(page.url(), site.href + '#console');
    assert.equal(await identity(), siteDocument);
    await ref('plan').click();
    await capture('usage_detail', ['usage_detail']);
    assert.equal(page.url(), dashboard.href + '#plan');
    const planDocument = await identity();
    assert.ok(planDocument && planDocument !== siteDocument);
    assert.equal(await ref('amount').isVisible(), false);
    await ref('usage_detail').click();
    await capture('remaining', ['remaining', 'amount'], {
      total: page.getByText('10,000 Credits', { exact: true }),
      used: page.getByText('1,259.75 Credits', { exact: true }),
    });
    assert.equal(await ref('amount').innerText(), '8,740.25');
    assert.equal(await identity(), planDocument);

    const tabs = ['tab_active', 'tab_decoy', 'tab_login', 'tab_target', 'page_decoy'];
    await page.goto(target.href + '#tabs');
    await capture('tabs', tabs);
    const candidates = page.getByRole('tab', { name: '阿里云百炼控制台', exact: true });
    assert.equal(await candidates.count(), 1);
    await ref('page_decoy').click();
    assert.equal(await ref('tab_active').getAttribute('aria-selected'), 'true');
    await candidates.click();
    assert.equal(await ref('tab_target').getAttribute('aria-selected'), 'true');
    await page.goto(target.href + '#ambiguous');
    await capture('ambiguous', [...tabs, 'tab_duplicate']);
    assert.equal(await candidates.count(), 2);
    assert.equal(await ref('tab_active').getAttribute('aria-selected'), 'true');
    assert.equal(context.pages().length, 1);
    assert.deepEqual(unexpected, []);
    await writeFile(join(output, width + '.json'), JSON.stringify(boxes, null, 2) + '\n');
    console.log(width + 'x720 · ' + Object.keys(boxes).length + ' stages · no external requests');
    await context.close();
  }
} finally {
  await browser.close();
}
