// Run with node apps/desktop/scripts/replay-desktop-readback.mjs.
// Render each trace once in an isolated Chromium and score both policies
// on that same input. No API, system input, desktop capture or saved image.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {chromium} from '@playwright/test';

const fixture = new URL('../e2e/fixtures/browser-handoff.html', import.meta.url);
const policy = fileURLToPath(new URL('../../../crates/core/src/agent/turn_loop/desktop_progress/readback.rs', import.meta.url));
const busyPolicy = fileURLToPath(new URL('../../../crates/core/src/tools/nexa_desktop/page_search/busy.rs', import.meta.url));

// Use the shipped clock arithmetic. Playwright advances only the synthetic
// page clock. Simulate sampler wake-up now and the next pass at +180 ms.
function deadlines() {
  const dir = mkdtempSync(join(tmpdir(), 'nexa-readback-'));
  const src = join(dir, 'probe.rs');
  const exe = join(dir, process.platform === 'win32' ? 'probe.exe' : 'probe');
  try {
    writeFileSync(src, `#![allow(dead_code)]
#[path = ${JSON.stringify(policy)}] mod readback;
#[path = ${JSON.stringify(busyPolicy)}] mod busy;
fn main() {
    for (search, ms) in [(false, 40u64), (true, 240u64)] {
        let clock = readback::InputClock { frame: 2, ms };
        println!("{} {}", ms, ms + clock.recheck_budget(search).as_millis() as u64);
    }
    let mut now = 240;
    while let Some(ms) = busy::next_poll(Some(true), std::time::Duration::from_millis(1000 - now)) {
        now += ms;
        print!("{} ", now);
    }
}`);
    execFileSync('rustc', ['--edition=2021', src, '-o', exe], {windowsHide:true});
    return execFileSync(exe, [], {encoding:'utf8', windowsHide:true}).trim()
      .split(/\r?\n/).map(row => row.split(' ').map(Number));
  } finally {
    rmSync(dir, {recursive:true, force:true});
  }
}

