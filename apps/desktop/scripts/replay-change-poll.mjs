// Compare the old capture-then-recapture loop to the production schedule.
// A private, offline Chromium fixture is the only input target. Real wall
// times include Chromium's screenshot/transport cost, not Windows GDI or API.
import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {createInterface} from 'node:readline';
import {setTimeout as sleep} from 'node:timers/promises';
import {fileURLToPath} from 'node:url';
import {chromium} from '@playwright/test';

const fixture = new URL('../e2e/fixtures/browser-handoff.html#tabs', import.meta.url);
const rust = fileURLToPath(new URL('../../../crates/core/src/tools/nexa_desktop/change_poll.rs', import.meta.url));
const dir = mkdtempSync(join(tmpdir(), 'nexa-change-'));
const source = join(dir, 'run.rs');
const binary = join(dir, process.platform === 'win32' ? 'run.exe' : 'run');
let worker, browser;
try {
  writeFileSync(source, `#[path = ${JSON.stringify(rust)}] mod poll;
use std::io::BufRead;
fn main() {
    let mut plan = poll::Schedule::new(0, 0);
    for line in std::io::stdin().lock().lines() {
        let numbers: Vec<u64> = line.unwrap().split_whitespace().map(|s| s.parse().unwrap()).collect();
        match numbers.as_slice() {
            &[budget, floor] => plan = poll::Schedule::new(budget, floor),
            &[began, ended, _] => plan.sampled(began, ended),
            _ => panic!(),
        }
        let t = if numbers.len() == 2 {0} else {numbers[1]};
        println!("{}", if plan.expired(t) {0} else {plan.sleep_ms(t)});
    }
}`);
  execFileSync('rustc', ['--edition=2021', source, '-o', binary], {windowsHide:true});
  worker = spawn(binary, [], {windowsHide:true, stdio:['pipe','pipe','inherit']});
  const lines = createInterface({input:worker.stdout})[Symbol.asyncIterator]();
  async function next(...numbers) {
    worker.stdin.write(numbers.join(' ') + '\n');
    const {value,done} = await lines.next();
    assert.ok(!done && /^\d+$/.test(value));
    return Number(value);
  }
  browser = await chromium.launch({headless:true, args:['--disable-background-networking']});
  const context = await browser.newContext({
    viewport:{width:1280,height:720}, deviceScaleFactor:1, locale:'zh-CN',
    offline:true, reducedMotion:'reduce', serviceWorkers:'block', acceptDownloads:false,
  });
  await context.route('**/*', route => {
    const url = new URL(route.request().url());
    return url.protocol === 'file:' && url.pathname === fixture.pathname ? route.continue() : route.abort();
  });

  async function run(arm, delay, floor, budget = 1000) {
    const page = await context.newPage();
    try {
      await page.goto(fixture.href);
      await page.evaluate(delay => {
        window.clicks = 0;
        const first = document.querySelector('[role=tab][aria-selected=true]');
        const tab = document.querySelector('[data-reference="tab_target"]');
        const title = document.querySelector('[role=tabpanel] h1');
        const ready = visible => {
          tab.setAttribute('aria-selected', String(visible));
          first.setAttribute('aria-selected', String(!visible));
          title.textContent = (visible ? tab : first).textContent;
        };
        document.addEventListener('click', event => {
          if (!event.isTrusted || event.target !== tab) throw new Error('unexpected input');
          window.clicks++;
          if (!delay && delay !== null) return;
          ready(false);
          if (delay !== null) setTimeout(() => ready(true), delay);
        });
      }, delay);
      const target = page.locator('[data-reference="tab_target"]');
      await target.hover();
      const screenshot = () => page.screenshot({caret:'hide'});
      const baseline = await screenshot();
      let captures = 0, changed = false;
      const capture = async () => {
        ++captures;
        changed = !(await screenshot()).equals(baseline);
      };
      await target.click();
      const start = performance.now();
      const ms = () => Math.floor(performance.now() - start);
      if (arm === 'baseline') {
        // Former SessionTool::wait_for_change sampled even before the
        // settle floor, then result_for_turn always issued one more read.
        for (let step = 60; ; step = Math.min(step * 2, 240)) {
          const now = ms();
          if (now >= budget || (now >= floor && changed)) break;
          await sleep(Math.min(step, budget - now));
          if (budget - now > step) await capture();
        }
        await capture();
      } else {
        let wait = await next(budget, floor);
        for (;;) {
          if (wait) await sleep(wait);
          const began = ms();
          await capture();
          if (began >= budget || changed) break;
          wait = await next(began, ms(), 0);
        }
      }
      const elapsed = ms();
      const clicks = await page.evaluate(() => window.clicks);
      assert.equal(clicks, 1);
      assert.equal(changed, delay !== null);
      assert.equal(await target.getAttribute('aria-selected'), String(changed));
      return {arm, delay, floor, elapsed, captures, changed, clicks};
    } finally {
      await page.close();
    }
  }

  const rows = [];
  const cases = [[0,0],[80,0],[160,0],[240,0],[320,0],[500,0],[800,0],[null,0],[0,240],[200,240],[420,240],[800,240]];
  for (let pass = 0; pass < 2; ++pass) {
    for (const [i,[delay,floor]] of cases.entries()) {
      const arms = ['baseline','candidate'];
      if ((i + pass) % 2) arms.reverse();
      for (const arm of arms) rows.push({...await run(arm,delay,floor), pass});
    }
  }
  const report = arm => {
    const subset = rows.filter(row => row.arm === arm);
    const times = subset.map(row => row.elapsed).sort((a,b) => a - b);
    return {samples:times.length, totalMs:times.reduce((a,b) => a+b,0),
      medianMs:(times[11]+times[12])/2, p90Ms:times[Math.ceil(.9*times.length)-1],
      captures:subset.reduce((n,row) => n + row.captures,0), clicks:subset.length,
      positives:subset.filter(row => row.changed).length};
  };
  console.log(JSON.stringify({chromium:browser.version(), baseline:report('baseline'),
    candidate:report('candidate'), rows},null,2));
} finally {
  await browser?.close();
  if (worker && worker.exitCode == null) {
    const closed = new Promise(resolve => worker.once('close', resolve));
    worker.stdin.end();
    await closed;
  }
  rmSync(dir, {recursive:true, force:true});
}
