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
  last.current = toggle;
  useEffect(() => {
    if (!fast) return;
    let active = true;
    const launch = () => {
      if (active) last.current();
    };
    window.addEventListener(TOGGLE_EVENT, launch);
    const unlisten = isTauri() ? listen('computer-use:toggle', launch) : null;
    window.addEventListener('nexa:open-computer-use', open);
    const unlistenOpen = isTauri() ? listen('computer-use:open', open) : null;
    void unlistenOpen?.catch(() => {});
    void unlisten?.catch(() => {});
    return () => {
      active = false;
      window.removeEventListener('nexa:open-computer-use', open);
      window.removeEventListener(TOGGLE_EVENT, launch);
      void unlisten?.then((remove) => remove()).catch(() => {});
      void unlistenOpen?.then((remove) => remove()).catch(() => {});
    };
  }, [fast, open]);
  useEffect(() => {
    if (!fast) return;
    const shortcut = readComputerShortcut();
    if (!isTauri()) return;
    if (validComputerShortcut(shortcut, palette)) {
      void invoke('set_computer_use_shortcut_cmd', { shortcut }).catch((error) =>
        toast.error(t('shortcuts.invalid'), { description: String(error) }),
      );
    }
    return () => {
      void invoke('set_computer_use_shortcut_cmd', { shortcut: null }).catch(() => {});
    };
  }, [fast, palette, t]);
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
