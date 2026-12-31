import {
  memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState,
  type CSSProperties, type KeyboardEvent, type PointerEvent,
} from 'react';
import { Clock3, GripVertical, MessageSquareText } from 'lucide-react';
import { useTranslation } from '../../i18n';
import './turnNavigator.css';

export interface TurnNavigationItem {
  id: string;
  userMessageId: string;
  content: string;
  createdAt?: string;
}

const MAX_TICKS = 39;
const clamp = (x: number, min: number, max: number) => Math.min(max, Math.max(min, x));

/** Sample only the paint surface. All indices remain individually addressable. */
function visibleStops(count: number, active: number, preview: number | null) {
  const length = Math.min(count, MAX_TICKS);
  if (count <= length) return Array.from({ length }, (_, index) => index);
  const last = count - 1;
  const pinned = new Set([0, last, active]);
  if (preview != null) pinned.add(preview);
  const stops = Array.from({ length }, (_, slot) => Math.round(last * slot / (length - 1)));
  for (const index of pinned) {
    if (stops.includes(index)) continue;
    let nearest = -1;
    for (let i = 1; i < length - 1; i++) {
      if (pinned.has(stops[i])) continue;
      if (nearest < 0 || Math.abs(stops[i] - index) < Math.abs(stops[nearest] - index)) nearest = i;
    }
    if (nearest >= 0) stops[nearest] = index;
  }
  return stops.sort((a, b) => a - b);
}

const previews = new WeakMap<TurnNavigationItem, string>();

function excerpt(item: TurnNavigationItem) {
  const cached = previews.get(item);
  if (cached) return cached;
  const { content } = item;
  // Large pasted prompts never need a second, fully normalized string.
  const compact = content.slice(0, 512).replace(/\s+/g, ' ').trim();
  const chars = Array.from(compact);
  const result = chars.length > 100 || content.length > 512 ? chars.slice(0, 99).join('').trimEnd() + '…' : compact || '…';
  previews.set(item, result);
  return result;
}

type Gesture = {
  id: number; x: number; y: number; initial: number;
  top: number; height: number; left: number;
  index: number; moved: boolean; precision: { index: number; y: number } | null;
};

type Preview = { index: number; mode: 'hover' | 'focus' | 'drag' | 'precision' };

