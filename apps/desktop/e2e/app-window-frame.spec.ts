import { expect, test } from '@playwright/test';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    localStorage.setItem('nexa-theme', 'dream');
    localStorage.setItem('last-health-check-at', String(Date.now()));
    localStorage.setItem('last-insights-at', String(Date.now()));

    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    const windowCommands: string[] = [];
    let callbackSeq = 1;
    let listenerSeq = 1;
    let maximized = false;
    let releaseWizardState: (() => void) | null = null;
    let wizardReleased = false;

    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      if (cmd.startsWith('plugin:window|')) windowCommands.push(cmd);
      switch (cmd) {
        case 'plugin:app|version':
          return '1.2.3';
        case 'plugin:event|listen': {
          const remaining = Number(localStorage.getItem('nexa-test-listener-failures') ?? '0');
          if (args.event === 'agent://heartbeat' && remaining > 0) {
            localStorage.setItem('nexa-test-listener-failures', String(remaining - 1));
            throw new Error('Native event bridge is temporarily unavailable');
          }
          const listenerId = listenerSeq++;
          listeners.set(listenerId, {
            event: String(args.event ?? ''),
            handlerId: Number(args.handler ?? 0),
          });
          return listenerId;
        }
        case 'plugin:event|unlisten':
          listeners.delete(Number(args.eventId ?? 0));
          return null;
        case 'plugin:window|is_maximized':
          return maximized;
        case 'plugin:window|toggle_maximize':
          maximized = !maximized;
          return null;
        case 'wait_for_desktop_startup':
          if (location.search.includes('slow-native')) await new Promise<void>(resolve => Object.assign(window, { finishRecovery: resolve }));
          return null;
        case 'get_wizard_state_cmd':
          if (localStorage.getItem('nexa-test-delay-wizard') === 'true' && !wizardReleased) {
            await new Promise<void>(resolve => { releaseWizardState = resolve; });
          }
          return null;
        case 'list_agent_configs_cmd':
        case 'list_conversations_cmd':
        case 'list_sources':
        case 'list_evidence_collections':
        case 'list_personas_cmd':
        case 'list_projects_cmd':
        case 'list_skills_cmd':
          return [];
        default:
          return null;
      }
    };

    (window as unknown as { __NEXA_WINDOW_COMMANDS__: string[] }).__NEXA_WINDOW_COMMANDS__ = windowCommands;
    (window as unknown as { __NEXA_ACTIVE_LISTENERS__: typeof listeners }).__NEXA_ACTIVE_LISTENERS__ = listeners;
    (window as unknown as { __releaseWizardState?: () => void }).__releaseWizardState = () => {
      wizardReleased = true;
      releaseWizardState?.();
      releaseWizardState = null;
    };
    Object.assign(window, { isTauri: true });
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke,
      metadata: { currentWindow: { label: 'main' } },
      transformCallback: (callback: (event: unknown) => void) => {
        const id = callbackSeq++;
        callbackMap.set(id, callback);
        return id;
      },
      unregisterCallback: (id: number) => callbackMap.delete(id),
      convertFileSrc: (filePath: string) => filePath,
    };
    (window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, eventId: number) => listeners.delete(eventId),
    };
  });
});

