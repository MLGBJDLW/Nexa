import { selectControl } from './select-control';
import { expect, test } from "@playwright/test";

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("nexa-locale", "en");

    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;
    let petSettings: Record<string, unknown> = {};
    (window as unknown as { __emitConnectionChange: () => void }).__emitConnectionChange = () => {
      for (const [id, listener] of listeners) {
        if (listener.event === 'agent-configs-changed') callbackMap.get(listener.handlerId)?.({ id, event: listener.event, payload: {} });
      }
    };
    let updateCheckCount = 0;
    const realFetch = window.fetch.bind(window);
    window.fetch = async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.includes("/repos/MLGBJDLW/Nexa/releases")) {
        return new Response(JSON.stringify([
          {
            tag_name: "nexa-monorepo-v0.10.2",
            name: "v0.10.2",
            body: "Second ranged release note.",
            draft: false,
            prerelease: false,
          },
          {
            tag_name: "nexa-monorepo-v0.10.1",
            name: "v0.10.1",
            body: "First ranged release note.",
            draft: false,
            prerelease: false,
          },
          {
            tag_name: "nexa-monorepo-v0.10.0",
            name: "v0.10.0",
            body: "Already installed release note.",
            draft: false,
            prerelease: false,
          },
        ]), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }
      return realFetch(input, init);
    };

    const invoke = async (cmd: string, _args: Record<string, unknown> = {}) => {
      switch (cmd) {
        case "plugin:app|version":
          return "0.2.9";
        case "check_update_from_source_cmd":
          updateCheckCount += 1;
          (window as unknown as { __updateCheckCount: number }).__updateCheckCount = updateCheckCount;
          (window as unknown as { __lastUpdateSource: string }).__lastUpdateSource = String(_args.source ?? "");
          (window as unknown as { __lastUpdateMirror: string }).__lastUpdateMirror = String(_args.customMirror ?? "");
          if (localStorage.getItem("e2e-update-available") === "1") {
            return {
              rid: 1,
              currentVersion: "0.10.0",
              version: "0.10.2",
              body: "Latest-only release note.",
              rawJson: localStorage.getItem('e2e-release-history') === '1' ? {
                releaseNotes: [
                  { version: '0.10.3', body: 'Future release must stay hidden.' },
                  { version: '0.10.2', body: 'Second bundled release note.' },
                  { version: '0.10.1', body: 'First bundled release note.' },
                  { version: '0.10.0', body: 'Installed release must stay hidden.' },
                ],
              } : {},
            };
          }
          return null;
        case "plugin:updater|check":
          return null;
        case 'plugin:updater|download_and_install': {
          const channel = _args.onEvent as { onmessage: (event: unknown) => void };
          const control = window as unknown as {
            __updateDownloadEvent: (event: unknown) => void;
            __finishUpdateDownload: () => void;
          };
          control.__updateDownloadEvent = event => channel.onmessage(event);
          return new Promise<void>(resolve => { control.__finishUpdateDownload = resolve; });
        }
        case "plugin:event|listen": {
          const listenerId = listenerSeq++;
          listeners.set(listenerId, {
            event: String(_args.event ?? ""),
            handlerId: Number(_args.handler ?? 0),
          });
          return listenerId;
        }
        case "plugin:event|unlisten":
          listeners.delete(Number(_args.eventId ?? 0));
          return null;
        case "get_wizard_state_cmd":
          return { completed: true };
        case "list_agent_configs_cmd":
          return JSON.parse(localStorage.getItem('e2e-synced-connections') ?? '[]');
        case "list_projects_cmd":
          return JSON.parse(localStorage.getItem('test.surfaceProjects') ?? '[]');
        case "list_conversations_cmd":
        case "list_sources":
        case "get_conversation_sources_cmd":
        case "list_checkpoints_cmd":
        case "list_user_memories_cmd":
        case "list_skills_cmd":
        case "list_personas_cmd":
        case "list_skill_change_proposals_cmd":
        case "get_web_search_status_cmd":
        case "list_mcp_servers_cmd":
          return [];
        case "live_connections_cmd":
          return localStorage.getItem('test.voiceModels') ? [
            {id:"rt",name:"Realtime",computerUseMode:"fast",duplexModels:{openAiRealtime:["gpt-realtime-2.1-mini","gpt-live-1","no-tools"]},
              toolModels:["gpt-realtime-2.1-mini","gpt-live-1"],audioOnlyModels:["gpt-live-1"]},
            {id:"qw",name:"Qwen",duplexModels:{qwenRealtime:["qwen3.5-omni-flash-realtime"]},
              toolModels:["qwen3.5-omni-flash-realtime"],audioOnlyModels:[]},
          ] : [];
        case "model_choices_cmd":
          return {connectionId:_args.connectionId, models:[
            {id:"deepseek-flash", name:"DeepSeek Flash",available:true, vision:true},
            {id:"deepseek-v4-pro", name:"DeepSeek Pro",available:true, vision:false},
          ]};
        case "list_builtin_skills_cmd":
          return [{ id: 'builtin-evidence-first', canonicalName: 'evidence-first', name: 'Evidence First', description: 'Ground answers in evidence.', content: 'Verify claims before answering.', builtin: true, enabled: localStorage.getItem('e2e-builtin-enabled') !== 'false', resources: [] }];
        case "toggle_skill_cmd":
          if (localStorage.getItem('e2e-skill-save-fails') === 'true') throw new Error('Fixture persistence failed');
          localStorage.setItem('e2e-builtin-enabled', String(_args.enabled));
          return null;
        case "list_tool_permission_policies_cmd":
          return { persisted: [], session: [] };
        case "discover_shell_environments_cmd":
          return { profiles: [
            { id: "powershell", label: "Windows PowerShell", kind: "powershell", program: "powershell.exe" },
            { id: "wsl:Ubuntu", label: "WSL · Ubuntu", kind: "wsl", program: "wsl.exe", distribution: "Ubuntu" },
          ], defaultProfileId: "powershell", warnings: [] };
        case 'control_standby_cmd': {
          if (typeof _args.enabled === 'boolean') sessionStorage.setItem('nativeStandby', String(_args.enabled));
          return sessionStorage.getItem('nativeStandby') === 'true';
        }
        case 'set_computer_use_shortcut_cmd':
          if (_args.shortcut && sessionStorage.getItem('awaitShortcut')) {
            await new Promise<void>(resolve => { (window as any).__releaseShortcut = resolve; });
          }
          return null;
        case 'take_control_launch_cmd': {
          const calls = (window as any).__launchReads ??= [];
          calls.push(Array.from(listeners.values()).map(entry=>entry.event));
          return sessionStorage.getItem('awaitShortcut') === '1';
        }
        case 'computer_use_click_review_cmd':
          if(typeof _args.enabled === 'boolean') sessionStorage.setItem('nativeReview',String(_args.enabled));
          return sessionStorage.getItem('nativeReview') === 'true';
        case 'list_desktop_monitors_cmd':
          return [{id:'private-monitor-one',width:1600,height:900,primary:true},{id:'private-monitor-two',width:1920,height:1080,primary:false}];
        case 'computer_use_action_pace_cmd': {
          if (_args.pace != null) {
            if (sessionStorage.getItem('rejectPace')) throw new Error('fixture host unavailable');
            sessionStorage.setItem('nativePace',String(_args.pace));
          }
          return sessionStorage.getItem('nativePace') ?? 'fast';
        }
        case 'computer_use_bar_enabled_cmd': return localStorage.getItem('test.computerUseMode') === 'fast';
        case "get_app_config_cmd":
          return {
            computerUseMode: localStorage.getItem('test.computerUseMode') ?? undefined,
            companion: petSettings,
            defaultSearchLimit: 20,
            minSearchSimilarity: 0.2,
            maxTextFileSize: 104857600,
            maxVideoFileSize: 2147483648,
            maxAudioFileSize: 536870912,
            confirmDestructive: false,
            shellAccessMode: "open",
            toolApprovalMode: "allow_all",
            windowCloseBehavior: "exit",
            hfMirrorBaseUrl: "https://hf-mirror.com",
            ghproxyBaseUrl: "https://mirror.ghproxy.com",
          };
        case "scan_companion_packs_cmd":
          return { packs: [], errors: [] };
        case "update_companion_settings_cmd":
          petSettings = { ...petSettings, ...(_args.patch as object) };
          for (const [id, listener] of listeners) {
            if (listener.event === 'companion://settings-changed') {
              callbackMap.get(listener.handlerId)?.({ id, event: listener.event, payload: petSettings });
            }
          }
          return petSettings;
        case "save_computer_use_mode_cmd":
          if (Object.keys(_args).join() !== 'mode') throw new Error('Unrelated settings in speed update');
          localStorage.setItem('test.computerUseMode', String(_args.mode));
          return null;
        case "save_app_config_cmd":
          (window as unknown as { __savedAppConfig?: unknown }).__savedAppConfig = _args.config;
          return null;
        case "get_index_stats":
          return { totalDocuments: 0, totalChunks: 0, ftsRows: 0 };
        case "get_privacy_config":
          return { enabled: false, excludePatterns: [], redactPatterns: [] };
        case "get_embedder_config_cmd":
          return {
            provider: "tfidf",
            apiKey: "",
            apiBaseUrl: "",
            apiModel: "",
            localModel: "",
            modelPath: "",
            vectorDimensions: 384,
          };
        case "get_ocr_config_cmd":
          return {
            enabled: false,
            minConfidence: 0.5,
            llmFallback: false,
            detectionLimit: 2048,
            useCls: false,
          };
        case "check_ocr_models_cmd":
          return false;
        default:
          return null;
      }
    };

    (
      window as unknown as { __TAURI_INTERNALS__: unknown }
    ).__TAURI_INTERNALS__ = {
      invoke,
      transformCallback: (callback: (event: unknown) => void) => {
        const id = callbackSeq++;
        callbackMap.set(id, callback);
        return id;
      },
      unregisterCallback: (id: number) => {
        callbackMap.delete(id);
      },
      convertFileSrc: (filePath: string) => filePath,
    };
    (window as unknown as { __updateCheckCount: number }).__updateCheckCount = 0;
    (window as unknown as { __lastUpdateSource: string }).__lastUpdateSource = "";

    (
      window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }
    ).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, eventId: number) => {
        listeners.delete(eventId);
      },
    };
  });
});

