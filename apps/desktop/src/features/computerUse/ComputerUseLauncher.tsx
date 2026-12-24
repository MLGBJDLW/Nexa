import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useCallback, useEffect, useRef } from 'react';
import { useNavigate } from 'react-router';
import { toast } from 'sonner';
import { ComputerUseGlyph } from '../../components/ComputerUseGlyph';
import { useTranslation } from '../../i18n';
import { runAppCommand } from '../../lib/appCommands';
import { readComputerShortcut, usePaletteShortcut, validComputerShortcut } from '../../lib/shortcuts';
import { TOGGLE_EVENT } from './panel';

/** Only the main application mounts a launcher. Secondary windows cannot
 * register a shortcut or start a separate chat runtime. */
export function ComputerUseLauncher() {
  const navigate = useNavigate();
  const {t} = useTranslation();
  const palette = usePaletteShortcut();
  const toggle = useCallback(() => {
    if (!runAppCommand('chat.computerUse')) navigate('/chat', { state: {pendingChatAction: 'computerUse'} });
  }, [navigate]);
  const last = useRef(toggle);
  last.current = toggle;
  useEffect(() => {
    let active = true;
    const launch = () => { if (active) last.current(); };
    window.addEventListener(TOGGLE_EVENT, launch);
    const unlisten = isTauri() ? listen('computer-use:toggle', launch) : null;
    const unlistenOpen = isTauri() ? listen('computer-use:open', () => {
      if (active && window.dispatchEvent(new Event('nexa:open-computer-use', {cancelable:true}))) {
        navigate('/chat', { state: {pendingChatAction: 'computerUse'} });
      }
    }) : null;
    void unlistenOpen?.catch(() => {});
    void unlisten?.catch(() => {});
    return () => {
      active = false;
      window.removeEventListener(TOGGLE_EVENT, launch);
      void unlisten?.then(remove => remove()).catch(() => {});
      void unlistenOpen?.then(remove => remove()).catch(() => {});
    };
  }, [navigate]);
  useEffect(() => {
    const shortcut = readComputerShortcut();
    if (!isTauri() || !validComputerShortcut(shortcut, palette)) return;
    void invoke('set_computer_use_shortcut_cmd', {shortcut})
      .catch(error => toast.error(t('shortcuts.invalid'), {description:String(error)}));
  }, [palette, t]);
  return <button type="button" data-testid="open-computer-use-panel" onClick={toggle}
    title={t('settings.computerUseOpen')} aria-label={t('settings.computerUseOpen')}
    className="grid size-10 shrink-0 place-items-center rounded-md text-text-tertiary transition-colors hover:bg-surface-2 hover:text-text-primary">
    <ComputerUseGlyph size={19}/>
  </button>;
}
