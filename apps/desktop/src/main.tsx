import { runLocalStorageMigrations } from "./lib/localStorageMigrations";
import "./lib/motionPreference";
import "@fontsource-variable/inter";
import "./index.css";
import { invoke, isTauri } from '@tauri-apps/api/core';
import { relaunch } from '@tauri-apps/plugin-process';
import { legacyDuplexPreference } from './features/live/duplexPreference';

let nativeStartupFailed = false;
async function start() {
  runLocalStorageMigrations();
  // Parse the UI while the host opens its databases. Mounting and all host
  // consumers still wait for the native gate and any preference migration.
  const ready = isTauri() ? invoke('wait_for_desktop_startup').catch(error => {
    nativeStartupFailed = true;
    throw error;
  }) : Promise.resolve();
  const [, { mountApp }] = await Promise.all([ready, import('./bootstrap')]);
  if (isTauri() && legacyDuplexPreference('desktop')) {
    const { readDesktopDuplexPreference } = await import('./features/live/desktopLiveTransport');
    await readDesktopDuplexPreference().catch(error => console.warn('Could not migrate voice settings', error));
  }
  mountApp();
}

void start().catch((error: unknown) => {
  console.error('Unable to load the Nexa interface', error);
  const root = document.getElementById('root');
  if (!root) return;
  const message = document.createElement('p');
  message.setAttribute('role', 'alert');
  message.textContent = 'Unable to load Nexa.';
  const retry = document.createElement('button');
  retry.type = 'button';
  retry.textContent = nativeStartupFailed ? 'Restart Nexa' : 'Reload';
  retry.onclick = () => nativeStartupFailed ? void relaunch() : window.location.reload();
  root.replaceChildren(message, retry);
});