test("sidebar owns version and update controls without navigating away", async ({ page }, testInfo) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Appearance" }).click();

  await expect(page.getByRole("main").getByRole("heading", { name: "App update" })).toHaveCount(0);
  await page.getByTestId("sidebar-update-toggle").click();
  await expect(page.getByTestId("sidebar-update-panel")).toBeVisible();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.getByText("Update source")).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Update source" })).toHaveAttribute('data-value', "github");
  await expect(page.getByText("Current version")).toBeVisible();
  await expect(page.getByTestId("sidebar-update-panel").getByText("v0.2.9")).toBeVisible();
  await expect(page.getByTestId("sidebar-update-panel").getByRole("button", { name: "Check for Updates" })).toBeVisible();
  const select = page.getByRole('combobox', { name: 'Update source', includeHidden: true });
  await select.focus();
  await page.keyboard.press('ArrowDown');
  await expect(select).toHaveAttribute('aria-expanded', 'true');
  const arrow = select.locator('.nexa-select-chevron');
  await expect.poll(() => arrow.evaluate(el => getComputedStyle(el).transform)).toBe('matrix(-1, 0, 0, -1, 0, 0)');
  await page.screenshot({ path: testInfo.outputPath('themed-select-open.png') });
  await page.keyboard.press('Escape');
  await expect(select).toBeFocused();
  await expect(select).toHaveAttribute('aria-expanded', 'false');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  expect(await arrow.evaluate(el => getComputedStyle(el).transitionDuration)).toBe('0s');
});

