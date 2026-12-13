import { useEffect, useMemo, useRef, useState } from 'react';
import type * as api from '../../lib/api';
import type { CompanionSettings } from '../../types/conversation';
import { resolveAnimationFrame, selectCompanionAnimation, type CompanionBehaviorState } from './runtime';

export interface DecodedCompanionRuntime {
  pack: api.NormalizedCompanionPack;
  asset: string;
}

const SINGLE_PASS_BEHAVIORS = new Set<CompanionBehaviorState>([
  'beingPetted',
  'clicked',
  'dropped',
  'waving',
  'reactingToSuccess',
  'reactingToFailure',
]);

export function CompanionSprite({
  className,
  runtime,
  state = 'idle',
  behavior = 'idle',
  settings,
  reducedMotion,
  active,
  terminal = false,
  lookDirection = null,
  onAnimationComplete,
}: {
  className?: string;
  runtime: DecodedCompanionRuntime | null;
  state?: api.CompanionState;
  behavior?: CompanionBehaviorState;
  settings: Pick<CompanionSettings, 'animationFpsCap'>;
  reducedMotion: boolean;
  active: boolean;
  terminal?: boolean;
  lookDirection?: number | null;
  onAnimationComplete?: () => void;
}) {
  const selected = useMemo(() => {
    if (runtime && lookDirection !== null) {
      const key = `look${lookDirection}`;
      const animation = runtime.pack.animations[key];
      if (animation) return { key, animation };
    }
    return selectCompanionAnimation(runtime?.pack ?? null, state, behavior);
  }, [behavior, lookDirection, runtime?.pack, state]);
  // Sprite sheets can be multi-megabyte data URLs. Do not rebuild that
  // string each frame or pass it through React's style diff as a new value.
  const background = useMemo(() => runtime && `url("${runtime.asset}")`, [runtime?.asset]);
  const [frameIndex, setFrameIndex] = useState(0);
  const completionRef = useRef(onAnimationComplete);
  completionRef.current = onAnimationComplete;
  const singlePass = terminal || SINGLE_PASS_BEHAVIORS.has(behavior);
  const playbackKey = runtime && selected
    ? `${runtime.pack.contentHash}:${selected.key}:${singlePass ? 'once' : 'loop'}`
    : 'fallback';

  useEffect(() => {
    setFrameIndex(0);
  }, [playbackKey]);

  useEffect(() => {
    if (!active) return;
    if (!selected || reducedMotion || selected.animation.frames.length <= 1) {
      // Static packs and reduced motion have no frame boundary to finish a
      // one-shot task reaction. Return to idle without replaying it forever.
      if (terminal) {
        const done = window.setTimeout(() => completionRef.current?.(), 1100);
        return () => window.clearTimeout(done);
      }
      return;
    }
    const fps = Math.max(1, Math.min(selected.animation.fps, settings.animationFpsCap));
    const looping = selected.animation.looping && !singlePass;
    const startedAt = performance.now();
    let animationFrame = 0;
    let wakeTimer = 0;
    let completionSent = false;
    const frameDurationMs = 1_000 / fps;
    const tick = (now: number) => {
      const next = resolveAnimationFrame(
        now - startedAt,
        fps,
        selected.animation.frames.length,
        looping,
      );
      setFrameIndex(current => current === next.index ? current : next.index);
      if (next.completed) {
        if (!completionSent) {
          completionSent = true;
          completionRef.current?.();
        }
        return;
      }
      const elapsed = Math.max(0, now - startedAt);
      const nextBoundary = (Math.floor(elapsed / frameDurationMs) + 1) * frameDurationMs;
      const waitMs = Math.max(0, nextBoundary - elapsed);
      if (waitMs > 20) {
        wakeTimer = window.setTimeout(() => {
          animationFrame = window.requestAnimationFrame(tick);
        }, Math.max(0, waitMs - 8));
      } else {
        animationFrame = window.requestAnimationFrame(tick);
      }
    };
    animationFrame = window.requestAnimationFrame(tick);
    return () => {
      window.clearTimeout(wakeTimer);
      window.cancelAnimationFrame(animationFrame);
    };
  }, [active, playbackKey, reducedMotion, selected, settings.animationFpsCap, singlePass, terminal]);

  if (!runtime || !selected) return null;

  const frame = selected.animation.frames[
    Math.min(frameIndex, selected.animation.frames.length - 1)
  ] ?? 0;
  const column = frame % runtime.pack.frame.columns;
  const row = Math.floor(frame / runtime.pack.frame.columns);
  const x = runtime.pack.frame.columns <= 1
    ? 0
    : (column / (runtime.pack.frame.columns - 1)) * 100;
  const y = runtime.pack.frame.rows <= 1
    ? 0
    : (row / (runtime.pack.frame.rows - 1)) * 100;
  const aspect = runtime.pack.frame.width / runtime.pack.frame.height;

  return (
    <div
      className={className ?? 'companion-sprite'}
      aria-label={runtime.pack.displayName}
      data-animation={selected.key}
      style={{
        aspectRatio: `${aspect}`,
        width: className ? undefined : `min(84vw, ${aspect * 72}vh)`,
        backgroundImage: background ?? undefined,
        backgroundRepeat: 'no-repeat',
        backgroundPosition: `${x}% ${y}%`,
        backgroundSize: `${runtime.pack.frame.columns * 100}% ${runtime.pack.frame.rows * 100}%`,
      }}
    />
  );
}
