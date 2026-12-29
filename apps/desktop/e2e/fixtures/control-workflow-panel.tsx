// Render the native status webview's real panel using the same owner-bound
// action channel in Playwright. IPC only is simulated.
import { createRoot } from 'react-dom/client';
import { I18nProvider } from '../../src/i18n';
import { ComputerUsePanel } from '../../src/features/computerUse/ComputerUsePanel';
import type { ComputerPanelAction, ComputerPanelView } from '../../src/features/computerUse/panel';

export function panelRenderer() {
  const mount = document.createElement('div');
  mount.style.cssText = 'position:fixed;top:12%;left:25%;width:560px;height:480px;z-index:99999';
  document.body.append(mount);
  const root = createRoot(mount);
  return (view: ComputerPanelView | null, post: (action: ComputerPanelAction) => void) =>
    root.render(view ? <I18nProvider><ComputerUsePanel view={view} dispatch={async action => post(action)} /></I18nProvider> : null);
}
