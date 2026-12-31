import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { useThemeDurationScale } from '../../lib/ThemeProvider';
import { MOTION_DURATION, useReducedMotionPreference } from '../../lib/uiMotion';

type CollapsibleMotionMode = 'compact' | 'heavy';

interface CollapsibleMotionProps {
  open: boolean;
  children: ReactNode;
  mode?: CollapsibleMotionMode;
  className?: string;
  contentClassName?: string;
  testId?: string;
}

/**
 * Shared disclosure seam for chat UI. Compact content uses a grid-track
 * transition. Heavy content never animates layout height: it clips/translates
 * a mounted, bounded scroll container and removes it after the exit motion.
 */
export function CollapsibleMotion({
  open,
  children,
  mode = 'compact',
  className = '',
  contentClassName = '',
  testId,
}: CollapsibleMotionProps) {
  const shouldReduceMotion = useReducedMotionPreference();
  const scale = useThemeDurationScale();
  const [present, setPresent] = useState(open);
  const compactContent = useRef<ReactNode>(null);

  // The composer clears its active command on close. Retain the committed
  // capsule for its exit only, without retaining heavyweight diff trees.
  useLayoutEffect(() => {
    if (mode === 'compact' && open) compactContent.current = children;
    else if (!present || mode !== 'compact') compactContent.current = null;
  }, [children, mode, open, present]);

  useEffect(() => {
    if (open) {
      setPresent(true);
      return undefined;
    }

    if (!present) return;
    if (shouldReduceMotion || !scale) {
      setPresent(false);
      return undefined;
    }

    const duration = mode === 'heavy' ? MOTION_DURATION.deliberate : MOTION_DURATION.normal;
    const timeout = window.setTimeout(() => setPresent(false), duration * scale);
    return () => window.clearTimeout(timeout);
  }, [mode, open, present, scale, shouldReduceMotion]);

  if (!open && (!present || shouldReduceMotion || !scale)) return null;

  return (
    <div
      data-testid={testId}
      data-open={open ? 'true' : 'false'}
      data-motion={mode}
      aria-hidden={!open}
      inert={!open}
      className={`nexa-collapsible-motion nexa-collapsible-motion--${mode} ${className}`}
    >
      <div className={`nexa-collapsible-motion__content ${contentClassName}`}>
        {!open && mode === 'compact' ? compactContent.current : children}
      </div>
    </div>
  );
}

export function FadeMotion({
  visible,
  children,
  className = '',
}: {
  visible: boolean;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div data-visible={visible ? 'true' : 'false'} className={`nexa-fade-motion ${className}`}>
      {children}
    </div>
  );
}

export function OverlayMotion({ children, className = '' }: { children: ReactNode; className?: string }) {
  return <div className={`nexa-overlay-motion ${className}`}>{children}</div>;
}
