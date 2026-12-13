import { Fragment, useCallback, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { defaultRangeExtractor, useVirtualizer, useWindowVirtualizer } from '@tanstack/react-virtual';

interface Props<T> {
  rows: readonly T[];
  rowKey: (row: T, index: number) => string | number;
  estimate: number;
  gap?: number;
  pinnedIndex?: number;
  children: (row: T, index: number) => ReactNode;
}

export function WindowedRows<T>(props: Props<T>) {
  if (props.rows.length < 32) {
    return <>{props.rows.map((row, index) =>
      <Fragment key={props.rowKey(row, index)}>{props.children(row, index)}</Fragment>)}</>;
  }
  return <MeasuredRows {...props} />;
}

function MeasuredRows<T>({ rows, rowKey, estimate, gap = 0, pinnedIndex, children }: Props<T>) {
  const host = useRef<HTMLDivElement>(null);
  const [scroll, setScroll] = useState<{ element: HTMLElement | null; offset: number }>();
  const [focused, setFocused] = useState<string | number | null>(null);
  useLayoutEffect(() => {
    const list = host.current!;
    let scroller = list.parentElement;
    while (scroller && scroller !== document.body && !/^(auto|scroll|overlay)$/.test(getComputedStyle(scroller).overflowY)) {
      scroller = scroller.parentElement;
    }
    const element = scroller === document.body ? null : scroller;
    const update = () => {
      const offset = list.getBoundingClientRect().top + (element
        ? element.scrollTop - element.getBoundingClientRect().top - element.clientTop : window.scrollY);
      setScroll(prev => prev?.element === element && prev.offset === offset ? prev : { element, offset });
    };
    update();
    // Previous rows/groups may resize as history or inline media loads.
    const observer = new ResizeObserver(update);
    for (let ancestor: HTMLElement | null = list; ancestor && ancestor !== element && ancestor !== document.body; ancestor = ancestor.parentElement) {
      for (let sibling = ancestor.previousElementSibling; sibling; sibling = sibling.previousElementSibling) observer.observe(sibling);
    }
    if (element) observer.observe(element);
    window.addEventListener('resize', update);
    return () => { observer.disconnect(); window.removeEventListener('resize', update); };
  }, []);
  // The virtualizer invalidates all measurements when getItemKey changes.
  // Keep it stable while scrolling or updating the contents of a live row.
  const getItemKey = useCallback((index: number) => rowKey(rows[index], index), [rows, rowKey]);
  const focusedIndex = useMemo(() => focused === null ? -1 :
    rows.findIndex((_, index) => getItemKey(index) === focused), [focused, rows, getItemKey]);
  const options = {
    count: rows.length, estimateSize: () => estimate, getItemKey,
    gap, overscan: 5, scrollMargin: scroll?.offset ?? 0,
    rangeExtractor: (range: Parameters<typeof defaultRangeExtractor>[0]) => {
      const indices = defaultRangeExtractor(range);
      for (const index of [pinnedIndex, focusedIndex]) {
        if (index != null && index >= 0 && index < rows.length && !indices.includes(index)) indices.push(index);
      }
      return indices.sort((a, b) => a - b);
    },
  };
  const withinElement = useVirtualizer({ ...options, enabled: Boolean(scroll?.element), getScrollElement: () => scroll?.element ?? null });
  const withinWindow = useWindowVirtualizer({ ...options, enabled: scroll?.element === null });
  const virtual = scroll?.element === null ? withinWindow : withinElement;
  return <div ref={host} style={{ position: 'relative', flexShrink: 0, height: virtual.getTotalSize() || rows.length * estimate }}>
    {virtual.getVirtualItems().map(row => <div key={row.key} data-index={row.index} ref={virtual.measureElement}
      onFocusCapture={() => setFocused(rowKey(rows[row.index], row.index))}
      onBlurCapture={event => { if (!event.currentTarget.contains(event.relatedTarget)) setFocused(null); }}
      style={{ position: 'absolute', top: 0, left: 0, width: '100%', display: 'flow-root', transform: 'translateY(' + (row.start - options.scrollMargin) + 'px)' }}>
      {children(rows[row.index], row.index)}
    </div>)}
  </div>;
}