for (const knownLength of [true, false]) {
  test(`update motion follows ${knownLength ? 'known' : 'unknown'} download length and installation`, async ({ page }, testInfo) => {
    await page.addInitScript(() => localStorage.setItem('e2e-update-available', '1'));
    await page.goto('/settings');
    await page.getByTestId('sidebar-update-toggle').click();
    const panel = page.getByTestId('sidebar-update-panel');
    await panel.getByRole('button', { name: 'Check for Updates' }).click();
    await panel.getByRole('button', { name: 'Download & Install' }).click();
    const indicator = page.getByTestId('sidebar-update-toggle').getByTestId('update-activity');
    await expect(indicator).toHaveAttribute('data-phase', 'downloading');
    await page.evaluate(length => {
      const control = window as unknown as { __updateDownloadEvent: (event: unknown) => void };
      control.__updateDownloadEvent({ event: 'Started', data: { contentLength: length } });
      control.__updateDownloadEvent({ event: 'Progress', data: { chunkLength: 400 } });
    }, knownLength ? 1000 : undefined);
    await expect(indicator).toHaveAttribute('data-determinate', String(knownLength));
    const progress = panel.getByRole('progressbar');
    if (knownLength) await expect(progress).toHaveAttribute('aria-valuenow', '40');
    else await expect(progress).not.toHaveAttribute('aria-valuenow');
    // Keep CSS ownership intact: disabling screenshots cancels then replays
    // infinite animations, which can outlive their CSS rule in Chromium.
    await page.screenshot({ path: testInfo.outputPath('download-motion.png'), animations: 'allow' });
    await page.evaluate(() => (window as unknown as { __updateDownloadEvent: (event: unknown) => void })
      .__updateDownloadEvent({ event: 'Progress', data: { chunkLength: 600 } }));
    if (knownLength) await expect(progress).toHaveAttribute('aria-valuenow', '99');
    await expect(indicator).toHaveAttribute('data-phase', 'downloading');
    await page.evaluate(() => (window as unknown as { __updateDownloadEvent: (event: unknown) => void })
      .__updateDownloadEvent({ event: 'Finished' }));
    await expect(indicator).toHaveAttribute('data-phase', 'installing');
    await expect(panel.getByText('Verifying and installing…')).toBeVisible();
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await expect.poll(() => indicator.evaluate(element => element.getAnimations({ subtree: true }).length)).toBe(0);
    await page.evaluate(() => (window as unknown as { __finishUpdateDownload: () => void }).__finishUpdateDownload());
    await expect(indicator).toHaveAttribute('data-phase', 'ready');
    await expect(panel.getByRole('button', { name: 'Restart Now' })).toBeVisible();
  });
}

test('update panel stays compact and fits both wide and narrow windows', async ({ page }, testInfo) => {
  await page.goto('/settings');
  await page.getByTestId('sidebar-update-toggle').click();
  const panel = page.getByTestId('sidebar-update-panel');
  await expect(panel).toBeVisible();
  const source = panel.getByRole('combobox', { name: 'Update source' });
  await expect(source).toBeVisible();
  const wide = await panel.boundingBox();
  expect(wide?.width).toBeLessThanOrEqual(560);
  expect((await source.boundingBox())?.height).toBeLessThanOrEqual(36);
  await panel.screenshot({ path: testInfo.outputPath('update-compact.png') });
  await page.setViewportSize({ width: 680, height: 820 });
  await expect(panel.getByRole('button', { name: 'Check for Updates' })).toBeVisible();
  await expect.poll(() => panel.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1);
  const narrow = await panel.boundingBox();
  expect(narrow!.x).toBeGreaterThanOrEqual(0);
  expect(narrow!.x + narrow!.width).toBeLessThanOrEqual(680);
  await panel.screenshot({ path: testInfo.outputPath('update-narrow.png') });
  await page.setViewportSize({ width: 480, height: 820 });
  await expect.poll(() => panel.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1);
  const currentVersion = await panel.getByText('Current version', { exact: true }).boundingBox();
  const status = await panel.getByText('Status', { exact: true }).boundingBox();
  expect(status!.y).toBeGreaterThan(currentVersion!.y + currentVersion!.height);
  await panel.screenshot({ path: testInfo.outputPath('update-small.png') });
});

