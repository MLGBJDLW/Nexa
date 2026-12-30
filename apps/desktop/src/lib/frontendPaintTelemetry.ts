import { invoke } from '@tauri-apps/api/core';

export const recordAgentFrontendPaint = (
  conversationId: string,
  runId: string,
  turnId: string,
  elapsedMs: number,
  answer = false,
) => invoke<void>('record_agent_frontend_paint_cmd', {
  conversationId,
  runId,
  turnId,
  elapsedMs: Math.max(0, Math.round(elapsedMs)),
  answer,
});

// Called from the committed live reply only. A store notification, caret,
// thinking trace or a hidden/virtualized row does not constitute an answer.
export function observeAnswerPaint(container: HTMLElement, report: () => void): () => void {
  let active = true;
  let intersecting = false;
  let frame = 0;
  const visible = () => active && intersecting && !document.hidden && container.isConnected
    && (container.checkVisibility?.({ checkOpacity: true, checkVisibilityCSS: true }) ?? true)
    && !!container.querySelector('.prose-chat')?.textContent?.trim();

  const schedule = () => {
    if (!active || frame || !intersecting || document.hidden) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      if (!visible()) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        if (!visible()) return;
        stop();
        report();
      });
    });
  };
  const intersection = new IntersectionObserver(entries => {
    const entry = entries[entries.length - 1];
    intersecting = entry.isIntersecting && entry.intersectionRect.height > 0 && entry.intersectionRect.width > 0;
    schedule();
  });
  // Markdown may mount as a zero-height placeholder. IntersectionObserver
  // treats an empty rectangle touching the viewport as already intersecting,
  // so its first non-zero layout need not cross another threshold.
  const layout = new ResizeObserver(entries => {
    if (!active || intersecting || !entries.some(entry => entry.contentRect.height > 0)) return;
    intersection.unobserve(container);
    intersection.observe(container);
  });
  const changes = new MutationObserver(schedule);
  function stop() {
    active = false;
    intersection.disconnect();
    layout.disconnect();
    changes.disconnect();
    document.removeEventListener('visibilitychange', schedule);
    cancelAnimationFrame(frame);
  }
  intersection.observe(container);
  layout.observe(container);
  changes.observe(container, { subtree: true, childList: true, characterData: true });
  document.addEventListener('visibilitychange', schedule);
  return stop;
}
