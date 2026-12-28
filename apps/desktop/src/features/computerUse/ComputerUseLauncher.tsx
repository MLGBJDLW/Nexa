import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useFastActivity } from './FastWorkspace';
import { toast } from 'sonner';
import { ComputerUseGlyph } from '../../components/ComputerUseGlyph';
import { railIconMotion } from '../../components/railIconMotion';
import { useTranslation } from '../../i18n';
import { useAppCommand } from '../../lib/appCommands';
import { readComputerShortcut, usePaletteShortcut, validComputerShortcut } from '../../lib/shortcuts';
import { readComputerPreferences, TOGGLE_EVENT } from './panel';
import { LauncherPet } from './PanelAvatar';
import './computerUsePanel.css';

/** Only the main application mounts a launcher. Secondary windows cannot
 * register a shortcut or start a separate chat runtime. */
export function ComputerUseLauncher() {
  const { bar, setBar } = useFastActivity();
  const { t } = useTranslation();
  const palette = usePaletteShortcut();
  const [fast, setFast] = useState(false);
  const [pet, setPet] = useState(() => readComputerPreferences().pet !== false);
  const [hovered, setHovered] = useState(false);
  useEffect(() => {
    const sync = () => setPet(readComputerPreferences().pet !== false);
    window.addEventListener('nexa:fast-preferences', sync);
    return () => window.removeEventListener('nexa:fast-preferences', sync);
  }, []);
  useEffect(() => {
    let revision = 0;
    const refresh = () => {
      const ticket = ++revision;
      void invoke<boolean>('computer_use_bar_enabled_cmd')
        .then((enabled) => {
          if (ticket === revision) setFast(enabled === true);
        })
        .catch(() => {
          if (ticket === revision) setFast(false);
        });
    };
    window.addEventListener('nexa:computer-use-changed', refresh);
    refresh();
    return () => {
      revision++;
      window.removeEventListener('nexa:computer-use-changed', refresh);
    };
  }, []);
  const toggle = useCallback(() => {
    setBar((current) =>
      current
        ? { ...current, collapsed: !current.collapsed }
        : { owner: crypto.randomUUID(), collapsed: false },
    );
  }, [setBar]);
  const open = useCallback(() => {
    setBar((current) => ({ owner: current?.owner ?? crypto.randomUUID(), collapsed: false }));
  }, [setBar]);
  useAppCommand({
    id: 'chat.computerUse',
    label: 'settings.computerUseOpen',
    keywords: 'computer use fast control voice 电脑操作 浮窗 快速 语音',
    enabled: fast,
    run: toggle,
  });
  useEffect(() => {
    if (!fast) setBar(null);
  }, [fast, setBar]);
  const last = useRef(toggle);
  const standbyLaunch = useRef<Promise<boolean> | undefined>(undefined);
  const standbyConsumed = useRef(false);
  last.current = toggle;
  useEffect(() => {
    if (!fast) return;
    let active = true;
    let liveGesture = false;
    const launch = () => {
      if (active) { liveGesture = true; last.current(); }
    };
    const reveal = () => {
      if (active) { liveGesture = true; open(); }
    };
    window.addEventListener(TOGGLE_EVENT, launch);
    const unlisten = isTauri() ? listen('computer-use:toggle', launch) : null;
    window.addEventListener('nexa:open-computer-use', reveal);
    const unlistenOpen = isTauri() ? listen('computer-use:open', reveal) : null;
    void unlistenOpen?.catch(() => {});
    void unlisten?.catch(() => {});
    const shortcut = readComputerShortcut();
    if (isTauri() && validComputerShortcut(shortcut, palette)) {
      const registered = invoke('set_computer_use_shortcut_cmd', { shortcut });
      void registered.catch(error => {
        if (active) toast.error(t('shortcuts.invalid'), { description:String(error) });
      });
      // Consume the startup handoff only once both native event channels and
      // the global shortcut are ready. A late handoff cannot toggle away a
      // panel the user has already opened with a fresh gesture.
      if (navigator.platform.startsWith('Win')) {
        void Promise.all([registered,unlisten,unlistenOpen]).then(async () => {
          if (!active || standbyConsumed.current) return;
          standbyLaunch.current ??= invoke<boolean>('take_control_launch_cmd');
          const pending = await standbyLaunch.current;
          if (!active || standbyConsumed.current) return;
          standbyConsumed.current = true;
          if (pending === true && !liveGesture) launch();
        }).catch(() => { standbyLaunch.current = undefined; });
      }
    }
    return () => {
      active = false;
      window.removeEventListener('nexa:open-computer-use', reveal);
      window.removeEventListener(TOGGLE_EVENT, launch);
      void unlisten?.then((remove) => remove()).catch(() => {});
      void unlistenOpen?.then((remove) => remove()).catch(() => {});
      if (isTauri()) void invoke('set_computer_use_shortcut_cmd', { shortcut: null }).catch(() => {});
    };
  }, [fast, open, palette, t]);
  if (!fast) return null;
  const expanded = !!bar && !bar.collapsed;
  const label = expanded
    ? [t('nav.collapse'), t('settings.computerUse')].join(' · ')
    : t('settings.computerUseOpen');
  return (
    <button
      type="button"
      data-testid="open-computer-use-panel"
      onClick={toggle}
      {...(pet ? { onPointerEnter: () => setHovered(true) } : railIconMotion('pointer'))}
      onPointerLeave={() => setHovered(false)}
      aria-label={label}
      aria-expanded={expanded}
      className="cu-launcher grid size-10 shrink-0 place-items-center rounded-md transition-colors"
    >
      {pet ? <LauncherPet hovered={hovered} /> : <ComputerUseGlyph size={19} fast />}
    </button>
  );
}
