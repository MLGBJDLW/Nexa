import { useInView } from 'framer-motion';
import { Heart, LoaderCircle, Moon, PartyPopper, Keyboard, Coffee, Search, PawPrint } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from '../../i18n';
import type { NormalizedCompanionPack } from '../../lib/api';
import { useReducedMotionPreference } from '../../lib/uiMotion';
import type { CompanionSettings } from '../../types/conversation';
import { readCompanionAsset } from './catalog';
import { CompanionSprite, type DecodedCompanionRuntime } from './CompanionSprite';
import { decodeImageSource, selectCompanionAnimation } from './runtime';

const poses = [
  ['idle', 'idle', 'companion.ready', Coffee],
  ['idle', 'beingPetted', 'companion.pet', Heart],
  ['coding', 'idle', 'companion.working', Keyboard],
  ['searching', 'idle', 'nav.search', Search],
  ['succeeded', 'idle', 'companion.taskFinished', PartyPopper],
  ['sleeping', 'idle', 'companion.sleep', Moon],
] as const;

export function CompanionPreview({ pack, settings }: {
  pack: NormalizedCompanionPack;
  settings: CompanionSettings;
}) {
  const { t } = useTranslation();
  const [runtime, setRuntime] = useState<DecodedCompanionRuntime | null>(null);
  const [failed, setFailed] = useState(false);
  const [pose, setPose] = useState<number>(0);
  const [replay, setReplay] = useState(0);
  const stage = useRef<HTMLDivElement>(null);
  const inView = useInView(stage);
  const systemReduced = useReducedMotionPreference();
  const [visible, setVisible] = useState(!document.hidden);
  useEffect(() => {
    const sync = () => setVisible(!document.hidden);
    document.addEventListener('visibilitychange', sync);
    return () => document.removeEventListener('visibilitychange', sync);
  }, []);
  useEffect(() => {
    let current = true;
    setFailed(false);
    void readCompanionAsset(pack.id, pack.contentHash).then(async ({ dataUrl }) => {
      if (!current) return;
      await decodeImageSource(dataUrl);
      if (current) setRuntime({ pack, asset: dataUrl });
    }).catch(() => { if (current) setFailed(true); });
    return () => { current = false; };
  }, [pack]);

  const [state, behavior] = poses[pose];
  const play = (index: number) => {
    setPose(index);
    setReplay(value => value + 1);
  };
  const idle = selectCompanionAnimation(pack, 'idle', 'idle')?.key;
  const canPet = selectCompanionAnimation(pack, 'idle', 'beingPetted')?.key !== idle;
  return <div ref={stage} className="flex min-w-0 flex-col items-center gap-1">
    <button type="button" aria-label={pack.displayName} title={canPet ? t('companion.pet') : pack.displayName} disabled={!canPet || !runtime}
      className="relative grid h-28 w-36 max-w-full place-items-center rounded-xl focus-visible:ring-2 focus-visible:ring-accent"
      onClick={() => play(1)}>
      {failed ? <span role="status" className="text-xs">{t('companion.previewUnavailable')}</span>
        : !runtime ? <LoaderCircle aria-label={t('common.loading')} size={18} className="motion-safe:animate-spin" />
        : <CompanionSprite key={replay} runtime={runtime} settings={settings} active={visible && inView}
            reducedMotion={systemReduced || settings.reducedMotion} state={state} behavior={behavior}
            className="max-h-28 w-28 max-w-full [image-rendering:pixelated]" />}
    </button>
    <div role="group" aria-label={t('preview.preview')} className="flex max-w-full flex-wrap justify-center gap-0.5">
      {poses.map(([s, b, key, Icon], index) => (
        index === 0 || selectCompanionAnimation(pack, s, b)?.key !== idle
      ) && <button key={key} type="button" aria-label={t(key)} title={t(key)}
        className="grid size-7 place-items-center rounded-md text-text-secondary transition-colors hover:bg-surface-3 aria-pressed:bg-accent/15 aria-pressed:text-accent motion-reduce:transition-none"
        aria-pressed={pose === index} onClick={() => play(index)}><Icon size={15} /></button>)}
    </div>
  </div>;
}

// Only the large preview requests a native asset. Decoding every imported
// sheet for a grid of thumbnails would multiply memory by the whole library.
export function PetThumbnail({ pack, builtin }: { pack: NormalizedCompanionPack; builtin: boolean }) {
  return builtin ? <CompanionSprite runtime={{ pack, asset: pack.spritesheetPath }}
    active={false} settings={{ animationFpsCap: 24 }} reducedMotion className="w-12 [image-rendering:pixelated]" />
    : <span className="grid size-12 place-items-center text-text-secondary"><PawPrint size={24} /></span>;
}