test('uses a themed window frame with working native controls', async ({ page }) => {
  await page.goto('/missing-route');

  const titlebar = page.getByTestId('app-titlebar');
  const dragRegion = page.getByTestId('app-titlebar-drag-region');
  await expect(titlebar).toBeVisible();
  await expect(dragRegion).toHaveAttribute('data-tauri-drag-region', '');

  const dreamBackground = await titlebar.evaluate((element) => getComputedStyle(element).backgroundImage);
  await page.evaluate(() => {
    document.documentElement.classList.remove('theme-dream');
    document.documentElement.classList.add('theme-light');
  });
  await expect.poll(() => titlebar.evaluate((element) => getComputedStyle(element).backgroundImage))
    .not.toBe(dreamBackground);

  const regularHeight = (await titlebar.boundingBox())!.height;
  await page.evaluate(() => document.documentElement.style.setProperty('--theme-titlebar-height', '1.8rem'));
  await expect.poll(() => titlebar.boundingBox().then(box => box?.height ?? 0)).toBeLessThan(regularHeight);
  await page.evaluate(() => { document.documentElement.dataset.cursorStyle = 'precise'; });
  await expect(page.getByRole('button', { name: 'Minimize window' })).toHaveCSS('cursor', 'crosshair');
  await page.evaluate(() => {
    document.documentElement.style.setProperty('--theme-base-font-size', '18px');
    const sample = document.createElement('div');
    sample.dataset.testid = 'theme-rem-sample';
    sample.className = 'text-sm';
    document.body.appendChild(sample);
  });
  await expect.poll(() => page.evaluate(() => getComputedStyle(document.documentElement).fontSize)).toBe('18px');
  await expect.poll(() => page.getByTestId('theme-rem-sample').evaluate(element => Number.parseFloat(getComputedStyle(element).fontSize))).toBeGreaterThan(14);

  await page.getByRole('button', { name: 'Minimize window' }).click();
  await page.getByRole('button', { name: 'Maximize window' }).click();
  await expect(page.getByRole('button', { name: 'Restore window' })).toBeVisible();
  await page.getByRole('button', { name: 'Close window' }).click();

  const commands = await page.evaluate(() =>
    (window as unknown as { __NEXA_WINDOW_COMMANDS__: string[] }).__NEXA_WINDOW_COMMANDS__,
  );
  expect(commands).toEqual(expect.arrayContaining([
    'plugin:window|minimize',
    'plugin:window|toggle_maximize',
    'plugin:window|close',
  ]));
});

test('keeps the navigation rail icon-only and centered at wide and narrow widths', async ({ page }) => {
  await page.goto('/collections');

  const rail = page.getByTestId('app-navigation-rail');
  const update = rail.getByTestId('sidebar-update-toggle');
  await expect(page).toHaveURL(/\/knowledge\?tab=collections$/);
  await expect(rail.getByRole('link', { name: 'Knowledge', exact: true })).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('heading', { name: 'Collections', exact: true })).toBeVisible();
  await expect(rail.getByRole('link', { name: 'Collections', exact: true })).toHaveCount(0);
  const controls = [
    rail.getByRole('link', { name: 'Nexa', exact: true }),
    rail.getByTestId('open-command-palette'),
    ...await rail.getByRole('navigation').getByRole('link').all(),
    rail.getByTestId('attention-inbox-toggle'),
    rail.getByTestId('remote-sidebar-link'),
    rail.getByRole('link', { name: 'Settings', exact: true }),
    update,
  ];

  for (const width of [1360, 900]) {
    await page.setViewportSize({ width, height: 800 });
    await expect(rail).toHaveCSS('width', '56px');
    const railBox = (await rail.boundingBox())!;
    const railAxis = railBox.x + railBox.width / 2;
    for (const control of controls) {
      await expect(control).toHaveText('', { useInnerText: true });
      await expect(control).toHaveAccessibleName(/\S/);
      const [target, icon] = await Promise.all([
        control.boundingBox(),
        control.locator('svg').first().boundingBox(),
      ]);
      expect(target).toMatchObject({ width: 40, height: 40 });
      expect(Math.abs(icon!.x + icon!.width / 2 - railAxis)).toBeLessThanOrEqual(1);
    }
  }

  await update.hover();
  await expect(page.getByRole('tooltip')).toContainText('v1.2.3');
  await update.click();
  await expect(page.getByTestId('sidebar-update-panel').getByText('v1.2.3', { exact: true })).toBeVisible();
  await page.keyboard.press('Escape');

  const chat = rail.getByRole('link', { name: 'Chat' });
  const tip = page.getByRole('tooltip', { name: 'Chat' });
  await chat.hover();
  await expect(tip).toBeVisible();
  await chat.click();
  await expect(tip).toHaveCount(0);
  await page.mouse.move(120, 120);
  await chat.hover();
  await expect(tip).toBeVisible();
});

