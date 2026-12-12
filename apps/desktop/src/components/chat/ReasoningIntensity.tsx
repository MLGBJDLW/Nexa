import { useEffect, useId, useRef, useState, type ReactNode, type CSSProperties, type PointerEvent } from 'react';
import { AnimatePresence, motion, useSpring, useTransform } from 'framer-motion';
import { Timer, List, SlidersHorizontal } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { updateDisplayPreferences, useDisplayPreferences } from '../../lib/displayPreferences';
import { useReducedMotionPreference } from '../../lib/uiMotion';
import type { ServiceTier } from '../../features/models/modelChoices';
import './reasoningIntensity.css';

export interface IntensityOption { key: string; label: string }

// Keep effort colors stable when a provider offers only a subset of levels.
const EFFORT_COLORS: Record<string, string> = {
  'native-default': 'var(--color-text-tertiary)',
  off: 'var(--color-text-tertiary)',
  'effort:none': 'var(--color-text-tertiary)',
  'effort:minimal': '#7199a6',
  'effort:low': '#68a99a',
  'effort:medium': '#c2a167',
  'effort:high': '#c9827e',
  'effort:xhigh': '#a78ac4',
  'effort:max': '#b776aa',
  'effort:ultra': '#cc7fa2',
  'effort:persistent': '#9475dd',
  on: 'var(--color-accent)',
};
const SPRING = { type: 'spring' as const, stiffness: 380, damping: 32, mass: 0.6 };
const RANGE_KEYS = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'];
const HELIX_PERIOD = 140;
const helixY = (x: number, phase = 0) => 16 + Math.sin(x / HELIX_PERIOD * Math.PI * 2 + phase) * 11;
// One extra period lets the browser translate a fixed drawing seamlessly. The
// previous SMIL paths and endpoints rebuilt SVG geometry on every frame.
const helixPath = (phase: number) => Array.from({ length: 73 }, (_, index) => {
  const x = index / 48 * 280;
  return `${index ? 'L' : 'M'}${x.toFixed(2)},${helixY(x, phase).toFixed(2)}`;
}).join(' ');
const STRANDS = [0, Math.PI].map(helixPath);
const RUNGS = Array.from({ length: 15 }, (_, index) => {
  const x = 10 + index * 260 / 14;
  return { left: `${x / 280 * 100}%`, delay: `calc(var(--helix-period) * ${-x / HELIX_PERIOD})`, scale: Math.sin(x / HELIX_PERIOD * Math.PI * 2) };
});

function ReasoningBond({ reducedMotion }: { reducedMotion: boolean }) {
  const highlight = useId();
  return <span className="nexa-intensity-bond" data-reduced-motion={reducedMotion} aria-hidden="true">
    {RUNGS.map(({ left, delay, scale }, index) => <span key={index} className="nexa-intensity-rung"
      style={{ left, animationDelay: delay, transform: `scaleY(${scale})` }} />)}
    <svg className="nexa-intensity-strands" viewBox="0 0 420 32" preserveAspectRatio="none">
      <defs>
        <linearGradient id={highlight} x1="0%" y1="0%" x2="0%" y2="100%">
          <stop offset="0%" stopColor="white" />
          <stop offset="45%" stopColor="var(--intensity-color)" />
          <stop offset="100%" stopColor="var(--color-text-primary)" stopOpacity=".8" />
        </linearGradient>
      </defs>
      {STRANDS.map((path, index) => <path key={index} d={path} stroke={index ? `url(#${highlight})` : undefined} />)}
    </svg>
    {RUNGS.filter((_, index) => index % 4 === 1).map(({ left, delay, scale }, index) => <span key={index}
      className="nexa-intensity-spark" style={{ left, animationDelay: delay, transform: `translateY(${scale * 6.1875}px)` }} />)}
  </span>;
}

interface ReasoningIntensityProps {
  options: IntensityOption[];
  selectedKey: string;
  onSelect: (key: string) => void | boolean | Promise<void | boolean>;
  serviceTier?: ServiceTier | null;
  previousLevel?: string;
  children: ReactNode;
}

const PERSISTENT = 'effort:persistent';

export function ReasoningIntensity(props: ReasoningIntensityProps) {
  // Discard in-flight gestures and optimistic state if the available scale changes.
  const levels = props.options.filter(option => option.key !== PERSISTENT);
  if (!levels.length) return <>{props.children}</>;
  return <ReasoningScale key={props.options.map(option => option.key).join('\0')}
    {...props} options={levels} persistent={props.options.find(option => option.key === PERSISTENT)} />;
}