test("close-to-tray is visible in appearance and saves immediately", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Appearance" }).click();

  const trayOption = page.locator("#settings-close-behavior");
  await expect(trayOption).toBeVisible();
  await selectControl(trayOption, "minimize_to_tray");
  await expect(trayOption).toHaveAttribute('data-value', "minimize_to_tray");
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedAppConfig?: { windowCloseBehavior?: string } }
  ).__savedAppConfig?.windowCloseBehavior)).toBe("minimize_to_tray");
});

test('control access filters projects, preserves realtime and restores the chosen read-only project', async ({page}, info) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator,'platform',{value:'Win32'});
    localStorage.setItem('test.computerUseMode','fast');
    localStorage.setItem('test.voiceModels','true');
    localStorage.setItem('test.surfaceProjects', JSON.stringify([
      {id:'available',name:'Research',archived:false,workspaceRoots:['D:/private-path']},
      {id:'archived',name:'Archive',archived:true,workspaceRoots:['D:/old']},
      {id:'empty',name:'Unbound',archived:false,workspaceRoots:[]},
    ]));
  });
  await page.goto('/settings?tab=computer_use');
  const mode = page.getByTestId('fast-surface-mode');
  const project = mode.getByTestId('fast-surface-project');
  const voice = page.getByTestId('fast-voice-picker').getByRole('combobox');
  const prefs = () => page.evaluate(()=>JSON.parse(localStorage.getItem('nexa.computerUse.preferences')!));
  await expect(mode.locator('[data-mode=auto]')).toHaveAttribute('aria-pressed','true');
  await expect(project).toContainText('No project');
  // A realtime ticket never carries a project grant. Save the voice first
  // and check that selecting a project switches to the typed route.
  await voice.click();
  await page.getByRole('option',{name:/gpt-realtime-2.1-mini/}).click();
  await expect(page.getByTestId('fast-voice-intent')).toContainText('Realtime voice controls the desktop only');
  await project.click();
  await expect(page.getByRole('option',{name:'Research'})).toBeVisible();
  await expect(page.getByRole('option',{name:/Archive|Unbound/})).toHaveCount(0);
  await page.getByRole('option',{name:'Research'}).click();
  await expect(voice).toHaveCount(0);
  await expect(mode).toContainText('Dictation is active');
  await mode.locator('[data-mode=screen]').click();
  await expect(project).toHaveCount(0);
  await expect(voice).toHaveCount(0);
  await expect(mode).toContainText('Dictation is active');
  await expect(page.getByText('Send dictated requests after a pause',{exact:true})).toBeVisible();
  await mode.locator('[data-mode=tools]').click();
  await expect(project).toContainText('Research');
  await expect(page.getByTestId('desktop-action-pace')).toHaveCount(0);
  await expect(mode).toContainText('No screenshots');
  expect(await prefs()).toMatchObject({surfaceMode:'tools',surfaceProjectId:'available',realtime:{model:'gpt-realtime-2.1-mini'}});
  expect(JSON.stringify(await prefs())).not.toContain('private-path');
  await page.reload();
  await page.setViewportSize({width:390,height:720});
  await expect(mode.locator('[data-mode=tools]')).toHaveAttribute('aria-pressed','true');
  await expect(project).toContainText('Research');
  await mode.screenshot({path:info.outputPath('control-access-tools-only.png')});
  await mode.locator('[data-mode=auto]').click();
  await expect(project).toContainText('Research');
  await expect(voice).toHaveCount(0);
  await selectControl(project, '');
  await expect(voice).toContainText('gpt-realtime-2.1-mini');
  expect((await prefs()).surfaceProjectId).toBeUndefined();
});

test('Windows standby is opt-in and the pending hotkey launch waits for registration and both listeners', async ({page}) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator,'platform',{value:'Win32'});
    (window as any).isTauri = true;
    localStorage.setItem('test.computerUseMode','fast');
    localStorage.setItem('nexa-computer-use-shortcut','Mod+Shift+Space');
  });
  await page.goto('/settings?tab=computer_use');
  const standby = page.getByTestId('control-standby').getByRole('switch');
  await expect(standby).toHaveAttribute('aria-checked','false');
  await expect(standby).toBeEnabled();
  await expect(page.getByTestId('control-standby')).toContainText('does not capture the screen or record audio');
  await standby.click();
  await expect(standby).toHaveAttribute('aria-checked','true');
  await expect(page.getByTestId('control-display-help')).toContainText('2 displays');
  await expect(page.getByTestId('control-display-help')).not.toContainText('private-monitor');
  await page.evaluate(()=>sessionStorage.setItem('awaitShortcut','1'));
  await page.reload();
  await expect(standby).toHaveAttribute('aria-checked','true');
  await expect.poll(()=>page.evaluate(()=>typeof (window as any).__releaseShortcut)).toBe('function');
  expect(await page.evaluate(()=>(window as any).__launchReads)).toBeUndefined();
  await page.evaluate(()=>(window as any).__releaseShortcut());
  await expect(page.getByTestId('computer-use-panel')).toBeVisible();
  expect(await page.evaluate(()=>(window as any).__launchReads)).toEqual([
    expect.arrayContaining(['computer-use:open','computer-use:toggle']),
  ]);
  await standby.click();
  await expect(standby).toHaveAttribute('aria-checked','false');
});