const windows = deadlines();
const browser = await chromium.launch({headless:true, args:['--disable-background-networking']});
try {
  const context = await browser.newContext({
    viewport:{width:1280,height:720}, deviceScaleFactor:1, locale:'zh-CN',
    offline:true, reducedMotion:'reduce', serviceWorkers:'block', acceptDownloads:false,
  });
  await context.route('**/*', route => {
    const url = new URL(route.request().url());
    return url.protocol === 'file:' && url.pathname === fixture.pathname
      ? route.continue() : route.abort();
  });
  const rows = [];
  for (const search of [false, true]) {
    const [first, deadline] = windows[Number(search)];
    for (const delay of [0, 60, 120, 200, 300, 420, 600, 800, null]) {
      const page = await context.newPage();
      await page.clock.install({time:new Date('2026-01-01T00:00:00Z')});
      await page.clock.pauseAt(new Date('2026-01-01T00:01:00Z'));
      const url = new URL(search ? '?surface=console#console' : '#tabs', fixture);
      await page.goto(url.href);
      // Delay only the fixture's resulting paint. The real trusted click or
      // Enter still drives its usual handler exactly once. Keep the input
      // focused as before, so a caret does not stand in for search results.
      if (search) {
        await page.locator('#site-search input').fill('Token Plan');
      }
      await page.evaluate(({delay, search}) => {
        window.deliveries = 0;
        const tab = document.querySelector('[data-reference="tab_target"]');
        const initial = document.querySelector('[role=tab][aria-selected=true]');
        const title = document.querySelector('[role=tabpanel] h1');
        const matches = document.querySelector('#matches');
        const setResult = visible => {
          if (search) {
            matches.hidden = !visible;
          } else {
            tab.setAttribute('aria-selected', String(visible));
            initial.setAttribute('aria-selected', String(!visible));
            title.textContent = (visible ? tab : initial).textContent;
          }
        };
        document.addEventListener(search ? 'submit' : 'click', event => {
          if (!event.isTrusted) throw new Error('Expected a trusted fixture action');
          ++window.deliveries;
          if (delay === 0) return;
          setResult(false);
          if (delay !== null) setTimeout(() => setResult(true), delay);
        });
      }, {delay, search});
      const read = () => page.screenshot({caret:'hide'});
      const button = page.locator('[data-reference="tab_target"]');
      if (!search) await button.hover();
      const initial = await read();
      if (search) await page.keyboard.press('Enter');
      else await button.click();
      let elapsed = 0;
      const frame = async t => {
        if (t > elapsed) await page.clock.fastForward(t - elapsed);
        elapsed = t;
        const changed = !(await read()).equals(initial);
        const ready = await page.evaluate(search => search
          ? document.querySelector('#matches').checkVisibility()
          : document.querySelector('[data-reference="tab_target"]').getAttribute('aria-selected') === 'true',
        search);
        assert.equal(changed, ready, 'Unexpected paint outside the simulated result');
        return ready;
      };
      const direct = await frame(first);
      // Baseline click gets its existing immediate recheck. A submitted
      // search previously returned its first frame. Allow 40 ms capture age.
      const now = first + 40;
      const immediate = direct || await frame(now);
      const baseline = search ? direct : immediate;
      let adaptive = immediate;
      if (!adaptive) {
        adaptive = await frame(Math.min(deadline, now + 180));
        if (!adaptive && elapsed < deadline) adaptive = await frame(deadline);
      }
      assert.equal(await page.evaluate(() => window.deliveries), 1);
      assert.equal(direct && elapsed !== first, false);
      assert.ok(!baseline || elapsed <= now, 'A ready result must not wait for another tick');
      assert.equal(adaptive, delay !== null && delay <= deadline);
      rows.push({operation:search ? 'search' : 'click', delay, baseline, adaptive,
        addedWait:direct ? 0 : elapsed - now});
      await page.close();
    }
  }
  // Original unmodified 800 ms search page. A visible loading skeleton
  // changes the pixels immediately. Simulate UIA identity by retaining the
  // exact initial DOM node and use no field value to decide whether to wait.
  const loading = [];
  for (const identity of ['same', 'unknown', 'replacement']) {
    const page = await context.newPage();
    await page.clock.install({time:new Date('2026-01-01T00:00:00Z')});
    await page.clock.pauseAt(new Date('2026-01-01T00:01:00Z'));
    await page.goto(fixture.href);
    const field = await page.locator('#web-search input').elementHandle();
    assert.ok(await field.isEnabled());
    await page.evaluate(() => {
      window.deliveries = 0;
      document.addEventListener('submit', () => ++window.deliveries);
    });
    const before = await page.screenshot({caret:'hide'});
    await page.keyboard.press('Enter');
    await page.clock.fastForward(150);
    if (identity === 'replacement') await field.evaluate(node => node.replaceWith(node.cloneNode()));
    const busy = () => field.evaluate(node =>
      node.isConnected && node === document.querySelector('#web-search input') && node.disabled);
    const gated = identity !== 'unknown' && await busy();
    await page.clock.fastForward(90);
    const baseline = await page.screenshot({caret:'hide'});
    assert.ok(!before.equals(baseline) && await page.locator('#waiting').isVisible());
    let elapsed = 240;
    if (gated) {
      for (const next of windows[2]) {
        await page.clock.fastForward(next - elapsed);
        elapsed = next;
        if (!await busy()) break;
      }
    }
    const adaptive = await page.screenshot({caret:'hide'});
    const ready = await page.locator('#results').isVisible();
    assert.equal(ready, identity === 'same');
    assert.equal(ready, !baseline.equals(adaptive));
    assert.equal(elapsed, ready ? 800 : 240);
    assert.equal(await page.evaluate(() => window.deliveries), 1);
    loading.push({identity, baseline:'loading', elapsed, ready, submissions:1});
    await page.close();
  }
  console.log(JSON.stringify({chromium:browser.version(), clock:'virtual ms', rows, loading,
    baselineReady:rows.filter(r => r.baseline).length, adaptiveReady:rows.filter(r => r.adaptive).length,
    deliveries:rows.length}, null, 2));
} finally {
  await browser.close();
}
