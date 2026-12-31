import { createPortal } from 'react-dom';
import { memo, useEffect, useMemo, useState, type RefObject } from 'react';
import { useTranslation } from '../../i18n';
import { TurnNavigator } from '../chat/TurnNavigator';
import type { ChatMessage } from './RemoteTranscript';

// Only mounted prompt nodes participate in geometry reads. The windowed
// transcript can pin any loaded prompt when the user commits a jump.
export const RemoteTurnNavigator = memo(function RemoteTurnNavigator({
  messages, content, scroll, native, onSelect,
}: {
  messages: readonly ChatMessage[];
  content: RefObject<HTMLDivElement | null>;
  scroll: RefObject<HTMLDivElement | null>;
  native: boolean;
  onSelect: (id: string) => void;
}) {
  const { t } = useTranslation();
  const items = useMemo(() => messages
    .filter(message => message.role === 'user' && !message.steering && !message.continuesTurn)
    .map(({ id, content }) => ({ id, userMessageId: id, content })), [messages]);
  const [position, setPosition] = useState<{ id: string; top: number; height: number; right: number } | null>(null);
  // On a populated first render the transcript and scrollport are ancestors.
  // Their refs are attached after child layout effects have already run.
  useEffect(() => {
    const host = content.current;
    const view = native ? scroll.current : document.scrollingElement;
    if (items.length < 2 || !view || !host) { setPosition(null); return; }
    const composer = host.closest('[data-testid="remote-chat"]')?.querySelector('.remote-composer');
    const header = native ? null : document.querySelector('[data-testid="remote-app"] > header');
    const target = native ? view : window;
    let frame = 0;
    const read = () => {
      frame = 0;
      const area = native ? view.getBoundingClientRect() : null;
      const transcript = host.getBoundingClientRect();
      const y1 = Math.max(0, transcript.top, area?.top ?? header?.getBoundingClientRect().bottom ?? 0);
      const y2 = Math.min(window.innerHeight, transcript.bottom, area?.bottom ?? window.innerHeight,
        composer?.getBoundingClientRect().top ?? window.innerHeight);
      const space = y2 - y1;
      // Stay entirely inside the readable region. The web companion has a
      // sticky composer that can cover most of a short or landscape window.
      if (space < 210 || view.scrollHeight <= view.clientHeight + 2) { setPosition(null); return; }
      const top = Math.round((y1 + y2) / 2);
      const height = Math.min(188, Math.floor(space - 148));
      const right = area ? Math.max(3, Math.ceil(window.innerWidth - area.right) + 3) : 3;
      const line = y1 + Math.min(160, space * 0.3);
      let id = items[0].id;
      if (view.scrollHeight - view.scrollTop - view.clientHeight < 24) {
        id = items[items.length - 1].id;
      } else {
        for (const element of host.querySelectorAll<HTMLElement>('.remote-message-user[data-message-id]')) {
          if (element.getBoundingClientRect().top > line) break;
          if (element.dataset.messageId) id = element.dataset.messageId;
        }
      }
      setPosition(previous => previous?.id === id && previous.top === top && previous.height === height && previous.right === right
        ? previous : { id, top, height, right });
    };
    const schedule = () => { if (!frame) frame = requestAnimationFrame(read); };
    const observer = new ResizeObserver(schedule);
    observer.observe(host);
    if (composer) observer.observe(composer);
    if (header) observer.observe(header);
    window.addEventListener('resize', schedule);
    if (native) observer.observe(view);
    target.addEventListener('scroll', schedule, { passive: true });
    schedule();
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', schedule);
      target.removeEventListener('scroll', schedule);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [content, scroll, items, native]);
  // Stay outside the transformed transcript but inherit the native shell's
  // local palette, including its default light theme on dark system settings.
  const portal = native ? content.current?.closest('.mobile-app') : null;
  return position ? createPortal(<TurnNavigator compact={position} items={items} activeId={position.id} onSelect={onSelect}
    messageAreaLabel={t('chat.messageArea')}/>, portal ?? document.body) : null;
});