test('Windows action pace follows the native setting across reload and rejects failed writes', async ({page},info) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'platform', {value:'Win32'});
    localStorage.setItem('test.computerUseMode','fast');
  });
  await page.goto('/settings?tab=computer_use');
  const pace = page.getByTestId('desktop-action-pace');
  const review = pace.getByRole('switch',{name:'Review every desktop click'});
  await expect(review).toHaveAttribute('aria-checked','false');
  await review.click();
  await expect(review).toHaveAttribute('aria-checked','true');
  await expect(pace.getByRole('button', {name:'Fast 0 ms'})).toHaveAttribute('aria-pressed','true');
  await pace.getByRole('button', {name:'Standard 180 ms'}).click();
  await expect(pace.locator('[data-pace=standard]')).toHaveAttribute('aria-pressed','true');
  await pace.getByRole('button', {name:'Follow along 600 ms'}).click();
  await expect(pace.locator('[data-pace=follow]')).toHaveAttribute('aria-pressed','true');
  await page.reload();
  await expect(review).toHaveAttribute('aria-checked','true');
  await expect(pace.locator('[data-pace=follow]')).toHaveAttribute('aria-pressed','true');
  await page.setViewportSize({width:390,height:820});
  await pace.screenshot({path:info.outputPath('desktop-action-pace.png')});
  await page.evaluate(() => sessionStorage.setItem('rejectPace','1'));
  await pace.locator('[data-pace=fast]').click();
  await expect(pace.getByRole('alert')).toContainText('Could not confirm');
  await expect(pace.locator('[data-pace=follow]')).toHaveAttribute('aria-pressed','true');
  expect(await page.evaluate(() => (window as any).__savedAppConfig)).toBeUndefined();
});

test('Fast realtime selection excludes audio-only and tools-disabled models and keeps the text route',async({page},info)=>{
  await page.addInitScript(()=>{
    localStorage.setItem('test.computerUseMode','fast');
    localStorage.setItem('test.voiceModels','true');
  });
  await page.goto('/settings?tab=computer_use');
  const picker=page.getByTestId('fast-voice-picker');
  const model=picker.getByRole('combobox');
  await expect(model).toContainText('Use realtime automatically');
  await model.click();
  await expect(page.getByRole('option',{name:/gpt-live-1|no-tools/})).toHaveCount(0);
  await page.getByRole('option',{name:/gpt-realtime-2.1-mini/}).click();
  await expect(page.getByText('Send dictated requests after a pause',{exact:true})).toHaveCount(0);
  await page.reload();
  await expect(model).toContainText('gpt-realtime-2.1-mini');
  expect(await page.evaluate(()=>JSON.parse(localStorage.getItem('nexa.computerUse.preferences')!).realtime))
    .toEqual({connectionId:'rt',protocol:'openAiRealtime',model:'gpt-realtime-2.1-mini'});
  await expect(page.getByTestId('fast-voice-address')).toHaveCount(0);
  await expect(page.getByTestId('fast-voice-intent')).toBeVisible();
  await expect(page.getByTestId('fast-model-picker')).toContainText('Use the chat model');
  await page.screenshot({path:info.outputPath('fast-realtime-settings.png')});
  await selectControl(model,'');
  expect(await page.evaluate(()=>JSON.parse(localStorage.getItem('nexa.computerUse.preferences')!).realtime)).toBeUndefined();
});

test('Fast model selection stays local to the bar and can be reset without touching chat', async ({page}, info) => {
  await page.addInitScript(() => {
    localStorage.setItem('test.computerUseMode','fast');
    if (!localStorage.getItem('nexa.computerUse.preferences')) {
      localStorage.setItem('nexa.computerUse.preferences', JSON.stringify({observeForeground:true}));
    }
    localStorage.setItem('e2e-synced-connections', JSON.stringify([
      {id:'deep',name:'DeepSeek',provider:'deep_seek',providerEndpointId:'text:deepseek',model:'deepseek-v4-pro',apiKey:'fixture-private',baseUrl:null,isDefault:true},
    ]));
  });
  await page.goto('/settings?tab=computer_use');
  const picker=page.getByTestId('fast-model-picker');
  await expect(picker).toContainText('Use the chat model');
  await selectControl(picker.getByRole('combobox').first(),'deep');
  await selectControl(picker.getByRole('combobox').last(),'deepseek-flash');
  await expect(page.getByText('Observe the active window first',{exact:true})).toHaveCount(0);
  const stored=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('nexa.computerUse.preferences')!));
  expect((await stored()).fastModel).toEqual({connectionId:'deep',provider:'deep_seek',providerEndpointId:'text:deepseek',model:'deepseek-flash'});
  expect(await stored()).not.toHaveProperty('observeForeground');
  expect(JSON.stringify(await stored())).not.toContain('fixture-private');
  await page.reload();
  await expect(picker).toContainText('deepseek-flash');
  await page.screenshot({path:info.outputPath('control-model.png')});
  await selectControl(picker.getByRole('combobox').first(),'');
  expect((await stored()).fastModel).toBeUndefined();
  expect(await page.evaluate(() => (window as any).__savedAppConfig)).toBeUndefined();
});