test('rail icons respond to focus, hover and repeated clicks without moving their controls', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.goto('/missing-route');
  const rail = page.getByTestId('app-navigation-rail');
  const settings = rail.getByRole('link', { name: 'Settings' });
  const workflows = rail.getByRole('link', { name: 'Workflows' });
  const chat = rail.getByRole('link', { name: 'Chat' });

  await rail.getByTestId('remote-sidebar-link').focus();
  await page.keyboard.press('Tab');
  await expect(settings).toBeFocused();
  expect(await settings.locator('svg').evaluate(icon => icon.getAnimations().some(animation =>
    animation.effect instanceof KeyframeEffect && animation.effect.getKeyframes().some(frame => frame.rotate),
  ))).toBe(true);

  await workflows.hover();
  const pulses = await workflows.locator('svg rect').evaluateAll(nodes =>
    nodes.map(node => node.getAnimations()[0]?.effect?.getTiming().delay));
  expect(pulses).toHaveLength(2);
  expect(pulses[1]).toBeGreaterThan(pulses[0]!);

  const bounds = await chat.boundingBox();
  await chat.hover();
  const replay = await chat.evaluate(link => {
    const icon = link.querySelector('svg')!;
    const gestures = () => icon.getAnimations().filter(animation => animation.id === 'rail-gesture');
    const hover = gestures()[0];
    const frames = (hover.effect as KeyframeEffect).getKeyframes();
    const directions = frames.map(frame => Math.sign(parseFloat(String(frame.translate))));
    link.click();
    const first = gestures()[0];
    link.click();
    return { directions, restarted: hover !== first && first !== gestures()[0], active: gestures().length };
  });
  expect(replay).toEqual({ directions: [0, -1, 1, -1, 1, 0], restarted: true, active: 1 });
  await expect(chat).toHaveAttribute('aria-current', 'page');
  expect(await chat.boundingBox()).toEqual(bounds);

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect.poll(() => rail.evaluate(element =>
    element.getAnimations({ subtree: true }).filter(animation => animation.id === 'rail-gesture').length,
  )).toBe(0);
  await chat.click();
  await settings.hover();
  expect(await settings.locator('svg').evaluate(icon => icon.getAnimations().length)).toBe(0);
  expect(await chat.locator('svg').evaluate(icon => icon.getAnimations().length)).toBe(0);

  await page.evaluate(async () => {
    const store = '/src/lib/displayPreferenceStore.ts';
    (await import(/* @vite-ignore */ store)).updateDisplayPreferences({ motionMode: 'full' });
  });
  await chat.hover();
  expect(await chat.locator('svg').evaluate(icon =>
    icon.getAnimations().some(animation => animation.id === 'rail-gesture'))).toBe(true);
});

