import { createContext, useContext, useId, type HTMLAttributes, type ButtonHTMLAttributes, type KeyboardEvent, type ReactNode } from 'react';
import { motion } from 'framer-motion';
import { MOTION_DURATION, SOFT_EASE, useReducedMotionPreference } from '../../lib/uiMotion';
import { useThemeDurationScale } from '../../lib/ThemeProvider';

const Indicator = createContext<ReactNode>(null);

/** Keep the sliding marker local to this strip, even for repeated source cards. */
export function TabStrip({ indicator, children, ...props }: HTMLAttributes<HTMLDivElement> & { indicator: string }) {
  const id = useId();
  const reduced = useReducedMotionPreference();
  const scale = useThemeDurationScale();
  const marker = (
    <motion.span
      aria-hidden="true"
      layoutId={reduced || !scale ? undefined : id}
      transition={{ duration: MOTION_DURATION.deliberate * scale / 1000, ease: SOFT_EASE }}
      className={`nexa-tab-indicator pointer-events-none absolute -z-10 ${indicator}`}
    />
  );
  return (
    <div onKeyDown={props.role === 'tablist' ? navigateTabs : undefined} {...props}>
      <Indicator.Provider value={marker}>{children}</Indicator.Provider>
    </div>
  );
}

function navigateTabs(event: KeyboardEvent<HTMLDivElement>) {
  if (event.defaultPrevented || event.altKey || event.metaKey || event.ctrlKey) return;
  const tabs = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>(':scope > button[role="tab"]:enabled'));
  const index = tabs.indexOf(event.target as HTMLButtonElement);
  if (index < 0) return;
  let next: number;
  switch (event.key) {
    case 'ArrowRight': next = (index + 1) % tabs.length; break;
    case 'ArrowLeft': next = (index + tabs.length - 1) % tabs.length; break;
    case 'Home': next = 0; break;
    case 'End': next = tabs.length - 1; break;
    default: return;
  }
  event.preventDefault();
  tabs[next].focus();
  if (next !== index) tabs[next].click();
}

export function TabButton({ selected, children, className = '', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { selected: boolean }) {
  const marker = useContext(Indicator);
  return (
    <button
      type="button"
      {...props}
      {...(props.role === 'tab' ? { 'aria-selected': selected, tabIndex: selected ? 0 : -1 } : { 'aria-pressed': selected })}
      className={`relative isolate transition-colors motion-reduce:transition-none ${className}`}
    >
      {selected && marker}
      {children}
    </button>
  );
}