test('Computer Use is opt-in, preserves approvals and links to the real tools on narrow screens', async ({ page }, info) => {
  await page.addInitScript(() => localStorage.setItem('e2e-synced-connections', JSON.stringify([
    {id:'settings-agent',name:'Settings fixture',provider:'open_ai',model:'gpt-4o',apiKey:'',baseUrl:null,isDefault:true},
  ])));
  await page.goto('/settings?tab=computer_use&surface=computer-use');
  const modes = page.getByTestId('computer-use-modes');
  await expect(modes.getByRole('radio', {name:'Standard'})).toBeChecked();
  await expect(modes.getByRole('radio', {name:'Nexa Mode'}))
    .toHaveAccessibleDescription(/submit forms without asking at each step.*Stop to interrupt/);
  await expect(modes).toContainText('tokens');
  await expect(page.getByRole('button',{name:'Open Computer Use'})).toHaveCount(0);
  await modes.getByText('Nexa Mode', {exact:true}).click();
  await expect(modes.getByRole('radio', {name:'Nexa Mode'})).toBeChecked();
  await expect(page.getByRole('link', {name:/Tool Approval/})).toContainText('Allow all');
  expect(await page.evaluate(() => (window as any).__savedAppConfig)).toBeUndefined();
  await page.screenshot({path:info.outputPath('computer-use-settings.png')});
  await page.setViewportSize({width:390,height:820});
  await page.reload();
  await expect(modes.getByRole('radio', {name:'Nexa Mode'})).toBeChecked();
  const links = page.getByRole('navigation', {name: 'Computer Use'});
  const heading = page.getByRole('heading', { name: 'Computer Use' });
  await expect(heading).toBeInViewport();
  await expect.poll(async () => {
    const navigation = await page.getByRole('combobox', { name:'Settings', exact:true }).boundingBox();
    return !!navigation && (await heading.boundingBox())!.y >= navigation.y + navigation.height;
  }).toBe(true);
  await expect(links.getByRole('link', {name:/Browser Workspace|Live observation|Duplex voice models|Chat/})).toHaveCount(0);
  await expect(page.getByText('Minimize thinking',{exact:true})).toBeVisible();
  await expect(links.getByRole('link', {name:'Desktop Pets'})).toHaveAttribute('href','/settings?tab=appearance&surface=companion');
  await expect(links.getByRole('link', {name:'Speech to Text'})).toHaveAttribute('href','/settings?tab=providers&surface=speech-to-text');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.screenshot({path:info.outputPath('computer-use-settings-narrow.png')});
  await modes.getByText('Standard', {exact:true}).click();
  await expect(modes.getByRole('radio', {name:'Standard'})).toBeChecked();
  await page.getByRole('link', {name:/Tool Approval/}).click();
  await expect(page.getByTestId('permissions-preferences-trigger')).toHaveAttribute('aria-expanded', 'true');
  await page.goBack();
  await links.getByRole('link', {name:'Speech to Text'}).click();
  await expect(page.getByTestId('speech-to-text-settings-panel')).toBeInViewport();
  await page.goBack();
  await expect(page.getByRole('button',{name:'Open Computer Use'})).toHaveCount(0);
  await modes.getByText('Nexa Mode', {exact:true}).click();
  await page.getByTestId('settings-tab-panel').getByRole('button',{name:'Open Computer Use'}).click();
  await expect(page).toHaveURL(/settings\?tab=computer_use/);
  const field=page.getByTestId('computer-use-panel').getByRole('textbox');
  await expect(field).toBeVisible();
  await field.fill('Keep this Fast request');
  await page.getByRole('link',{name:/Tool Approval/}).click();
  await expect(page).toHaveURL(/settings\?tab=appearance/);
  await expect(field).toHaveValue('Keep this Fast request');
  await page.evaluate(()=>window.dispatchEvent(new Event('nexa:toggle-computer-use')));
  await expect(page.getByTestId('computer-use-panel')).toHaveAttribute('data-collapsed','true');
  await expect(page).toHaveURL(/settings\?tab=appearance/);
});

