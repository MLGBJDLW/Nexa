import { listen } from '@tauri-apps/api/event';
import { useEffect, useState } from 'react';
import { ComputerUseGlyph } from '../../components/ComputerUseGlyph';
import { getCompanionSettings, type CompanionState } from '../../lib/api';
import { useReducedMotionPreference } from '../../lib/uiMotion';
import type { CompanionSettings } from '../../types/conversation';
import { CompanionSprite, type DecodedCompanionRuntime } from '../companion/CompanionSprite';
import { DEFAULT_COMPANION_SETTINGS } from '../companion/defaults';
import { decodeImageSource } from '../companion/runtime';

/** Reuse the chosen pack, without opening another desktop window, tracking
 * the pointer or sending the chat transcript to the pet. */
export function PanelAvatar({pet, state, fast}: {pet?: boolean; state: CompanionState; fast: boolean}) {
  const [settings,setSettings] = useState(DEFAULT_COMPANION_SETTINGS);
  const [runtime,setRuntime] = useState<DecodedCompanionRuntime | null>(null);
  const [visible,setVisible] = useState(!document.hidden);
  const [catalog,setCatalog] = useState(0);
  const reduced = useReducedMotionPreference();
  const enabled = pet ?? settings.enabled;
  useEffect(() => {
    if (pet === false) return;
    let current = true;
    let revision = 0;
    const update = (settings?: CompanionSettings | null) => {
      const request = ++revision;
      if (settings) { setSettings(settings); return; }
      void getCompanionSettings().then(value => {
        if (current && value && request === revision) setSettings(value);
      }).catch(() => {});
    };
    const subscriptions = [
      listen<CompanionSettings | null>('companion://settings-changed', e => { if (current) update(e.payload); }),
      listen('companion://catalog-changed', () => { if (current) setCatalog(value => value + 1); }),
    ];
    subscriptions.forEach(subscription => void subscription.catch(() => {}));
    const sync = () => setVisible(!document.hidden);
    document.addEventListener('visibilitychange',sync);
    update();
    return () => {
      current = false;
      document.removeEventListener('visibilitychange',sync);
      subscriptions.forEach(subscription => void subscription.then(dispose => dispose()).catch(() => {}));
    };
  }, [pet]);
  useEffect(() => {
    setRuntime(null);
    if (!enabled) return;
    let current = true;
    void (async () => {
      const {builtinPets} = await import('../companion/builtins');
      let pack = builtinPets.find(pack => pack.id === settings.selectedPetId);
      let asset = pack?.spritesheetPath;
      if (!pack && (settings.enabled || settings.selectedPetId)) {
        const {scanCompanionPacks,readCompanionAsset} = await import('../companion/catalog');
        const catalog = await scanCompanionPacks();
        if (!current) return;
        pack = catalog.packs.find(item => item.id === settings.selectedPetId) ?? catalog.packs[0];
        if (pack) asset = (await readCompanionAsset(pack.id, pack.contentHash)).dataUrl;
      }
      pack ??= builtinPets[0];
      asset ??= pack.spritesheetPath;
      if (!current) return;
      await decodeImageSource(asset);
      if (current) setRuntime({pack,asset});
    })().catch(() => { /* Damaged packs keep the functional Nexa mark. */ });
    return () => { current = false; };
  }, [catalog,enabled,settings.enabled,settings.selectedPetId,settings.codexImportPath]);

  if (!enabled || !runtime) return <span className="cu-orbit" aria-hidden>
    <ComputerUseGlyph size={21} fast={fast}/>
  </span>;
  return <CompanionSprite className="cu-pet" runtime={runtime} settings={settings}
    reducedMotion={reduced || settings.reducedMotion} state={state}
    active={visible && (state !== 'idle' || settings.idleActions)}/>;
}
