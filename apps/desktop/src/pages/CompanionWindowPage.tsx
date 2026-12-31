import { PhysicalPosition } from '@tauri-apps/api/dpi';
import { invoke } from '@tauri-apps/api/core';
import { ComputerUseGlyph } from '../components/ComputerUseGlyph';
import { listen } from '@tauri-apps/api/event';
import { currentMonitor, cursorPosition, getCurrentWindow } from '@tauri-apps/api/window';
import {
  ArrowUpRight, Check, CircleAlert, Ellipsis, EyeOff, Hand, Lock, LockOpen, MousePointer2,
  Pause, Play, Settings2, Shuffle, X,
} from 'lucide-react';
import {
  useCallback,
  useEffect,
  useReducer,
  useRef,
  useState,
} from 'react';

import { CompanionSprite, type DecodedCompanionRuntime } from '../features/companion/CompanionSprite';
import { scanCompanionPacks, readCompanionAsset } from '../features/companion/catalog';
import { DEFAULT_COMPANION_SETTINGS } from '../features/companion/defaults';
import {
  decodeImageSource,
  classifyDragDirection,
  reduceCompanionBehavior,
  resolveDragDirection,
  resolveLookDirection,
  resolveWalkStep,
  taskBehavior,
} from '../features/companion/runtime';
import { useTranslation } from '../i18n';
import * as api from '../lib/api';
import { connectEventSubscriptions } from '../lib/eventSubscriptions';
import { useReducedMotionPreference } from '../lib/uiMotion';
import type { CompanionSettings } from '../types/conversation';
import './CompanionWindow.css';

const STATE_HYSTERESIS_MS = 180;
const DRAG_THRESHOLD_PX = 6;
const CLICK_SEQUENCE_MS = 850;
const LONG_PRESS_MS = 540;
const IDLE_GESTURE_DELAY_MS = 8_000;
const AUTO_WALK_DELAY_MS = 6_000;
const AUTO_WALK_DURATION_MS = 4_000;
const POSITION_WRITE_INTERVAL_MS = 34;
const DRAG_DIRECTION_POLL_MS = 34;
const LOOK_DIRECTION_POLL_MS = 100;
const IDLE_LOOK_DIRECTION_POLL_MS = 500;
const LOOK_DIRECTION_DEAD_ZONE_PX = 36;

function afterNextPaint(): Promise<void> {
  return new Promise(resolve => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
  });
}

