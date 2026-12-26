import { useLayoutEffect, useRef, type RefObject } from 'react';

export type PanelLayout = 'idle' | 'listening' | 'expanded' | 'review';

// Measure only the first line. Never size the host from its previous viewport
// or a status sent back by the other webview. This also bounds very long pastes.
function lineWidth(text: string, size: number) {
  const first = text.slice(0, 96).split('\n', 1)[0];
  let width = 0;
  for (const c of first) {
    if (/\p{Mark}/u.test(c)) continue;
    width += /[^\u0000-\u02ff]/u.test(c) ? size : /[MW@%]/u.test(c) ? size * .92 : size * .54;
  }
  return Math.ceil(width);
}

export function panelWidth(layout: PanelLayout, draft: string, status: string, collapsed: boolean,
  menu: boolean, compact: boolean, pet: boolean, active: boolean, plan: boolean) {
  if (layout === 'review' && !collapsed) return 496;
  if (menu) return 364;
  const grip = pet ? 0 : 44;
  if (collapsed) return Math.min(330, Math.max(174, 96 + grip + lineWidth(status, 13)));
  if (compact) {
    // The microphone and live levels move to the perch, leaving just
    // the status and Stop in the pill. Keep the side buttons in bounds.
    return Math.min(340, Math.max(122, lineWidth(status, 13) + 66) + (pet ? 0 : 98));
  }
  const controls = 115 + grip + (active ? 34 : 0) + (plan ? 54 : 0);
  if (layout === 'expanded') return Math.min(530, Math.max(412, lineWidth(draft, 14) + controls));
  return Math.min(530, Math.max(293, lineWidth(draft, 14) + controls));
}

// Keep the editor, its caret, and the stop hitbox at their real positions.
// Morph only the backdrop when the shell changes width. Measuring after the
// host resize also handles transitions across monitors with fractional DPI.
export function usePillMotion(root: RefObject<HTMLElement | null>, reduced: boolean) {
  const last = useRef(0);
  useLayoutEffect(() => {
    const shell = root.current?.querySelector<HTMLElement>('.cu-shell');
    const glass = shell?.querySelector<HTMLElement>('.cu-glass');
    if (!shell || !glass || reduced || !glass.animate) return;
    let motion: Animation | undefined;
    const observer = new ResizeObserver(() => {
      const width = shell.offsetWidth;
      const from = last.current;
      last.current = width;
      if (!width || !from || Math.abs(from - width) < 5) return;
      // Never scale past the native region on collapse. The glass may
      // spring inwards, but its two rounded edges must remain visible.
      const start = from > width ? .96 : Math.max(.42, from / width);
      motion?.cancel();
      motion = glass.animate(
        [{ transform: `scaleX(${start})` }, { transform: 'scaleX(1)' }],
        { duration: 200, easing: 'cubic-bezier(.22,.8,.24,1)' },
      );
    });
    observer.observe(shell);
    return () => {
      observer.disconnect();
      motion?.cancel();
      last.current = 0;
    };
  }, [root, reduced]);
}
