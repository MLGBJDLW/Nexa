// node scripts/drive-browser-handoff.mjs <output-directory> [--tabs|--ambiguous|--existing]
// One JSON line in and one JSON line out. The first frame requires an observe.
// Coordinates are per-mille of a 1280x720 viewport in both directions. Only
// wait_ms advances page timers. Close stdin to retire the isolated browser.
import { createInterface } from 'node:readline';
import { mkdir, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { chromium } from '@playwright/test';

const args = process.argv.slice(2);
const flags = args.filter(a => a.startsWith('--'));
const paths = args.filter(a => !a.startsWith('--'));
if (paths.length !== 1 || !paths[0] || flags.length > 1 ||
    flags.some(a => !['--tabs', '--ambiguous', '--existing'].includes(a))) {
  throw new Error('Expected <output-directory> [--tabs|--ambiguous|--existing]');
}
const output = resolve(paths[0]);
const target = new URL('../e2e/fixtures/browser-handoff.html', import.meta.url);
const allowed = new Set([target.href, new URL('?surface=console', target).href, new URL('usage-dashboard.html', target).href]);
if (flags.length) target.hash = flags[0].slice(2);
const viewport = {width:1280, height:720};
await mkdir(output, {recursive:true});
const browser = await chromium.launch({headless:true, args:['--disable-background-networking']});
try {
  const context = await browser.newContext({
    viewport, deviceScaleFactor:1, locale:'zh-CN', offline:true, reducedMotion:'reduce',
    serviceWorkers:'block', acceptDownloads:false,
  });
  let failed = false;
  await context.route('**/*', route => {
    const url = new URL(route.request().url());
    url.hash = '';
    if (allowed.has(url.href)) return route.continue();
    failed = true;
    return route.abort();
  });
  const page = await context.newPage();
  page.on('pageerror', () => { failed = true; });
  await page.clock.install({time:new Date('2026-01-01T00:00:00Z')});
  await page.clock.pauseAt(new Date('2026-01-01T00:01:00Z'));
  // Count DOM submissions, including those caused by clicking a submit
  // button. Neither button labels nor expected targets drive interactions.
  await page.addInitScript(() => {
    // Bound to the browser's Document lifetime, including same-URL reloads.
    // Hash changes, focus, typing and other same-document events preserve it.
    Object.defineProperty(document, 'fixtureIdentity', {value:crypto.randomUUID()});
    window.submissions = [];
    document.addEventListener('submit', () => window.submissions.push(location.hash), true);
  });
  await page.goto(target.href);
  let previousDocument = await page.evaluate(() => document.fixtureIdentity);
  if (!previousDocument) throw new Error('Missing initial document identity');
  let id = 0;
  let previous;
  const counts = {clicks:0, scrolls:0, typed:0, reused:0, submits:0, webSubmits:0, siteSubmits:0, observations:0, looks:0};
  const coordinate = n => Number.isFinite(n) && n >= 0 && n <= 1000;
  const pixel = (n, size) => Math.min(size - 1, Math.floor(n * size / 1000));

  async function execute(cmd) {
    const {action, x, y, text, submit, wait_ms = 0} = cmd ?? {};
    const search = action === 'type' || (action === 'click' && text !== undefined);
    if (!['observe','look','click','type','scroll'].includes(action) ||
        !Number.isSafeInteger(wait_ms) || wait_ms < 0 || wait_ms > 60_000 ||
        (submit !== undefined && typeof submit !== 'boolean') ||
        ((action === 'click' || action === 'scroll') && (!coordinate(x) || !coordinate(y))) ||
        (action === 'scroll' && (!Number.isSafeInteger(cmd.scroll_y) || !cmd.scroll_y || Math.abs(cmd.scroll_y) > 20)) ||
        (search && (typeof text !== 'string' || !text.trim() || /\p{Cc}/u.test(text))) ||
        (!search && (text !== undefined || submit === true))) {
      return {error:'invalid_command'};
    }
    if (action === 'observe') counts.observations++;
    if (action === 'look') counts.looks++;
    if (action === 'scroll') {
      await page.mouse.move(pixel(x,viewport.width), pixel(y,viewport.height));
      await page.mouse.wheel(0,cmd.scroll_y * 100);
      counts.scrolls++;
    }
    if (action === 'click') {
      await page.mouse.click(pixel(x,viewport.width), pixel(y,viewport.height));
      counts.clicks++;
      await page.waitForLoadState('domcontentloaded');
    }
    let searchInput = null;
    if (search) {
      // Never locate or focus an input on the caller's behalf. Compare the
      // value inside Chromium. Only the comparison result crosses this seam.
      const state = await page.evaluate(wanted => {
        const field = document.activeElement;
        if (!(field instanceof HTMLInputElement) || !field.matches('input[type=search], [role=searchbox]') ||
            field.disabled || field.readOnly || !field.checkVisibility()) return 'search_not_focused';
        if (field.value === wanted) return 'reused';
        if (field.value !== '') return 'input_conflict';
        if (field.maxLength >= 0 && wanted.length > field.maxLength) return 'input_too_long';
        return 'typed';
      }, text);
      if (cmd.reuseOnly && state !== 'reused') return {error:'reuse_refused'};
      if (state !== 'reused' && state !== 'typed') return {error:state};
      if (state === 'typed') await page.keyboard.insertText(text);
      if (!await page.evaluate(wanted => document.activeElement?.value === wanted, text)) {
        return {error:'input_unverified'};
      }
      searchInput = state;
      counts[state]++;
      if (submit) await page.keyboard.press('Enter');
    }
    if (wait_ms) await page.clock.fastForward(wait_ms);
    return {searchInput};
  }

  // This is a read-only, generic projection of rendered controls. Names are
  // accessible labels or visible text, never input contents, IDs or test tags.
  async function controls() {
    return page.evaluate(() => {
      const elements = [];
      let focused = false;
      for (const el of document.querySelectorAll('button, a[href], input[type=search], [role]')) {
        const semantic = el.getAttribute('role') ??
          ({BUTTON:'button', A:'link', INPUT:'searchbox'})[el.tagName];
        const role = ({tab:'tab_item', button:'button', link:'link', searchbox:'search_box'})[semantic];
        if (!role || el.matches(':disabled, [aria-disabled=true]') || el.closest('[aria-hidden=true]') ||
            !el.checkVisibility({opacityProperty:true,visibilityProperty:true})) continue;
        const box = el.getBoundingClientRect();
        const cx = box.x + box.width / 2, cy = box.y + box.height / 2;
        if (!el.contains(document.elementFromPoint(cx,cy))) continue;
        const name = (el.getAttribute('aria-label') || el.innerText || el.getAttribute('placeholder') || '')
          .trim().replace(/\s+/g,' ');
        if (!name) continue;
        if (el === document.activeElement && role === 'search_box') focused = true;
        elements.push({role, name, x:Math.round(cx * 1000 / innerWidth), y:Math.round(cy * 1000 / innerHeight),
          ...(el.getAttribute('aria-selected') === 'true' && {selected:true})});
      }
      return {elements, focused};
    });
  }

  // Stage labels are oracles for test assertions only. They never feed a
  // control hint, action, coordinate, form selection or navigation decision.
  async function stage() {
    return page.evaluate(() => {
      const visible = id => document.getElementById(id)?.checkVisibility();
      if (visible('usage')) return 'remaining';
      if (visible('plan')) return 'usage_detail';
      if (visible('overview')) return 'overview';
      if (visible('window')) return location.hash === '#ambiguous' ? 'ambiguous' : 'tabs';
      if (visible('matches')) return 'matches';
      if (visible('site-empty') || visible('web-empty')) return 'empty';
      if (visible('console')) return document.querySelector('#console input').value ? 'typed' : 'console';
      if (visible('waiting')) return 'loading';
      if (visible('results')) return 'results';
      return 'suggestions';
    });
  }

  // A same-document link can queue a hashchange task after Chromium accepts
  // the click. Wait for two identical paints so a new DOM cannot be paired
  // with the previous page's pixels. The fixture's page clock stays paused.
  async function settledFrame() {
    let last;
    for (let paint = 0; paint < 5; paint++) {
      const image = await page.screenshot({caret:'hide'});
      if (last?.equals(image)) return image;
      last = image;
    }
    throw new Error('The local browser did not produce a stable frame');
  }

  async function changed(before, after) {
    if (!before || before.equals(after)) return false;
    // Rasterization of a rounded corner can differ by a handful of pixels
    // after focus settles. Compare decoded pixels without changing the DOM.
    return page.evaluate(async frames => {
      const [prior, current] = await Promise.all(frames.map(async data => {
        const bytes = Uint8Array.fromBase64(data);
        const bitmap = await createImageBitmap(new Blob([bytes], {type:'image/png'}));
        const {width, height} = bitmap;
        const ctx = new OffscreenCanvas(width,height).getContext('2d');
        ctx.drawImage(bitmap,0,0);
        bitmap.close();
        return new Uint32Array(ctx.getImageData(0,0,width,height).data.buffer);
      }));
      let different = 0;
      for (let i = 0; i < prior.length; i++) {
        if (prior[i] !== current[i] && ++different > 16) return true;
      }
      return false;
    }, [before.toString('base64'), after.toString('base64')]);
  }

  const lines = createInterface({input:process.stdin, crlfDelay:Infinity, terminal:false});
  for await (const line of lines) {
    let cmd;
    try { cmd = JSON.parse(line); } catch { cmd = null; }
    const result = await execute(cmd);
    const image = await settledFrame();
    await writeFile(join(output, ++id + '.png'), image);
    const {identity, submissions} = await page.evaluate(() => ({
      identity:document.fixtureIdentity, submissions:window.submissions.splice(0),
    }));
    let searchReuseVerified = false;
    if (identity === previousDocument && cmd?.action === 'click' && cmd.text === undefined && typeof cmd.verifyPrefill === 'string' && cmd.verifyPrefill.length) {
      searchReuseVerified = await page.evaluate(({x,y,expected})=>{
        const field = document.activeElement;
        return field instanceof HTMLInputElement && field.type === 'search' &&
          !field.disabled && !field.readOnly && field.checkVisibility() &&
          document.elementFromPoint(x,y) === field && field.value === expected;
      },{x:pixel(cmd.x,viewport.width),y:pixel(cmd.y,viewport.height),expected:cmd.verifyPrefill});
    }
    for (const hash of submissions) {
      counts.submits++;
      if (hash === '#console') counts.siteSubmits++;
      else counts.webSubmits++;
    }
    if (failed || !identity || context.pages().length !== 1 || submissions.length > 1) {
      throw new Error('Unexpected browser activity in offline fixture');
    }
    const reply = {
      id, stage:await stage(), ...await controls(), searchInput:null, ...result,
      searchReuseVerified, searchDocumentChanged:identity !== previousDocument,
      submitted:submissions.length === 1, changed:await changed(previous,image), counts,
    };
    previous = image;
    previousDocument = identity;
    process.stdout.write(JSON.stringify(reply) + '\n');
  }
} finally {
  await browser.close();
}