export function CompanionWindowPage() {
  const geometryRevision = useRef(0);
  const { t } = useTranslation();
  const [settings, setSettings] = useState<CompanionSettings>(DEFAULT_COMPANION_SETTINGS);
  const [runtime, setRuntime] = useState<DecodedCompanionRuntime | null>(null);
  const [rendererReady, setRendererReady] = useState(false);
  const [projection, setProjection] = useState<api.CompanionProjection | null>(null);
  const [stableProjection, setStableProjection] = useState<api.CompanionProjection | null>(null);
  const [behavior, dispatchBehavior] = useReducer(reduceCompanionBehavior, 'idle');
  const [terminalAnimationConsumed, setTerminalAnimationConsumed] = useState(false);
  const [contextMenuOpen, setContextMenuOpen] = useState(false);
  const [fastControl, setFastControl] = useState(false);
  useEffect(() => {
    if (!contextMenuOpen) return;
    let current = true;
    void invoke<boolean>('computer_use_bar_enabled_cmd').then(enabled => {
      if (current) setFastControl(enabled);
    }).catch(() => {});
    return () => { current = false; setFastControl(false); };
  }, [contextMenuOpen]);
  const [hint, setHint] = useState('');
  const [motionPaused, setMotionPaused] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failedAction, setFailedAction] = useState(false);
  const [packs, setPacks] = useState<api.NormalizedCompanionPack[]>([]);
  const actionsTrigger = useRef<HTMLButtonElement>(null);
  const actionsMenu = useRef<HTMLDivElement>(null);
  const pressTimer = useRef<number | undefined>(undefined);
  const longPressOpenedMenu = useRef(false);
  const actionPending = useRef(false);
  const [visible, setVisible] = useState(false);
  const appReducedMotion = useReducedMotionPreference();
  const [mainWindowVisible, setMainWindowVisible] = useState<boolean | null>(null);
  const [lookDirection, setLookDirection] = useState<number | null>(null);
  const [pageVisible, setPageVisible] = useState(() => document.visibilityState !== 'hidden');
  const refreshTimer = useRef<number | null>(null);
  const projectionRefreshPending = useRef(false);
  const projectionRefreshRequested = useRef(false);
  const explicitlyHidden = useRef<boolean | null>(null);
  const projectionDirty = useRef(false);
  const projectionRevision = useRef(0);
  const runtimeRequest = useRef(0);
  const runtimeRef = useRef<DecodedCompanionRuntime | null>(null);
  const catalogRef = useRef<{
    path: string | null;
    scan: Promise<api.CompanionPackCatalog>;
    packs?: api.NormalizedCompanionPack[];
  } | null>(null);
  const runtimeRetry = useRef<number | undefined>(undefined);
  const projectionEnabled = settings.enabled && (settings.continueWhenMainHidden || mainWindowVisible !== false);
  const canObserve = useRef(false);
  const displayMode = useRef(settings.displayMode);
  displayMode.current = settings.displayMode;
  const pointer = useRef<{
    id: number;
    x: number;
    y: number;
    dragging: boolean;
    direction: 'left' | 'right';
    lastCursor: { x: number; y: number } | null;
  } | null>(null);
  const clickTimes = useRef<number[]>([]);
  const nextIdleAction = useRef<'gesture' | 'walk'>('walk');

  // In task-only mode the next task must be able to wake a hidden companion.
  const canReadProjection = useCallback(() => canObserve.current
    && (!explicitlyHidden.current || displayMode.current === 'during_tasks'), []);
  const suspendProjection = useCallback(() => {
    projectionRevision.current++;
    if (refreshTimer.current !== null || projectionRefreshPending.current) projectionDirty.current = true;
    if (refreshTimer.current !== null) window.clearTimeout(refreshTimer.current);
    refreshTimer.current = null;
    projectionRefreshRequested.current = false;
  }, []);
  const refreshProjection = useCallback(async () => {
    if (!canReadProjection()) { projectionDirty.current = true; return; }
    if (refreshTimer.current !== null) window.clearTimeout(refreshTimer.current);
    refreshTimer.current = null;
    projectionDirty.current = false;
    projectionRefreshRequested.current = true;
    if (projectionRefreshPending.current) return;
    projectionRefreshPending.current = true;
    try {
      do {
        projectionRefreshRequested.current = false;
        const revision = projectionRevision.current;
        const next = await api.getGlobalCompanionProjection().catch(() => undefined);
        // If an event arrived during this read, immediately fetch the latest
        // state once. Never accumulate simultaneous history queries.
        if (revision === projectionRevision.current && canReadProjection()) {
          if (next === undefined) projectionDirty.current = true;
          else setProjection(previous => previous?.runId === next?.runId
            && previous?.state === next?.state && previous?.terminal === next?.terminal
            && previous?.label === next?.label ? previous : next);
        }
      } while (canReadProjection() && projectionRefreshRequested.current);
    } finally {
      projectionRefreshPending.current = false;
    }
  }, [canReadProjection]);

  const scheduleProjectionRefresh = useCallback(() => {
    // A continuous stream of events must not postpone a task change forever.
    if (refreshTimer.current !== null) return;
    refreshTimer.current = window.setTimeout(() => {
      refreshTimer.current = null;
      void refreshProjection();
    }, 250);
  }, [refreshProjection]);

  const loadRuntime = useCallback(async function load(
    changed?: CompanionSettings | null,
    attempt = 0,
  ): Promise<void> {
    window.clearTimeout(runtimeRetry.current);
    const request = ++runtimeRequest.current;
    // A deletion can clear selectedPetId before the settings read below
    // resolves. Invalidate synchronously so that event cannot reuse the
    // removed pack, even when it supersedes this request.
    if (!changed) {
      catalogRef.current = null;
      setPacks([]);
    }
    try {
      const nextSettings = changed ?? await api.getCompanionSettings();
      if (runtimeRequest.current !== request) return;
      // Native startup stays hidden until an explicit show unless Always
      // and auto-show are both set. Later visibility events take precedence.
      explicitlyHidden.current ??= !(nextSettings.enabled && nextSettings.displayMode === 'always'
        && nextSettings.autoShowOnStart);
      setSettings(nextSettings);
      if (!nextSettings.enabled) {
        runtimeRef.current = null;
        catalogRef.current = null;
        setRuntime(null);
        setPacks([]);
        setRendererReady(false);
        return;
      }
      // Settings events include a full snapshot. Avoid rescanning the packs
      // on lock, scale or position changes. A null event forces a refresh.
      const path = nextSettings.codexImportPath ?? null;
      let catalog = catalogRef.current;
      if (!catalog || catalog.path !== path || (catalog.packs && nextSettings.selectedPetId &&
          !catalog.packs.some(item => item.id === nextSettings.selectedPetId))) {
        catalog = { path, scan: scanCompanionPacks() };
        catalogRef.current = catalog;
      }
      let available = catalog.packs;
      if (!available) {
        // Concurrent settings changes for the same directory share one scan.
        available = (await catalog.scan).packs;
        if (runtimeRequest.current !== request) return;
        catalog.packs = available;
        setPacks(available);
      }
      const nextPack = available.find(candidate => candidate.id === nextSettings.selectedPetId)
        ?? available[0];
      if (!nextPack) {
        // Keep an already committed runtime visible. On first launch there is
        // no decoded frame to show, so leave the native window hidden.
        throw new Error('No companion packs available');
      }
      const currentRuntime = runtimeRef.current;
      if (
        currentRuntime?.pack.id === nextPack.id
        && currentRuntime.pack.contentHash === nextPack.contentHash
      ) {
        return;
      }
      const nextAsset = await readCompanionAsset(nextPack.id, nextPack.contentHash);
      await decodeImageSource(nextAsset.dataUrl);
      if (runtimeRequest.current !== request) return;
      const decodedRuntime = { pack: nextPack, asset: nextAsset.dataUrl };
      runtimeRef.current = decodedRuntime;
      setRuntime(decodedRuntime);
    } catch (error) {
      if (runtimeRequest.current !== request) return;
      if (!catalogRef.current?.packs) catalogRef.current = null;
      console.error('[companion] failed to load decoded runtime', error);
      // A failed refresh must not replace a committed pet. A failed first
      // decode must not announce readiness and expose the fallback surface.
      if (!runtimeRef.current && attempt < 2) {
        runtimeRetry.current = window.setTimeout(() => {
          if (request === runtimeRequest.current) void load(null, attempt + 1);
        }, 800 * 3 ** attempt);
      } else {
        setFailedAction(true);
      }
    }
  }, []);

  useEffect(() => {
    document.documentElement.dataset.companionWindow = 'true';
    void loadRuntime();
    return () => {
      runtimeRequest.current += 1;
      window.clearTimeout(runtimeRetry.current);
      window.clearTimeout(pressTimer.current);
      pointer.current = null;
      delete document.documentElement.dataset.companionWindow;
    };
  }, [loadRuntime]);

  useEffect(() => {
    canObserve.current = projectionEnabled;
    if (!settings.enabled) setProjection(null);
    else if (projectionEnabled) void refreshProjection();
    return () => {
      canObserve.current = false;
      suspendProjection();
    };
  }, [projectionEnabled, settings.enabled, settings.displayMode, settings.privacyMode, settings.bubbleTaskTitles,
    settings.activeRunPolicy, settings.pinnedRunId, settings.pinnedProjectId, refreshProjection, suspendProjection]);

  useEffect(() => {
    const update = () => setPageVisible(document.visibilityState !== 'hidden');
    document.addEventListener('visibilitychange', update);
    update();
    return () => document.removeEventListener('visibilitychange', update);
  }, []);

  useEffect(() => {
    if (!settings.enabled || !runtime || rendererReady) return;
    // The asset has decoded and React has committed the sprite. A hidden
    // WebView can suspend animation frames until the native window is shown.
    let cancelled = false;
    let retry: number | undefined;
    const announce = async (attempt: number) => {
      try {
        await api.companionRendererReady();
        if (!cancelled) setRendererReady(true);
      } catch {
        if (cancelled) return;
        if (attempt >= 3) {
          setFailedAction(true);
          return;
        }
        retry = window.setTimeout(() => { void announce(attempt + 1); }, 300 * 3 ** attempt);
      }
    };
    void announce(0);
    return () => {
      cancelled = true;
      window.clearTimeout(retry);
    };
  }, [settings.enabled, runtime, rendererReady]);

  useEffect(() => {
    if (!projection || !stableProjection || projection.terminal) {
      setStableProjection(projection);
      return;
    }
    if (
      projection.runId === stableProjection.runId
      && projection.state === stableProjection.state
      && projection.terminal === stableProjection.terminal
    ) {
      setStableProjection(projection);
      return;
    }
    const timer = window.setTimeout(
      () => setStableProjection(projection),
      STATE_HYSTERESIS_MS,
    );
    return () => window.clearTimeout(timer);
  }, [projection, stableProjection]);

  useEffect(() => {
    setTerminalAnimationConsumed(false);
  }, [stableProjection?.runId, stableProjection?.state, stableProjection?.terminal]);

  useEffect(() => {
    let disposed = false;
    let observed = false;
    const syncVisibility = (shown: boolean) => {
      explicitlyHidden.current = !shown;
      setVisible(shown);
      if (!shown && displayMode.current !== 'during_tasks') suspendProjection();
      if (shown && projectionDirty.current) void refreshProjection();
      if (!shown) setContextMenuOpen(false);
    };
    const connection = connectEventSubscriptions([
      active => listen('companion://projection-changed', () => {
        if (!active()) return;
        if (!canReadProjection()) projectionDirty.current = true;
        else scheduleProjectionRefresh();
      }),
      active => listen<CompanionSettings | null>('companion://settings-changed', event => { if (active()) void loadRuntime(event.payload); }),
      active => listen('companion://catalog-changed', () => { if (active()) void loadRuntime(); }),
      active => listen<boolean>('companion://visibility', event => {
        if (!active()) return;
        observed = true;
        syncVisibility(event.payload);
      }),
      active => listen<boolean>('companion://main-visibility', event => { if (active()) setMainWindowVisible(event.payload); }),
    ], state => {
      if (state.status === 'error') setFailedAction(true);
      if (state.status === 'connecting') observed = false;
      if (state.status === 'ready' && !observed) {
        // An already visible native window emits no new show event when its
        // WebView reloads. A pending startup show must remain pending.
        void api.getCompanionWindowDiagnostics().then(info => {
          if (!disposed && !observed && info?.visible) syncVisibility(true);
        }).catch(() => { /* Subsequent native events still own visibility. */ });
      }
    });
    return () => { disposed = true; connection.stop(); };
  }, [loadRuntime, canReadProjection, refreshProjection, scheduleProjectionRefresh, suspendProjection]);

  useEffect(() => {
    if (!settings.enabled || !rendererReady) return;
    if (mainWindowVisible === false && !settings.continueWhenMainHidden) {
      void api.hideCompanion();
      return;
    }
    if (settings.displayMode === 'always' && mainWindowVisible === true && !settings.continueWhenMainHidden) {
      void api.showCompanion();
    }
  }, [settings.enabled, rendererReady, mainWindowVisible, settings.continueWhenMainHidden, settings.displayMode]);

  useEffect(() => {
    if (!settings.enabled || !rendererReady || settings.displayMode !== 'during_tasks') return;
    if (mainWindowVisible === false && !settings.continueWhenMainHidden) return;
    if (projection && !projection.terminal && projection.state !== 'idle' && projection.state !== 'sleeping') {
      void api.showCompanion();
      return;
    }
    const hold = projection?.state === 'failed' ? settings.failureHoldMs : settings.successHoldMs;
    const timer = window.setTimeout(() => { void api.hideCompanion(); }, projection ? hold : 0);
    return () => window.clearTimeout(timer);
  }, [
    projection?.runId,
    projection?.state === 'idle' || projection?.state === 'sleeping',
    projection?.state === 'failed',
    projection?.terminal,
    rendererReady,
    mainWindowVisible,
    settings.continueWhenMainHidden,
    settings.displayMode,
    settings.enabled,
    settings.failureHoldMs,
    settings.successHoldMs,
  ]);

  useEffect(() => {
    // A completed run may be the last event. Ask the host for the next task
    // after its terminal hold without polling or expiring a pinned selection.
    if (!projection?.terminal) return;
    const hold = projection.state === 'failed' ? settings.failureHoldMs : settings.successHoldMs;
    const timer = window.setTimeout(() => { void refreshProjection(); }, hold + 50);
    return () => window.clearTimeout(timer);
  }, [projection?.runId, projection?.state, projection?.terminal, refreshProjection,
    settings.failureHoldMs, settings.successHoldMs]);

  useEffect(() => {
    const companionWindow = getCurrentWindow();
    return connectEventSubscriptions([
      active => companionWindow.onMoved(() => { if (active()) geometryRevision.current++; }),
      active => companionWindow.onResized(() => { if (active()) geometryRevision.current++; }),
    ], () => {}).stop;
  }, []);

  const stableState = terminalAnimationConsumed ? 'idle' : stableProjection?.state ?? 'idle';
  const effectiveBehavior = behavior === 'idle' || (behavior === 'hovering' && stableState !== 'idle')
    ? taskBehavior(stableState) : behavior;
  const reducedMotion = settings.reducedMotion || appReducedMotion;
  const motionActive = settings.enabled && visible && pageVisible && !contextMenuOpen && !motionPaused;

  useEffect(() => {
    if (!failedAction) return;
    const timer = window.setTimeout(() => setFailedAction(false), 2600);
    return () => window.clearTimeout(timer);
  }, [failedAction]);

  useEffect(() => {
    if (pageVisible && !explicitlyHidden.current && settings.interactionMode !== 'click_through') return;
    window.clearTimeout(pressTimer.current);
    if (pointer.current?.dragging) dispatchBehavior({ type: 'dragEnded' });
    pointer.current = null;
    setContextMenuOpen(false);
  }, [pageVisible, settings.interactionMode, visible]);

  const hasDirectionalLook = !!runtime?.pack.animations.look0;
  useEffect(() => {
    const canTrack = hasDirectionalLook
      && motionActive
      && !reducedMotion
      && stableState === 'idle'
      && (behavior === 'idle' || behavior === 'hovering');
    if (!canTrack) {
      setLookDirection(null);
      return;
    }
    let cancelled = false;
    let timer = 0;
    const companionWindow = getCurrentWindow();
    let center: { x: number; y: number } | undefined;
    let measuredRevision = -1;
    let previousPointer: { x: number; y: number } | undefined;
    const sample = async () => {
      let delay = IDLE_LOOK_DIRECTION_POLL_MS;
      try {
        const revision = geometryRevision.current;
        if (!center || measuredRevision !== revision) {
          const [position, size] = await Promise.all([companionWindow.outerPosition(), companionWindow.outerSize()]);
          if (cancelled) return;
          center = { x: position.x + size.width / 2, y: position.y + size.height / 2 };
          measuredRevision = revision;
        }
        const pointer = await cursorPosition();
        if (cancelled) return;
        if (previousPointer && (pointer.x !== previousPointer.x || pointer.y !== previousPointer.y)) {
          delay = LOOK_DIRECTION_POLL_MS;
        }
        previousPointer = pointer;
        const windowCenter = center;
        setLookDirection(current => resolveLookDirection(pointer, windowCenter, LOOK_DIRECTION_DEAD_ZONE_PX, current));
      } catch {
        if (!cancelled) setLookDirection(null);
      }
      if (!cancelled) timer = window.setTimeout(() => { void sample(); }, delay);
    };
    void sample();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [behavior, motionActive, reducedMotion, hasDirectionalLook, stableState]);

  useEffect(() => {
    if (reducedMotion || !motionActive || stableState !== 'idle' || behavior !== 'idle') return;
    const canGesture = settings.idleActions;
    const canWalk = settings.autoWalk
      && !settings.lockPosition
      && settings.interactionMode === 'smart';
    if (!canGesture && !canWalk) return;

    const action = canGesture && canWalk
      ? nextIdleAction.current
      : canWalk ? 'walk' : 'gesture';
    if (canGesture && canWalk) {
      nextIdleAction.current = action === 'walk' ? 'gesture' : 'walk';
    }
    const timer = window.setTimeout(() => {
      if (action === 'walk') {
        dispatchBehavior({
          type: 'walkStarted',
          direction: Date.now() % 2 === 0 ? 'left' : 'right',
        });
      } else {
        dispatchBehavior({
          type: 'idleGesture',
          gesture: Date.now() % 3 === 0 ? 'sleep' : 'wave',
        });
      }
    }, action === 'walk' ? AUTO_WALK_DELAY_MS : IDLE_GESTURE_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [
    behavior,
    reducedMotion,
    settings.autoWalk,
    settings.idleActions,
    settings.interactionMode,
    settings.lockPosition,
    stableState,
    motionActive,
  ]);

  useEffect(() => {
    if (behavior !== 'walkingLeft' && behavior !== 'walkingRight') return;
    if (
      !settings.autoWalk
      || reducedMotion
      || !motionActive
      || settings.lockPosition
      || settings.interactionMode !== 'smart'
      || stableState !== 'idle'
    ) {
      dispatchBehavior({ type: 'animationCompleted' });
      return;
    }
    let cancelled = false;
    let animationFrame = 0;
    const direction = behavior === 'walkingLeft' ? 'left' : 'right';
    const companionWindow = getCurrentWindow();
    void Promise.all([
      companionWindow.outerPosition(),
      companionWindow.outerSize(),
      currentMonitor(),
    ]).then(([position, size, monitor]) => {
      if (cancelled) return;
      if (!monitor) {
        dispatchBehavior({ type: 'animationCompleted' });
        return;
      }
      let x = position.x;
      let walkDirection: 'left' | 'right' = direction;
      let lastFrameAt = performance.now();
      let lastPositionWriteAt = lastFrameAt;
      let positionWritePending = false;
      const startedAt = lastFrameAt;
      const bounds = {
        minX: monitor.workArea.position.x + 12,
        maxX: monitor.workArea.position.x + monitor.workArea.size.width - size.width - 12,
      };
      const tick = (now: number) => {
        if (cancelled) return;
        const next = resolveWalkStep(x, walkDirection, now - lastFrameAt, bounds);
        x = next.x;
        walkDirection = next.direction;
        lastFrameAt = now;
        if (!positionWritePending && now - lastPositionWriteAt >= POSITION_WRITE_INTERVAL_MS) {
          lastPositionWriteAt = now;
          positionWritePending = true;
          void companionWindow
            .setPosition(new PhysicalPosition(Math.round(x), position.y))
            .catch(() => {
              if (!cancelled) dispatchBehavior({ type: 'animationCompleted' });
            })
            .finally(() => { positionWritePending = false; });
        }
        if (next.turned) {
          dispatchBehavior({ type: 'walkTurned', direction: next.direction });
          return;
        }
        if (now - startedAt >= AUTO_WALK_DURATION_MS) {
          dispatchBehavior({ type: 'animationCompleted' });
          return;
        }
        animationFrame = window.requestAnimationFrame(tick);
      };
      animationFrame = window.requestAnimationFrame(tick);
    }).catch(() => { if (!cancelled) dispatchBehavior({ type: 'animationCompleted' }); });
    return () => {
      cancelled = true;
      window.cancelAnimationFrame(animationFrame);
    };
  }, [
    behavior,
    reducedMotion,
    settings.autoWalk,
    settings.interactionMode,
    settings.lockPosition,
    stableState,
    motionActive,
  ]);

  useEffect(() => {
    const duration = behavior === 'sleeping' ? 2_400 : 1_100;
    if (!['beingPetted', 'clicked', 'dropped', 'waving', 'sleeping'].includes(behavior)) return;
    const timer = window.setTimeout(
      () => dispatchBehavior({ type: 'animationCompleted' }),
      duration,
    );
    return () => window.clearTimeout(timer);
  }, [behavior]);

  const beginPointer = (event: React.PointerEvent<HTMLElement>) => {
    longPressOpenedMenu.current = false;
    if (event.button !== 0 || pointer.current || settings.interactionMode === 'click_through'
      || (event.target as Element).closest('button, [role="menu"]')) return;
    if (contextMenuOpen) {
      setContextMenuOpen(false);
      return;
    }
    pointer.current = {
      id: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      dragging: false,
      direction: behavior === 'walkingLeft' || behavior === 'draggingLeft' ? 'left' : 'right',
      lastCursor: null,
    };
    try { event.currentTarget.setPointerCapture(event.pointerId); } catch { /* A synthetic event may not have a native pointer. */ }
    const pressed = pointer.current;
    pressTimer.current = window.setTimeout(() => {
      if (pointer.current !== pressed || pressed.dragging) return;
      pointer.current = null;
      longPressOpenedMenu.current = true;
      setContextMenuOpen(true);
    }, LONG_PRESS_MS);
  };

  const movePointer = (event: React.PointerEvent<HTMLElement>) => {
    const pressed = pointer.current;
    if (
      !pressed
      || pressed.id !== event.pointerId
      || pressed.dragging
    ) return;
    if (Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y) < DRAG_THRESHOLD_PX) return;
    window.clearTimeout(pressTimer.current);
    if (settings.lockPosition || settings.interactionMode !== 'smart') {
      pointer.current = null;
      return;
    }
    pressed.dragging = true;
    pressed.direction = resolveDragDirection(
      event.clientX - pressed.x,
      event.clientY - pressed.y,
      pressed.direction,
      DRAG_THRESHOLD_PX,
    );
    dispatchBehavior({ type: 'dragStarted', direction: pressed.direction });
    // Move the window from the renderer instead of Window.startDragging():
    // Windows' native modal move loop suspends WebView painting, which froze
    // the directional run cycle for the whole drag. A manual move loop keeps
    // compositing alive so the pet visibly runs while it is dragged around.
    const companionWindow = getCurrentWindow();
    const stepManualDrag = async (
      cursorOrigin: { x: number; y: number },
      windowOrigin: { x: number; y: number },
      writeState: { pending: boolean; x?: number; y?: number },
    ) => {
      if (pointer.current !== pressed || !pressed.dragging) return;
      try {
        const cursor = await cursorPosition();
        if (pointer.current !== pressed || !pressed.dragging) return;
        if (pressed.lastCursor) {
          const nextDirection = classifyDragDirection(
            cursor.x - pressed.lastCursor.x,
            cursor.y - pressed.lastCursor.y,
          );
          if (nextDirection) {
            pressed.lastCursor = cursor;
            if (nextDirection !== pressed.direction) {
              pressed.direction = nextDirection;
              dispatchBehavior({ type: 'dragMoved', direction: nextDirection });
            }
          }
        } else {
          pressed.lastCursor = cursor;
        }
        const x = Math.round(windowOrigin.x + cursor.x - cursorOrigin.x);
        const y = Math.round(windowOrigin.y + cursor.y - cursorOrigin.y);
        if (!writeState.pending && (writeState.x !== x || writeState.y !== y)) {
          writeState.pending = true;
          void companionWindow
            .setPosition(new PhysicalPosition(x, y))
            .then(() => { writeState.x = x; writeState.y = y; })
            .catch(() => { if (pointer.current === pressed) setFailedAction(true); })
            .finally(() => { writeState.pending = false; });
        }
      } catch {
        // Transient global-cursor sampling failures must not end the drag.
      }
      if (pointer.current === pressed && pressed.dragging) {
        window.setTimeout(() => {
          void stepManualDrag(cursorOrigin, windowOrigin, writeState);
        }, DRAG_DIRECTION_POLL_MS);
      }
    };
    void (async () => {
      const [cursorOrigin, windowOrigin] = await Promise.all([
        cursorPosition(),
        companionWindow.outerPosition(),
      ]);
      if (pointer.current !== pressed || !pressed.dragging) return;
      pressed.lastCursor = cursorOrigin;
      void stepManualDrag(cursorOrigin, windowOrigin, { pending: false });
    })().catch(async (error: unknown) => {
      // Without global cursor access the native move loop is still better
      // than an immovable pet, even though it freezes sprite playback.
      console.warn('Falling back to native companion dragging', error);
      try {
        await afterNextPaint();
        if (pointer.current !== pressed || !pressed.dragging) return;
        await companionWindow.startDragging();
      } catch (nativeError) {
        console.warn('Unable to start native companion dragging', nativeError);
      } finally {
        if (pointer.current === pressed && pressed.dragging) {
          pointer.current = null;
          dispatchBehavior({ type: 'dragEnded' });
          void api.persistCompanionPosition();
        }
      }
    });
  };

  const endPointer = (event: React.PointerEvent<HTMLElement>) => {
    const pressed = pointer.current;
    if (!pressed || pressed.id !== event.pointerId) return;
    window.clearTimeout(pressTimer.current);
    pointer.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    if (pressed.dragging) {
      dispatchBehavior({ type: 'dragEnded' });
      void api.persistCompanionPosition();
      return;
    }
    if (event.type !== 'pointerup') return;
    const now = performance.now();
    clickTimes.current = [...clickTimes.current.filter(time => now - time <= CLICK_SEQUENCE_MS), now];
    dispatchBehavior({ type: 'clicked', clickCount: clickTimes.current.length });
  };

  const closeMenu = () => {
    setContextMenuOpen(false);
    requestAnimationFrame(() => actionsTrigger.current?.focus({ preventScroll: true }));
  };

  useEffect(() => {
    if (!contextMenuOpen) return;
    setHint('');
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeMenu();
      }
    };
    const onBlur = () => setContextMenuOpen(false);
    window.addEventListener('keydown', escape);
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('keydown', escape);
      window.removeEventListener('blur', onBlur);
    };
  }, [contextMenuOpen]);

  const act = async (operation: () => Promise<unknown> | void) => {
    if (actionPending.current) return;
    actionPending.current = true;
    setBusy(true);
    setFailedAction(false);
    try {
      await operation();
      setContextMenuOpen(false);
    } catch {
      // Native errors may include user paths or task details.
      setFailedAction(true);
    } finally {
      actionPending.current = false;
      setBusy(false);
    }
  };
  const setInteractionMode = async (mode: CompanionSettings['interactionMode']) => {
    await api.setCompanionInteraction(mode);
    setSettings(current => ({ ...current, interactionMode: mode, lockPosition: mode === 'locked' }));
  };
  const waiting = projection?.state === 'waitingForApproval' || projection?.state === 'waitingForUser';
  const task = projection && projection.state !== 'idle' && projection.state !== 'sleeping' ? projection : null;
  const openTask = () => { if (task) return api.executeCompanionCommand(`task ${task.runId}`); };
  const generic = waiting ? t('companion.needsAttention')
    : task?.terminal ? t('companion.taskFinished') : t('companion.working');
  const label = settings.privacyMode || !settings.bubbleTaskTitles || task?.terminal || !task?.label.trim()
    ? generic : task.label.trim();
  const locked = settings.interactionMode === 'locked' || settings.lockPosition;
  const currentIndex = packs.findIndex(pack => pack.id === runtime?.pack.id);
  const next = packs.length > 1 ? packs[(currentIndex + 1) % packs.length] : null;
  const actions = [
    ...(next ? [{
      icon: Shuffle, name: t('companion.nextPet'), run: () => api.updateCompanionSettings({ selectedPetId: next.id }),
    }] : []),
    { icon: motionPaused ? Play : Pause, name: t(motionPaused ? 'companion.resumeAnimation' : 'companion.pauseAnimation'),
      run: () => setMotionPaused(value => !value) },
    { icon: locked ? LockOpen : Lock, name: t(locked ? 'companion.unlockPosition' : 'companion.lockPosition'),
      run: () => setInteractionMode(locked ? 'smart' : 'locked') },
    { icon: Settings2, name: t('companion.configure'), run: () => api.executeCompanionCommand('settings') },
    { icon: MousePointer2, name: t('companion.interactionClickThrough'), run: () => setInteractionMode('click_through') },
    { icon: EyeOff, name: t('companion.hidePet'), run: api.hideCompanion },
  ];
  const statusIcon = waiting ? <Hand/> : task?.state === 'succeeded' ? <Check/>
    : task?.terminal ? <CircleAlert/> : <i className="companion-pulse"/>;

  return (
    <main
      className="companion-window-root"
      data-state={stableState}
      data-behavior={effectiveBehavior}
      data-facing={behavior === 'walkingLeft' || behavior === 'draggingLeft' ? 'left' : 'right'}
      data-visible={visible}
      data-motion={motionActive && !reducedMotion}
      data-transitions={visible && pageVisible && !reducedMotion && !motionPaused}
      data-menu-open={contextMenuOpen}
      data-auto-walk={settings.autoWalk}
      data-look-direction={lookDirection ?? 'none'}
      data-interaction-mode={settings.interactionMode}
      onPointerEnter={() => dispatchBehavior({ type: 'hoverStarted' })}
      onPointerLeave={() => {
        if (!pointer.current) dispatchBehavior({ type: 'hoverEnded' });
      }}
      onPointerDown={beginPointer}
      onPointerMove={movePointer}
      onPointerUp={endPointer}
      onPointerCancel={endPointer}
      onLostPointerCapture={endPointer}
      onClickCapture={event => {
        // A touch release can synthesize a click on the menu item that just
        // appeared under the finger. A new pointerdown starts a real choice.
        if (!longPressOpenedMenu.current || event.detail === 0) return;
        longPressOpenedMenu.current = false;
        event.preventDefault();
        event.stopPropagation();
      }}
      onDoubleClick={event => {
        if (!contextMenuOpen && !(event.target as Element).closest('button')) {
          void act(() => api.executeCompanionCommand('settings'));
        }
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        if (pointer.current?.dragging) return;
        window.clearTimeout(pressTimer.current);
        if (pointer.current) longPressOpenedMenu.current = true;
        pointer.current = null;
        setContextMenuOpen(true);
      }}
    >
      <div className="companion-toolbar" hidden={contextMenuOpen}>
        {failedAction ? <span className="companion-bubble" role="alert">{t('companion.actionFailed')}</span>
          : settings.showBubbles && task && (
            <button type="button" className="companion-bubble"
              data-tone={waiting ? 'attention' : task.state === 'succeeded' ? 'success' : task.terminal ? 'ended' : 'active'}
              title={t('companion.openTask')} aria-label={t('companion.openTask')}
              disabled={busy} onClick={() => void act(openTask)}>
              <span aria-hidden className="companion-indicator">{statusIcon}</span>
              <span role="status" aria-atomic="true">{label}</span>
            </button>
          )}
        <button type="button" className="companion-actions-trigger" ref={actionsTrigger}
          title={t('companion.actions')} aria-label={t('companion.actions')} aria-haspopup="menu"
          aria-expanded={contextMenuOpen} onClick={event => {
            setContextMenuOpen(true);
            if (event.detail === 0) requestAnimationFrame(() =>
              actionsMenu.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus());
          }}>
          <Ellipsis aria-hidden />
        </button>
      </div>
      <CompanionSprite
        runtime={runtime}
        state={stableState}
        behavior={effectiveBehavior}
        settings={settings}
        reducedMotion={reducedMotion}
        active={motionActive}
        terminal={Boolean(stableProjection?.terminal) && !terminalAnimationConsumed}
        lookDirection={stableState === 'idle' && (effectiveBehavior === 'idle' || effectiveBehavior === 'hovering')
          ? lookDirection
          : null}
        onAnimationComplete={() => {
          if (stableProjection?.terminal) setTerminalAnimationConsumed(true);
          dispatchBehavior({ type: 'animationCompleted' });
        }}
      />
      <div className="companion-shadow" aria-hidden="true" />
      {contextMenuOpen && (
        <div className="companion-context-menu" role="menu" ref={actionsMenu}
          aria-label={t('companion.actions')} aria-busy={busy} onKeyDown={event => {
            const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:enabled'));
            const index = items.indexOf(event.target as HTMLButtonElement);
            if (!items.length || index < 0) return;
            const cols = getComputedStyle(event.currentTarget).getPropertyValue('--cols').trim();
            const step = Number(cols) || 1;
            const jump: Record<string, number> = { ArrowUp: -step, ArrowDown: step, ArrowLeft: -1, ArrowRight: 1 };
            const target = event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1 :
              event.key in jump ? (index + jump[event.key] + items.length) % items.length : -1;
            if (target < 0) return;
            event.preventDefault();
            items[target].focus();
          }}>
          <div className="companion-menu-header">
            <strong>{failedAction ? t('companion.actionFailed') : hint || runtime?.pack.displayName || t('companion.title')}</strong>
            {fastControl && <button type="button" aria-label={t('settings.computerUseOpen')} title={t('settings.computerUseOpen')}
              disabled={busy} onClick={() => void act(() => invoke<void>('open_computer_use_panel_cmd'))}>
              <ComputerUseGlyph size={16} fast/>
            </button>}
            <button type="button" onClick={closeMenu} aria-label={t('common.close')}><X/></button>
          </div>
          {task && <button type="button" role="menuitem" className="companion-open-task"
            disabled={busy} onClick={() => void act(openTask)} aria-label={t('companion.openTask')}>
            <ArrowUpRight/><span>{t('companion.openTask')}</span>
          </button>}
          {actions.map(({ icon: Icon, name, run }) => (
            <button type="button" role="menuitem" key={name} disabled={busy}
              title={name} aria-label={name} onClick={() => void act(run)}
              onPointerEnter={() => setHint(name)} onPointerLeave={() => setHint('')}
              onFocus={() => setHint(name)} onBlur={() => setHint('')}>
              <Icon/><span>{name}</span>
            </button>
          ))}
        </div>
      )}
    </main>
  );
}