test("desktop pet settings are visible and persist locally", async ({ page }) => {
  await page.goto("/settings?tab=appearance&surface=companion");
  const card = page.getByTestId("companion-settings-card");
  await expect(card.getByRole("heading", { name: "Miso" })).toBeVisible();
  await card.getByRole("button", { name: /Pico/ }).click();
  await card.getByRole("button", { name: "Sleep" }).click();
  await expect(card.locator('[data-animation="sleeping"][aria-label="Pico"]')).toBeVisible();
  await expect(card.getByText("Codex home")).toBeVisible();
  const enabled = card.getByRole("switch", { name: "Enable desktop pet" });
  await enabled.click();
  await expect(enabled).toBeChecked();
  await card.getByRole('tab', { name: 'Pet packs' }).press('ArrowRight');
  await card.getByRole('switch', { name: 'Reduce motion' }).click();
  await expect(card.getByRole('switch', { name: 'Walk around automatically' })).toBeDisabled();
  await card.getByRole('tab', { name: 'Tasks' }).click();
  await expect(card.getByRole('switch', { name: 'Hide task content in desktop bubbles' })).toBeChecked();
  await expect(card.getByRole('heading', { name: 'Pico' })).toBeVisible();
  expect(await page.evaluate(() => '__savedAppConfig' in window)).toBe(false);
});

test("unsupported stored update source falls back to GitHub", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("nexa-update-source", "legacy-mirror");
  });
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Appearance" }).click();

  await page.getByTestId("sidebar-update-toggle").click();
  await expect(page.getByRole("combobox", { name: "Update source" })).toHaveAttribute('data-value', "github");
  await expect
    .poll(() => page.evaluate(() => localStorage.getItem("nexa-update-source")))
    .toBe("legacy-mirror");

  await page.getByTestId("sidebar-update-panel").getByRole("button", { name: "Check for Updates" }).click();
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __lastUpdateSource: string }).__lastUpdateSource))
    .toBe("github");
});

test("release notes include every GitHub release between current and latest", async ({ page }) => {
  const rendererRequests: string[] = [];
  page.on('request', request => {
    if (request.url().includes('ReleaseNotesMarkdown')) rendererRequests.push(request.url());
  });
  await page.addInitScript(() => {
    localStorage.setItem("e2e-update-available", "1");
  });

  await page.goto("/settings");
  await page.getByTestId("sidebar-update-toggle").click();
  await page.getByTestId("sidebar-update-panel").getByRole("button", { name: "Check for Updates" }).click();

  await expect(page.locator("p").filter({ hasText: /^v0\.10\.2$/ })).toBeVisible();
  await expect(page.getByText("First ranged release note.")).toHaveCount(0);
  expect(rendererRequests).toEqual([]);
  await page.getByText("Release notes").click();
  await expect(page.getByText("First ranged release note.")).toBeVisible();
  await expect(page.getByText("Second ranged release note.")).toBeVisible();
  await expect(page.getByText("Already installed release note.")).toHaveCount(0);
  expect(rendererRequests.some(url => url.includes('ReleaseNotesMarkdown'))).toBe(true);
  await page.getByText("Release notes").click();
  await expect(page.getByText("First ranged release note.")).toHaveCount(0);
  await page.getByText("Release notes").click();
  await expect(page.getByText("First ranged release note.")).toBeVisible();
  const panel = page.getByTestId('sidebar-update-panel');
  await selectControl(panel.getByRole('combobox', { name: 'Update source' }), 'ghfast');
  await expect(page.getByText('Release notes')).toHaveCount(0);
  await panel.getByRole('button', { name: 'Check for Updates' }).click();
  await expect(page.getByText('Release notes')).toBeVisible();
  await expect(panel.locator('details > div')).toBeEmpty();
});

test('mirror updates show the complete installed-to-target release history without GitHub', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-update-available', '1');
    localStorage.setItem('e2e-release-history', '1');
    localStorage.setItem('nexa-update-source', 'ghfast');
  });
  await page.goto('/settings');
  await page.getByTestId('sidebar-update-toggle').click();
  await page.getByTestId('sidebar-update-panel').getByRole('button', { name: 'Check for Updates' }).click();
  await page.getByText('Release notes').click();
  await expect(page.getByText('First bundled release note.')).toBeVisible();
  await expect(page.getByText('Second bundled release note.')).toBeVisible();
  await expect(page.getByText('Installed release must stay hidden.')).toHaveCount(0);
  await expect(page.getByText('Future release must stay hidden.')).toHaveCount(0);
});

test("layout performs the silent startup update check", async ({ page }) => {
  await page.goto("/settings");
  await expect(page.getByTestId("sidebar-update-toggle")).toBeVisible();

  await page.waitForFunction(
    () => (window as unknown as { __updateCheckCount?: number }).__updateCheckCount === 1,
    undefined,
    { timeout: 7000 },
  );
});

test('built-in skills can be disabled, restored, and retain their state after reload', async ({ page }, testInfo) => {
  await page.goto('/settings?tab=extensions');
  await page.getByRole('button', { name: /^Skills/ }).click();
  const toggle = page.getByRole('switch', { name: 'Evidence First', exact: true });
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  await page.getByRole('button', { name: 'Disabled', exact: true }).click();
  await expect(toggle).toBeVisible();
  await page.locator('section').filter({ has: page.getByRole('heading', { name: 'Skills', exact: true }) }).screenshot({ path: testInfo.outputPath('builtin-skill-controls.png') });
  await page.reload();
  await page.getByRole('button', { name: /^Skills/ }).click();
  await expect(toggle).not.toBeChecked();
  await page.evaluate(() => localStorage.setItem('e2e-skill-save-fails', 'true'));
  await toggle.click();
  await expect(toggle).toBeEnabled();
  await expect(toggle).not.toBeChecked();
  await page.evaluate(() => localStorage.removeItem('e2e-skill-save-fails'));
  await toggle.focus();
  await page.keyboard.press('Space');
  await expect(toggle).toBeChecked();
});

