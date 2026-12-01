import type { ReactNode } from 'react';
import { ChevronDown } from 'lucide-react';

export function SpeechSettingsHeader({ icon, title, summary, children, expanded, onToggle }: {
  icon: ReactNode;
  title: string;
  summary: string;
  children?: ReactNode;
  expanded: boolean;
  onToggle: () => void;
}) {
  return (
    <button type="button" aria-expanded={expanded} onClick={onToggle}
      className="flex w-full items-center gap-3 p-3 text-left transition-colors hover:bg-surface-3/40">
      <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-accent/10 text-accent">
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="text-sm font-semibold text-text-primary">{title}</h3>
          {children}
        </div>
        <p className="mt-0.5 truncate text-xs text-text-tertiary">{summary}</p>
      </div>
      <ChevronDown aria-hidden="true" size={16} className={`shrink-0 text-text-tertiary transition-transform ${expanded ? 'rotate-180' : ''}`} />
    </button>
  );
}
