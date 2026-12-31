import { listen } from '@tauri-apps/api/event';
import { useEffect, useReducer, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { Hand, PawPrint, Shuffle, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { Logo } from '../../components/Logo';
import {
  getCompanionSettings,
  showCompanion,
  updateCompanionSettings,
  type CompanionState,
} from '../../lib/api';
import { useReducedMotionPreference } from '../../lib/uiMotion';
import type { CompanionSettings } from '../../types/conversation';
import { CompanionSprite, type DecodedCompanionRuntime } from '../companion/CompanionSprite';
import { DEFAULT_COMPANION_SETTINGS } from '../companion/defaults';
import { decodeImageSource, reduceCompanionBehavior } from '../companion/runtime';
import { builtinPets } from '../companion/builtins';

// A built-in can be rendered on the first paint, before the settings IPC or
// custom pack decoder has returned. The slot never changes size while loading.
const fallback = { pack: builtinPets[0], asset: builtinPets[0].spritesheetPath };

/** Reuse the chosen pack, without opening another desktop window, tracking
 * the pointer or sending the chat transcript to the pet. */
function useBarCharacter(enabled: boolean) {
  const [settings, setSettings] = useState(DEFAULT_COMPANION_SETTINGS);
  const [runtime, setRuntime] = useState<DecodedCompanionRuntime>(fallback);
  const [visible, setVisible] = useState(!document.hidden);
  const [catalog, setCatalog] = useState(0);
  const reduced = useReducedMotionPreference();
  useEffect(() => {
    if (!enabled) return;
    let current = true;
    let revision = 0;
    const update = (settings?: CompanionSettings | null) => {
      const request = ++revision;
      if (settings) {
        setSettings(settings);
        return;
      }
      void getCompanionSettings()
        .then((value) => {
          if (current && value && request === revision) setSettings(value);
        })
        .catch(() => {});
    };
    const subscriptions = [
      listen<CompanionSettings | null>('companion://settings-changed', (e) => {
        if (current) update(e.payload);
      }),
      listen('companion://catalog-changed', () => {
        if (current) setCatalog((value) => value + 1);
      }),
    ];
    subscriptions.forEach((subscription) => void subscription.catch(() => {}));
    const sync = () => setVisible(!document.hidden);
    document.addEventListener('visibilitychange', sync);
    // The panel can be restored while this optional avatar is disabled.
    sync();
    update();
    return () => {
      current = false;
      document.removeEventListener('visibilitychange', sync);
      subscriptions.forEach((subscription) => void subscription.then((dispose) => dispose()).catch(() => {}));
    };
  }, [enabled]);
  useEffect(() => {
    if (!enabled) return;
    let current = true;
    void (async () => {
      let pack = builtinPets.find((pack) => pack.id === settings.selectedPetId);
      let asset = pack?.spritesheetPath;
      if (!pack && (settings.enabled || settings.selectedPetId)) {
        const { scanCompanionPacks, readCompanionAsset } = await import('../companion/catalog');
        const catalog = await scanCompanionPacks();
        if (!current) return;
        pack = catalog.packs.find((item) => item.id === settings.selectedPetId) ?? catalog.packs[0];
        if (pack) asset = (await readCompanionAsset(pack.id, pack.contentHash)).dataUrl;
      }
      pack ??= builtinPets[0];
      asset ??= pack.spritesheetPath;
      if (!current) return;
      await decodeImageSource(asset);
      if (current) setRuntime({ pack, asset });
    })().catch(() => {
      if (current) setRuntime(fallback);
    });
    return () => {
      current = false;
    };
  }, [catalog, enabled, settings.enabled, settings.selectedPetId, settings.codexImportPath]);
  return { settings, setSettings, runtime, reduced, visible };
}

export function LauncherPet({ hovered }: { hovered: boolean }) {
  const { runtime, settings, reduced, visible } = useBarCharacter(true);
  return (
    <span
      aria-hidden="true"
      style={{ '--cu-ratio': runtime.pack.frame.width / runtime.pack.frame.height } as CSSProperties}
    >
      <CompanionSprite
        className="cu-launcher-pet"
        runtime={runtime}
        settings={settings}
        state="idle"
        behavior={hovered ? 'waving' : 'idle'}
        active={visible && hovered}
        reducedMotion={reduced || settings.reducedMotion}
      />
    </span>
  );
}

export function usePanelAvatar(pet: boolean | undefined, state: CompanionState, answered: boolean, extra?: (close:()=>void)=>ReactNode) {
  const { t } = useTranslation();
  // Choosing a character for the bar does not start the standalone pet.
  const enabled = pet !== false;
  const { settings, setSettings, runtime, reduced, visible } = useBarCharacter(enabled);
  const [behavior, interact] = useReducer(reduceCompanionBehavior, 'idle');
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState(false);
  const actions = useRef<HTMLDivElement>(null);

  useEffect(() => {
    interact({ type: 'taskStateChanged', state });
    if (!enabled || state === 'waitingForApproval') setOpen(false);
  }, [state, enabled]);
  useEffect(() => {
    if (answered) interact({ type: 'idleGesture', gesture: 'wave' });
  }, [answered]);
  useEffect(() => {
    if (!open) return;
    actions.current?.querySelector('button')?.focus({ preventScroll: true });
    const outside = (e: PointerEvent) => {
      if (e.target instanceof Node && !actions.current?.contains(e.target)) setOpen(false);
    };
    document.addEventListener('pointerdown', outside, true);
    return () => document.removeEventListener('pointerdown', outside, true);
  }, [open]);
  async function change(action: 'next' | 'show') {
    if (saving) return;
    setSaving(true);
    setError(false);
    try {
      if (action === 'next') {
        const { scanCompanionPacks } = await import('../companion/catalog');
        const { packs } = await scanCompanionPacks();
        const index = packs.findIndex((pack) => pack.id === runtime.pack.id);
        const next = packs[(index + 1) % packs.length];
        const saved = await updateCompanionSettings({ selectedPetId: next.id });
        if (!saved || saved.selectedPetId !== next.id) throw new Error();
        setSettings(saved);
      } else {
        if (!settings.enabled) setSettings(await updateCompanionSettings({ enabled: true }));
        await showCompanion();
      }
      setOpen(false);
    } catch {
      setError(true);
    } finally {
      setSaving(false);
    }
  }
  const once = [
    'clicked',
    'dropped',
    'waving',
    'beingPetted',
    'reactingToSuccess',
    'reactingToFailure',
  ].includes(behavior);
  const image = enabled ? (
    <span
      aria-hidden="true"
      className="cu-character"
      style={{ '--cu-ratio': runtime.pack.frame.width / runtime.pack.frame.height } as CSSProperties}
    >
      <CompanionSprite
        className="cu-pet"
        runtime={runtime}
        settings={settings}
        reducedMotion={reduced || settings.reducedMotion}
        state={state}
        behavior={behavior}
        terminal={once}
        onAnimationComplete={() => {
          if (once) interact({ type: 'animationCompleted' });
        }}
        active={visible && (behavior !== 'idle' || state !== 'idle' || settings.idleActions)}
      />
    </span>
  ) : (
    <span className="cu-orbit" aria-hidden>
      <Logo size={29} decorative />
    </span>
  );
  const menu = enabled && open && (
    <div ref={actions} role="group" aria-label={t('companion.actions')} className="cu-pet-actions">
      <button
        type="button"
        onClick={() => {
          interact({ type: 'clicked', clickCount: 3 });
          setOpen(false);
        }}
      >
        <Hand size={15} />
        {t('companion.pet')}
      </button>
      <button type="button" disabled={saving} onClick={() => void change('next')}>
        <Shuffle size={15} />
        {t('companion.nextPet')}
      </button>
      <button type="button" disabled={saving} onClick={() => void change('show')}>
        <PawPrint size={15} />
        {t(settings.enabled ? 'companion.displayMode' : 'companion.enabled')}
      </button>
      {extra?.(()=>setOpen(false))}
      <button type="button" aria-label={t('common.close')} onClick={() => setOpen(false)}>
        <X size={15} />
      </button>
      {error && <span role="alert">{t('companion.actionFailed')}</span>}
    </div>
  );
  return { enabled, image, interact, menu, open, setOpen, reduced: reduced || settings.reducedMotion, name: enabled ? runtime.pack.displayName : 'Nexa' };
}