test('paired connection changes refresh desktop settings without a reload', async ({ page }) => {
  await page.goto('/settings?tab=computer_use');
  await page.getByRole('navigation', {name:'Computer Use'}).getByRole('link', { name: 'Chat', exact:true }).click();
  await page.getByRole('button', { name: 'Configure Provider' }).click();
  await expect(page.getByRole('tab', { name: 'AI Providers', exact: true })).toHaveAttribute('aria-selected','true');
  await page.evaluate(() => {
    localStorage.setItem('e2e-synced-connections', JSON.stringify([{id:'synced-phone',name:'Phone connection',provider:'deep_seek',model:'deepseek-chat',apiKey:'',baseUrl:null,isDefault:true}]));
    (window as unknown as { __emitConnectionChange: () => void }).__emitConnectionChange();
  });
  await expect(page.getByText('Phone connection', { exact: true })).toBeVisible();
  await page.evaluate(() => {
    const records = JSON.parse(localStorage.getItem('e2e-synced-connections')!);
    records[0].name = 'Updated phone connection';
    localStorage.setItem('e2e-synced-connections', JSON.stringify(records));
    (window as unknown as { __emitConnectionChange: () => void }).__emitConnectionChange();
  });
  await expect(page.getByText('Updated phone connection', { exact: true })).toBeVisible();
  await expect(page.getByText('Phone connection', { exact: true })).toHaveCount(0);
  // The URL still names Providers after a manual tab change. Following a
  // fresh setup link must bring back the provider list and open voice setup.
  await page.getByRole('tab', { name: 'Computer Use', exact: true }).click();
  await page.getByRole('link', { name: 'Duplex voice models' }).click();
  await expect(page.getByTestId('duplex-model-setup')).toBeInViewport();
});

test("settings agent behavior controls use the selected locale", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Appearance" }).click();
  await selectControl(page.getByLabel("Language", { exact: true }), "zh-CN");
  await page.getByTestId('permissions-preferences-trigger').click();

  await expect(page.getByText("Shell 权限模式")).toBeVisible();
  await expect(page.getByText("工具审批")).toBeVisible();
  await page.getByRole('combobox', { name: '工具审批', exact: true }).click();
  await expect(page.getByRole('option', { name: '全部允许', exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: '全部拒绝', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByText("已记住的决定")).toBeVisible();
  await expect(page.getByText("暂无已记住的审批决定。")).toBeVisible();
  await expect(page.getByText("Tool Approval")).toHaveCount(0);
});


test("shell discovery saves WSL and compact sections work on a narrow window", async ({ page }, testInfo) => {
  await page.goto('/settings');
  const select = page.locator('#default-shell');
  await expect(select).toBeEnabled();
  await selectControl(select, 'wsl:Ubuntu');
  await page.getByTestId('shell-settings').getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { defaultShell?: string } }).__savedAppConfig?.defaultShell)).toBe('wsl:Ubuntu');
  const disclosure = page.getByTestId('display-preferences-trigger');
  await expect(disclosure).toHaveAttribute('aria-expanded', 'false');
  await disclosure.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('ui-font-select')).toBeVisible();
  await disclosure.click();
  await expect(page.getByTestId('ui-font-select')).toHaveCount(0);
  await page.getByTestId('settings-page').screenshot({ path: testInfo.outputPath('settings-compact.png') });
  await page.setViewportSize({ width: 680, height: 820 });
  await expect(select).toBeVisible();
  const overflow = await page.getByTestId('settings-page').evaluate(el => el.scrollWidth > el.clientWidth + 1);
  expect(overflow).toBe(false);
  await page.getByTestId('settings-page').screenshot({ path: testInfo.outputPath('settings-narrow.png') });
});


test('mirror sources persist and forward the custom prefix to the native updater', async ({ page }) => {
  await page.goto('/settings');
  await page.getByTestId('sidebar-update-toggle').click();
  const panel = page.getByTestId('sidebar-update-panel');
  const source = panel.getByRole('combobox', { name: 'Update source' });
  await selectControl(source, 'ghfast');
  await panel.getByRole('button', { name: 'Check for Updates' }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __lastUpdateSource: string }).__lastUpdateSource)).toBe('ghfast');
  await selectControl(source, 'custom');
  await panel.getByRole('textbox', { name: 'Mirror base URL' }).fill('https://mirror.example/proxy');
  await panel.getByRole('button', { name: 'Check for Updates' }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __lastUpdateMirror: string }).__lastUpdateMirror)).toBe('https://mirror.example/proxy');
  await page.reload();
  await page.getByTestId('sidebar-update-toggle').click();
  await expect(source).toHaveAttribute('data-value', 'custom');
  await expect(panel.getByRole('textbox', { name: 'Mirror base URL' })).toHaveValue('https://mirror.example/proxy');
});
