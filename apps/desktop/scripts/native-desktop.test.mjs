import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import config from '../src-tauri/tauri.conf.json' with { type: 'json' };
import capability from '../src-tauri/capabilities/default.json' with { type: 'json' };
import english from '../src/i18n/locales/en/tray.json' with { type: 'json' };

const source = path => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');

test('native startup preserves visibility, background and composer file drops', () => {
  const [main] = config.app.windows;
  assert.equal(main.visible, true);
  assert.equal(typeof main.backgroundColor, 'string');
  assert.notEqual(main.backgroundColor.toLowerCase(), '#ffffff');
  // The default native handler intercepts WebView2 file drops before the HTML composer.
  assert.equal(main.dragDropEnabled, false);
});

test('only the main webview receives the desktop IPC capability', () => {
  assert.ok(!capability.windows?.includes('main'), 'window-wide access would include remote children');
  assert.deepEqual(capability.webviews, ['main']);
});

test('native browser views isolate profiles and route subresources through the policy proxy', () => {
  const host = source('src-tauri/src/browser/webview_host.rs');
  assert.equal(config.bundle.macOS.minimumSystemVersion, '14.0', 'isolated data stores and policy proxies');
  assert.ok(/WebviewBuilder::new\s*\(/.test(host), 'native child WebView');
  assert.ok(/WebviewUrl::External\s*\(/.test(host), 'top-level remote document');
  assert.ok(/\.data_directory\s*\(/.test(host), 'isolated browser profile directory');
  assert.ok(/\.data_store_identifier\s*\(/.test(host), 'isolated macOS website data store');
  assert.ok(/\.proxy_url\s*\(/.test(host), 'subresource policy proxy');
  assert.ok(host.includes('--proxy-bypass-list=<-loopback>'), 'Windows must proxy loopback requests');
  assert.ok(/\.initialization_script_for_all_frames\s*\(/.test(host), 'takeover must cover embedded frames');
  assert.ok(!/\.enable_clipboard_access\s*\(/.test(host), 'remote pages need explicit clipboard permission');
  assert.ok(!host.includes('USER_TAKEOVER_TITLE_SIGNAL'), 'page titles cannot authorize takeover');
  assert.ok(!/<iframe\b/i.test(source('src/features/browser/BrowserDock.tsx')), 'use the native child WebView');
});

test('conversation deletion runs on the dedicated database writer lane', () => {
  const commands = source('src-tauri/src/commands/conversation.rs').split(/^#\[tauri::command\]/m);
  for (const name of ['delete_conversation_cmd', 'delete_conversations_batch_cmd', 'delete_all_conversations_cmd']) {
    const command = commands.find(body => body.trimStart().startsWith(`pub async fn ${name}(`));
    assert.ok(command, `missing ${name}`);
    assert.match(command, /\.db_executor\s*\.write\s*\(/, `${name} must dispatch cascading SQLite work to the writer`);
  }
});

test('all supported locales provide complete, translated tray labels', () => {
  const keys = ['showNexa', 'showCompanion', 'hideCompanion', 'lockCompanion',
    'unlockCompanion', 'resetCompanion', 'companionSettings', 'quitNexa'];
  for (const locale of ['en', 'zh-CN', 'zh-TW', 'ja', 'ko', 'fr', 'de', 'es', 'pt', 'ru']) {
    const labels = locale === 'en' ? english : JSON.parse(source(`src/i18n/locales/${locale}/tray.json`));
    for (const key of keys) {
      assert.ok(typeof labels[key] === 'string' && labels[key].trim(), `${locale} tray.${key}`);
      if (locale !== 'en') assert.notEqual(labels[key], english[key], `${locale} tray.${key} uses English fallback`);
    }
  }
});
