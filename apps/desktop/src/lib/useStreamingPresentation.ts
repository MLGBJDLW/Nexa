import { useEffect, useRef, useState } from 'react';
import { useDisplayPreferences } from './displayPreferences';
import { TextPresentation } from './streaming/textPresentation';

// Keep larger provider bursts on the configured progressive reveal clock.
export const SMALL_TEXT_BATCH = 160;

export function useStreamingPresentation(content: string, streaming: boolean, reduceMotion = false, liveAnswer = false) {
  const { streamingMode } = useDisplayPreferences();
  // The host has already released this answer to the transcript. Render its
  // first small batch on mount, without waiting a second presentation tick.
  // Keep large catch-up snapshots and non-answer streams on their usual clock.
  const eager = liveAnswer && content.length <= SMALL_TEXT_BATCH;
  const [presented, setPresented] = useState(!streaming || eager ? content : '');
  const shown = useRef(presented);
  // An initial empty or whitespace-only block can stay mounted until text
  // arrives. Let the presentation controller adopt that first visible sample
  // immediately too, so smooth reveal cannot rewind it to a shorter prefix.
  const batch = streaming && !(eager && !/\S/.test(presented) && /\S/.test(content));
  const latest = useRef({ content, batch });
  latest.current = { content, batch };
  const controller = useRef<TextPresentation | null>(null);
  useEffect(() => {
    const projection = new TextPresentation(shown.current, streamingMode, reduceMotion, text => {
      shown.current = text;
      setPresented(text);
    });
    controller.current = projection;
    projection.update(latest.current.content, latest.current.batch);
    return () => { projection.dispose(); if (controller.current === projection) controller.current = null; };
  }, [streamingMode, reduceMotion]);
  useEffect(() => { controller.current?.update(content, batch); }, [content, batch]);
  return !batch || !content.startsWith(presented) ? content : presented;
}