function ReasoningScale({ options, persistent, selectedKey, previousLevel, onSelect, serviceTier, children }:
  ReasoningIntensityProps & { persistent?: IntensityOption }) {
  const { t } = useTranslation();
  const { reasoningControl } = useDisplayPreferences();
  const reducedMotion = useReducedMotionPreference();
  const animationId = useId();
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const latestRequest = useRef(0);
  const drag = useRef<{ pointerId: number; startX: number; moved: boolean } | null>(null);
  const keyboard = useRef(false);
  const activeKey = draft ?? selectedKey;
  const continuous = Boolean(persistent && activeKey === PERSISTENT);
  const lastFixed = useRef(options.find(option => option.key === previousLevel)?.key
    ?? options.find(option => option.key === 'native-default')?.key
    ?? options.find(option => option.key === 'effort:medium')?.key ?? options[0].key);
  const current = Math.max(0, options.findIndex(option => option.key === (continuous ? lastFixed.current : activeKey)));
  const active = continuous && persistent ? persistent : options[current];
  const lastIndex = Math.max(1, options.length - 1);
  const ratio = current / lastIndex;
  const progress = useSpring(ratio, SPRING);
  const thumbPosition = useTransform(progress, value => `calc(13px + (100% - 26px) * ${value})`);
  useEffect(() => {
    if (!continuous && !saving && !draft) lastFixed.current = active.key;
    if (drag.current?.moved) return;
    if (reducedMotion || continuous) progress.jump(ratio);
    else progress.set(ratio);
  }, [active.key, continuous, saving, draft, ratio, progress, reducedMotion]);
  const color = EFFORT_COLORS[active.key]
    ?? `color-mix(in srgb, #68a99a ${Math.round((1 - ratio) * 100)}%, #b776aa)`;
  const commit = async (option: IntensityOption) => {
    const request = ++latestRequest.current;
    setDraft(option.key);
    setSaving(true);
    try {
      await onSelect(option.key);
    } catch {
      // A rejected save rolls back to the controlled value, like a false result.
    } finally {
      if (request === latestRequest.current) {
        setSaving(false);
        if (!drag.current && !keyboard.current) setDraft(null);
      }
    }
  };
  const pointerRatio = (event: PointerEvent<HTMLInputElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    return Math.min(1, Math.max(0, (event.clientX - box.left - 13) / Math.max(1, box.width - 26)));
  };
  const transition = reducedMotion ? { duration: 0 } : { duration: 0.18 };
  return <div>
    <div role="group" aria-label={t('chat.reasoningControlStyle')} className="nexa-intensity-switch mb-2 flex rounded-lg border border-border/60 bg-surface-1 p-0.5">
      {(['list', 'slider'] as const).map(style => {
        const Icon = style === 'list' ? List : SlidersHorizontal;
        return <button key={style} type="button" aria-pressed={reasoningControl === style}
          onClick={() => updateDisplayPreferences({ reasoningControl: style })}
          className="relative isolate flex h-7 flex-1 items-center justify-center gap-1.5 rounded-md text-[11px] text-text-secondary transition-colors focus-visible:outline-2 focus-visible:outline-accent">
          {reasoningControl === style && <motion.span className="absolute inset-0 -z-10 rounded-md bg-surface-3 shadow-sm" layoutId={reducedMotion ? undefined : `${animationId}-style`} transition={reducedMotion ? transition : SPRING} />}
          <Icon size={12} aria-hidden="true" />{t(style === 'list' ? 'chat.reasoningList' : 'chat.reasoningSlider')}
        </button>;
      })}
    </div>
    <AnimatePresence initial={false} mode="wait">
      <motion.div key={reasoningControl} initial={reducedMotion ? false : { opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: reducedMotion ? 0 : -3 }} transition={transition}>
        {reasoningControl === 'list' ? children : <div className="nexa-intensity" data-service-tier={serviceTier ?? 'default'} data-persistent={continuous}
          aria-busy={saving} style={{ '--intensity-color': color, '--intensity-count': options.length } as CSSProperties}>
          <div className="mb-1.5 flex items-baseline justify-between gap-2">
            <span className="text-[11px] text-text-tertiary">{t('settings.reasoningEffort')}</span>
            <output className="nexa-intensity-label text-sm font-semibold text-text-primary" data-testid="reasoning-slider-label">
              <motion.span key={active.key} initial={reducedMotion ? false : { opacity: 0.4, y: 3 }}
                animate={{ opacity: 1, y: 0 }} transition={{ duration: reducedMotion ? 0 : 0.16 }}>{active.label}</motion.span>
            </output>
          </div>
          <div className="nexa-intensity-rail">
            <div className="nexa-intensity-track" aria-hidden="true">
              <motion.div className="nexa-intensity-fill" style={{ width: continuous ? '100%' : thumbPosition }} />
              <ReasoningBond reducedMotion={reducedMotion} />
              <div className="nexa-intensity-sheen" />
            </div>
            {!continuous && <><div className="nexa-intensity-stops" aria-hidden="true">
              {options.map((option, index) => <span key={option.key} data-active={index < current} data-selected={index === current} />)}
            </div>
            <motion.div className="nexa-intensity-thumb" style={{ left: thumbPosition, x: '-50%' }} aria-hidden="true"><span /></motion.div>
            <input type="range" min={0} max={options.length - 1} step={1} value={current} disabled={options.length < 2}
              aria-label={t('settings.reasoningEffort')} aria-valuetext={active.label}
              onChange={event => {
                const value = Number(event.target.value);
                if (drag.current) return;
                if (keyboard.current) setDraft(options[value].key);
                else void commit(options[value]);
              }}
              onPointerDown={event => {
                if (event.button !== 0 || !event.isPrimary || drag.current) return;
                keyboard.current = false;
                event.currentTarget.setPointerCapture(event.pointerId);
                drag.current = { pointerId: event.pointerId, startX: event.clientX, moved: false };
                setDraft(options[Math.round(pointerRatio(event) * lastIndex)].key);
              }}
              onPointerMove={event => {
                if (drag.current?.pointerId !== event.pointerId) return;
                if (Math.abs(event.clientX - drag.current.startX) > 2) drag.current.moved = true;
                if (!drag.current.moved) return;
                const value = pointerRatio(event);
                progress.jump(value);
                setDraft(options[Math.round(value * lastIndex)].key);
              }}
              onPointerUp={event => {
                if (drag.current?.pointerId !== event.pointerId) return;
                drag.current = null;
                const index = Math.round(pointerRatio(event) * lastIndex);
                if (reducedMotion) progress.jump(index / lastIndex);
                else progress.set(index / lastIndex);
                void commit(options[index]);
              }}
              onLostPointerCapture={event => {
                if (drag.current?.pointerId !== event.pointerId) return;
                drag.current = null;
                setDraft(null);
              }}
              onKeyDown={event => { if (RANGE_KEYS.includes(event.key)) keyboard.current = true; }}
              onKeyUp={event => {
                if (keyboard.current && RANGE_KEYS.includes(event.key)) {
                  keyboard.current = false;
                  void commit(options[Number(event.currentTarget.value)]);
                }
              }}
              onBlur={() => { if (keyboard.current) { keyboard.current = false; setDraft(null); } }}
              className="nexa-intensity-range" /></>}
          </div>
          <div className="nexa-intensity-options">
            {options.map((option, index) => <button type="button" key={option.key} onClick={() => void commit(option)} title={option.label}
              aria-pressed={!continuous && current === index} className="relative isolate rounded-lg text-[10px] text-text-secondary transition-colors focus-visible:outline-2 focus-visible:outline-accent">
              {!continuous && current === index && <motion.span className="nexa-intensity-option-highlight" layoutId={reducedMotion ? undefined : `${animationId}-option`} transition={reducedMotion ? transition : SPRING} />}
              {option.label}
            </button>)}
          </div>
          {persistent && <button type="button" className="nexa-intensity-persistent" aria-pressed={continuous}
            aria-describedby={animationId}
            onClick={() => {
              if (!continuous) lastFixed.current = active.key;
              void commit(continuous ? options[current] : persistent);
            }}>
            <span className="nexa-intensity-clock" aria-hidden="true"><Timer size={16} /></span>
            {persistent.label}
            <span className="nexa-intensity-toggle" aria-hidden="true" />
          </button>}
        </div>}
      </motion.div>
    </AnimatePresence>
    {persistent && (
      <p id={animationId} className="mt-2 text-[11px] leading-4 text-text-secondary">{t('settings.reasoningPersistentHint')}</p>
    )}
  </div>;
}