export const TurnNavigator = memo(function TurnNavigator({
  items, activeId, onSelect, messageAreaLabel, compact,
}: {
  items: readonly TurnNavigationItem[];
  activeId: string | null;
  onSelect: (id: string) => void;
  messageAreaLabel: string;
  compact?: { top: number; height: number };
}) {
  const { t, locale } = useTranslation();
  const count = items.length;
  const active = useMemo(() => Math.max(0, items.findIndex(item => item.id === activeId)), [items, activeId]);
  const root = useRef<HTMLElement>(null);
  const drag = useRef<Gesture | null>(null);
  const frame = useRef<number | null>(null);
  const pendingFocus = useRef<number | null>(null);
  const swallowClick = useRef(false);
  const [peek, setPeek] = useState<Preview | null>(null);
  const preview = peek && peek.index < count ? peek : null;
  const stops = useMemo(() => visibleStops(count, active, preview?.index ?? null), [count, active, preview?.index]);
  const activeSlot = stops.indexOf(active);
  const previewSlot = preview ? stops.indexOf(preview.index) : -1;
  const date = useMemo(() => compact ? null : new Intl.DateTimeFormat(locale, {
    month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit',
  }), [compact, locale]);

  const hide = useCallback(() => {
    if (frame.current != null) cancelAnimationFrame(frame.current);
    frame.current = null;
    pendingFocus.current = null;
    drag.current = null;
    setPeek(null);
  }, []);

  // Never retarget a pending gesture when a different conversation or
  // another history window replaces the list under the pointer.
  const firstId = items[0]?.id;
  const lastId = items[count - 1]?.id;
  useLayoutEffect(() => {
    hide();
  }, [hide, firstId, lastId, count]);
  useEffect(() => {
    window.addEventListener('blur', hide);
    return () => {
      window.removeEventListener('blur', hide);
      if (frame.current != null) cancelAnimationFrame(frame.current);
    };
  }, [hide]);
  useLayoutEffect(() => {
    const index = pendingFocus.current;
    if (index == null) return;
    const button = root.current?.querySelector<HTMLButtonElement>('[data-turn-navigation-index="' + index + '"]');
    if (!button) return;
    pendingFocus.current = null;
    button.focus({ preventScroll: true });
  }, [stops]);
  if (count < 2) return null;

  function keyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.key === 'Escape') {
      if (drag.current || preview) {
        event.preventDefault();
        event.stopPropagation();
        swallowClick.current = true;
        hide();
      }
      return;
    }
    if (event.altKey || event.ctrlKey || event.metaKey || drag.current) return;
    const button = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-turn-navigation-index]');
    if (!button) return;
    const index = Number(button.dataset.turnNavigationIndex);
    const stride = Math.max(2, Math.round(count / 10));
    const deltas: Record<string, number> = {
      ArrowUp: -1, ArrowLeft: -1, ArrowDown: 1, ArrowRight: 1,
      PageUp: -stride, PageDown: stride, Home: -count, End: count,
    };
    if (!Object.prototype.hasOwnProperty.call(deltas, event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    const next = clamp(index + deltas[event.key], 0, count - 1);
    if (next === index) return;
    pendingFocus.current = next;
    setPeek({ index: next, mode: 'focus' });
    onSelect(items[next].id);
  }

  function start(event: PointerEvent<HTMLButtonElement>, index: number) {
    if (event.button !== 0 || !event.isPrimary || drag.current) return;
    const rect = event.currentTarget.parentElement!.getBoundingClientRect();
    if (!rect.height) return;
    swallowClick.current = false;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = {
      id: event.pointerId, x: event.clientX, y: event.clientY, initial: index, index,
      moved: false, precision: null, top: rect.top, height: rect.height, left: rect.left,
    };
    setPeek({ index, mode: 'drag' });
  }

  function update(event: PointerEvent<HTMLElement>, state: Gesture) {
    const dy = event.clientY - state.y;
    if (!state.moved && Math.hypot(event.clientX - state.x, dy) < 3) return;
    state.moved = true;
    // Moving away from the edge switches to single-turn increments. This
    // gives even a 5,000-turn thread precise control without tiny hit boxes.
    if (count > MAX_TICKS && event.clientX < state.left - 22) {
      state.precision ??= { index: state.index, y: event.clientY };
      state.index = clamp(state.precision.index + Math.round((event.clientY - state.precision.y) / 5), 0, count - 1);
    } else {
      state.precision = null;
      const slot = (event.clientY - state.top) * stops.length / state.height - 0.5;
      state.index = clamp(Math.round(slot * (count - 1) / (stops.length - 1)), 0, count - 1);
    }
  }

  function move(event: PointerEvent<HTMLElement>) {
    const state = drag.current;
    if (!state || state.id !== event.pointerId) return;
    update(event, state);
    if (!state.moved || frame.current != null) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      if (drag.current !== state) return;
      const mode = state.precision ? 'precision' : 'drag';
      setPeek(old => old?.index === state.index && old.mode === mode ? old : { index: state.index, mode });
    });
  }

  function release(event: PointerEvent<HTMLElement>) {
    const state = drag.current;
    if (!state || state.id !== event.pointerId) return;
    update(event, state);
    const index = state.moved ? state.index : state.initial;
    swallowClick.current = true;
    hide();
    if (event.pointerType === 'mouse' && event.clientX >= state.left && event.clientY >= state.top &&
        event.clientY <= state.top + state.height) setPeek({ index, mode: 'hover' });
    onSelect(items[index].id);
  }

  const totalSlots = stops.length;
  const step = 100 / totalSlots;
  const position = (slot: number) => String((slot + 0.5) * step) + '%';
  const style = {
    '--turn-height': Math.min(compact?.height ?? 332, (compact ? 24 : 22) * totalSlots) + 'px',
    top: compact?.top,
    '--turn-inset': String(step / 2) + '%',
    '--turn-progress': activeSlot / (totalSlots - 1),
    '--turn-active': position(activeSlot),
    '--turn-preview': position(previewSlot >= 0 ? previewSlot : activeSlot),
  } as CSSProperties;
  return (
    <nav ref={root} aria-label={messageAreaLabel + ' · ' + count} aria-orientation="vertical" aria-live="off"
      data-active-index={active} data-variant="thread-minimap" data-testid="chat-turn-navigator"
      data-mode={preview?.mode} data-compact={compact ? 'true' : undefined} className="turn-navigator" style={style}
      onKeyDown={keyDown}
      onBlur={event => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null) && !drag.current && pendingFocus.current == null) hide();
      }}
      onPointerLeave={() => { if (!drag.current && preview?.mode !== 'focus') hide(); }}
      onPointerMove={move} onPointerUp={release}
      onPointerCancel={event => { if (drag.current?.id === event.pointerId) { swallowClick.current = true; hide(); } }}
      onLostPointerCapture={event => { if (drag.current?.id === event.pointerId) hide(); }}>
      <div className="turn-navigator__scale">
        <div className="turn-navigator__spine" aria-hidden="true">
          <span data-testid="chat-turn-minimap-progress"/>
        </div>
        <span className="turn-navigator__current" aria-hidden="true"/>
        {stops.map((index, slot) => {
          const item = items[index];
          const text = excerpt(item);
          const current = index === active;
          const pointed = previewSlot === slot;
          const distance = Math.abs(slot - (previewSlot < 0 ? activeSlot : previewSlot));
          const near = Math.max(0, 1 - distance / 4);
          const large = slot % 5 === 0 || slot === totalSlots - 1;
          const length = pointed ? 27 : current ? 20 : (large ? 11 : 6) + near * near * (preview ? 18 : 6);
          const timestamp = pointed && item.createdAt ? Date.parse(item.createdAt) : NaN;
          return <button key={slot} type="button" aria-label={'#' + (index + 1) + ' · ' + text}
            aria-current={current ? 'step' : undefined} aria-posinset={index + 1} aria-setsize={count}
            data-turn-navigation-id={item.id} data-turn-navigation-index={index}
            tabIndex={current ? 0 : -1} className="turn-navigator__stop"
            onFocus={e => { if (!drag.current && e.currentTarget.matches(':focus-visible')) setPeek({ index, mode: 'focus' }); }}
            onPointerEnter={event => {
              if (!drag.current && event.pointerType === 'mouse') setPeek({ index, mode: 'hover' });
            }}
            onPointerDown={e => start(e,index)}
            onClick={event => {
              if (event.detail && swallowClick.current) { swallowClick.current = false; return; }
              onSelect(item.id);
            }}>
            <span className="turn-navigator__tick" aria-hidden="true"
              data-testid="chat-turn-minimap-marker" data-active={current} data-pointed={pointed}
              style={{ transform: 'scaleX(' + length / 28 + ')', opacity: current || pointed ? 1 : (large ? 0.52 : 0.32) + near * 0.34 }}/>
            {pointed && <span className="turn-navigator__card" data-testid="chat-turn-preview" aria-hidden="true">
              <span className="turn-navigator__meta">
                <span className="turn-navigator__number"><MessageSquareText size={13}/> {index + 1}<span>/ {count}</span></span>
                {date && Number.isFinite(timestamp) && <span className="turn-navigator__time"><Clock3 size={11}/> {date.format(timestamp)}</span>}
              </span>
              <span dir="auto" className="turn-navigator__excerpt">{text}</span>
              {count > MAX_TICKS && <span className="turn-navigator__fine">
                <GripVertical size={12}/>{t(preview?.mode === 'precision' ? 'chat.turnFineActive' : 'chat.turnFineHint')}
              </span>}
            </span>}
          </button>;
        })}
      </div>
    </nav>
  );
});