test('themed workspace radial menu keeps editing menus, fits edges and executes existing commands', async ({ page }, info) => {
  await page.goto('/missing-route');
  const main = page.locator('main').first();
  await expect(main).toBeVisible();
  await main.click({button:'right',position:{x:420,y:100}});
  const menu = page.getByTestId('workspace-radial-menu');
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('menuitem')).toHaveCount(5);
  await menu.screenshot({path:info.outputPath('radial-theme.png')});
  const before = await menu.locator('.workspace-radial-shape path').first().evaluate(element=>getComputedStyle(element).stroke);
  await page.evaluate(()=>document.documentElement.style.setProperty('--color-border','rgb(119, 88, 173)'));
  await expect.poll(()=>menu.locator('.workspace-radial-shape path').first().evaluate(element=>getComputedStyle(element).stroke)).not.toBe(before);
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await page.evaluate(()=>{
    const input=document.createElement('textarea'); input.dataset.testid='radial-editing-target'; input.value='Preserve editing menu';
    input.style.cssText='position:fixed;left:300px;top:150px;width:220px;height:50px'; document.querySelector('main')!.appendChild(input);
  });
  await page.getByTestId('radial-editing-target').click({button:'right'});
  await expect(menu).toBeHidden();
  await page.keyboard.press('Escape');
  await page.getByTestId('radial-editing-target').evaluate(element=>element.remove());
  await page.mouse.click(1340,75,{button:'right'});
  await expect(menu).toBeVisible();
  const box=await menu.boundingBox(); expect(box).not.toBeNull();
  expect(box!.x).toBeGreaterThanOrEqual(9); expect(box!.y).toBeGreaterThanOrEqual(9);
  expect(box!.x+box!.width).toBeLessThanOrEqual(1351); expect(box!.y+box!.height).toBeLessThanOrEqual(891);
  await menu.getByRole('menuitem',{name:'Command Palette',exact:true}).focus();
  await page.keyboard.press('Enter');
  await expect(menu).toBeHidden();
  await expect(page.getByRole('dialog',{name:'Command Palette',exact:true})).toBeVisible();
});

test('keeps native controls synchronized with the active color scheme', async ({ page }) => {
  await page.goto('/missing-route');

  await expect.poll(() => page.evaluate(() => document.documentElement.style.colorScheme))
    .toBe('dark');

  await page.evaluate(() => localStorage.setItem('nexa-active-theme-v1', 'light'));
  await page.reload();
  await expect.poll(() => page.evaluate(() => document.documentElement.style.colorScheme))
    .toBe('light');

  await page.evaluate(() => localStorage.setItem('nexa-active-theme-v1', 'midnight'));
  await page.reload();
  await expect.poll(() => page.evaluate(() => document.documentElement.style.colorScheme))
    .toBe('dark');
});

test('reveals the native window onto a branded startup surface', async ({ page }) => {
  await page.goto('/missing-route');
  await page.evaluate(() => localStorage.setItem('nexa-test-delay-wizard', 'true'));
  await page.reload({ waitUntil: 'domcontentloaded' });

  const splash = page.getByTestId('startup-splash');
  await expect(splash).toBeVisible();
  const mark = page.getByRole('status', { name: 'Loading...', exact: true }).locator('.startup-splash__logo');
  await expect(mark).toBeVisible();
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const field = mark.locator('canvas');
  await expect(field).toBeVisible();
  const initial = await field.evaluate(canvas => (canvas as HTMLCanvasElement).toDataURL());
  await expect.poll(() => field.evaluate(canvas => (canvas as HTMLCanvasElement).toDataURL())).not.toEqual(initial);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect(field).toHaveCount(0);
  expect(await mark.evaluate(el => getComputedStyle(el, '::before').maskImage)).not.toBe('none');
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await expect(field).toBeVisible();
  await page.evaluate(() => (
    window as unknown as { __releaseWizardState?: () => void }
  ).__releaseWizardState?.());
  await expect(splash).toHaveCount(0);
  await expect(page.getByText('404')).toBeVisible();
});

test('recovers from a hung startup read without entering a partially initialized workspace', async ({ page }) => {
  await page.goto('/missing-route');
  await page.evaluate(() => localStorage.setItem('nexa-test-delay-wizard', 'true'));
  await page.reload({ waitUntil: 'domcontentloaded' });
  await expect(page.getByTestId('startup-splash')).toBeVisible();
  await expect(page.getByRole('alert')).toContainText('Nexa is still starting', { timeout: 15_000 });
  await expect(page.getByText('404', { exact: true })).toHaveCount(0);
  await page.evaluate(() => localStorage.removeItem('nexa-test-delay-wizard'));
  await page.getByRole('button', { name: 'Retry', exact: true }).click();
  await expect(page.getByText('404', { exact: true })).toBeVisible();
});

test('retries failed stream subscriptions and admits the workspace with one listener per event', async ({ page }) => {
  await page.goto('/missing-route');
  await page.evaluate(() => localStorage.setItem('nexa-test-listener-failures', '1'));
  await page.reload();
  await expect.poll(() => page.evaluate(() => {
    const listeners = (window as unknown as { __NEXA_ACTIVE_LISTENERS__: Map<number, { event: string }> }).__NEXA_ACTIVE_LISTENERS__;
    return [...listeners.values()].filter(({ event }) => event.startsWith('agent://')).map(({ event }) => event).sort();
  })).toEqual(['agent://heartbeat', 'agent://run-event', 'agent://task-snapshot']);
  await expect(page.getByText('404', { exact: true })).toBeVisible();
});

test('paints the static startup surface while native recovery is pending', async ({ page }) => {
  await page.goto('/missing-route?slow-native', { waitUntil: 'domcontentloaded' });
  const status = page.getByRole('status', { name: 'Nexa', exact: true });
  await expect(status).toBeVisible();
  await expect(status).toHaveAttribute('aria-busy', 'true');
  await expect(page.getByText('404', { exact: true })).toHaveCount(0);
  await page.waitForFunction(() => 'finishRecovery' in window);
  await page.evaluate(() => (window as unknown as { finishRecovery: () => void }).finishRecovery());
  await expect(page.getByText('404', { exact: true })).toBeVisible();
});

test('offers a working reload when the interface bootstrap cannot load', async ({ page }) => {
  await page.route('**/src/bootstrap.tsx*', route => route.abort());
  await page.goto('/missing-route');
  await expect(page.getByRole('alert')).toHaveText('Unable to load Nexa.');
  await page.unroute('**/src/bootstrap.tsx*');
  await page.getByRole('button', { name: 'Reload', exact: true }).click();
  await expect(page.getByText('404', { exact: true })).toBeVisible();
});

test('keeps route module failures behind the recoverable application error screen', async ({ page }) => {
  await page.route('**/src/pages/ChatPage.tsx*', route => route.abort());
  await page.goto('/chat/route-load-probe');
  await expect(page.getByRole('heading', { name: 'Something went wrong' })).toBeVisible();
  await expect(page.getByText('Unexpected Application Error!')).toHaveCount(0);
  await page.unroute('**/src/pages/ChatPage.tsx*');
  await page.getByRole('button', { name: 'Restart', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'No AI provider configured' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Configure Provider' })).toBeVisible();
});

test('hydrates the startup surface from the last validated theme snapshot before React', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-startup-appearance-v1', JSON.stringify({
      version: 1,
      mode: 'light',
      canvas: '#fef3c7',
      panel: '#fffbeb',
      text: '#422006',
      accent: '#d97706',
      muted: '#92400e',
      tagline: 'Make the next action clear.',
    }));
  });
  await page.route('**/src/main.tsx*', route => route.abort());
  await page.goto('/missing-route', { waitUntil: 'domcontentloaded' });

  const splash = page.getByTestId('startup-splash');
  await expect(splash).toBeVisible();
  await expect(splash.locator('.startup-splash__tagline')).toHaveText('Make the next action clear.');
  await expect.poll(() => page.evaluate(() => {
    const style = getComputedStyle(document.documentElement);
    return {
      canvas: style.getPropertyValue('--startup-canvas').trim(),
      accent: style.getPropertyValue('--startup-accent').trim(),
      scheme: document.documentElement.style.colorScheme,
    };
  })).toEqual({ canvas: '#fef3c7', accent: '#d97706', scheme: 'light' });
  const canvas = splash.locator('nexa-loading-mark canvas');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect(canvas).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await expect(canvas).toHaveCount(1);
});
