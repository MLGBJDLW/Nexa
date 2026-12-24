import { useReducedMotionPreference as useReducedMotion } from '../../lib/uiMotion';
import { useContext, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { SettingsSurfaceContext, useSettingsSurface, type SettingsSurfaceId } from '../../features/settings/packageSettingsSurfaces';
import { motion, AnimatePresence } from 'framer-motion';
import { ChevronDown } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { getSoftCollapseMotion, INSTANT_TRANSITION } from '../../lib/uiMotion';

interface SectionProps {
  icon: ReactNode;
  title: string;
  children: ReactNode;
  delay?: number;
  description?: string;
  summary?: ReactNode;
  collapsible?: boolean;
  defaultOpen?: boolean;
  surface?: SettingsSurfaceId;
  openFor?: readonly SettingsSurfaceId[];
}

export function Section({
  icon,
  title,
  children,
  delay = 0,
  description,
  summary,
  collapsible = false,
  defaultOpen = false,
  surface, openFor,
}: SectionProps) {
  const { t } = useTranslation();
  const shouldReduceMotion = useReducedMotion();
  const [open, setOpen] = useState(defaultOpen);
  const current = useContext(SettingsSurfaceContext);
  const { target, ref: surfaceRef } = useSettingsSurface<HTMLElement>(surface);
  const reveal = target ?? (current && openFor?.includes(current.id) ? current : null);
  useEffect(() => { if (reveal) setOpen(true); }, [reveal]);
  const disclosureId = useId();
  const triggerId = `${disclosureId}-trigger`;
  const panelId = `${disclosureId}-panel`;
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  const toggleOpen = () => {
    if (open && panelRef.current?.contains(document.activeElement)) {
      triggerRef.current?.focus();
    }
    setOpen((value) => !value);
  };

  const header = (
    <div className="flex min-w-0 flex-1 items-start gap-2">
      <span className="mt-0.5 shrink-0 text-accent [&>svg]:size-4">{icon}</span>
      <div className="min-w-0">
        <h2 className="text-sm font-semibold text-text-primary">{title}</h2>
        {description && (
          <p className="mt-1 text-xs leading-relaxed text-text-tertiary">{description}</p>
        )}
      </div>
    </div>
  );

  return (
    <motion.section
      ref={surfaceRef} tabIndex={target ? -1 : undefined}
      initial={shouldReduceMotion ? false : { opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      transition={shouldReduceMotion ? INSTANT_TRANSITION : { duration: 0.24, delay, ease: [0.16, 1, 0.3, 1] }}
      className="scroll-mt-16 overflow-hidden rounded-xl border border-border bg-surface-1 md:scroll-mt-24"
      data-theme-surface="panel"
    >
      {collapsible ? (
        <button
          ref={triggerRef}
          id={triggerId}
          type="button"
          onClick={toggleOpen}
          aria-expanded={open}
          aria-controls={panelId}
          title={open ? t('common.collapse') : t('common.expand')}
          className="flex w-full items-start justify-between gap-3 px-4 py-3 text-left transition-colors hover:bg-surface-2/60"
        >
          {header}
          <div className="flex shrink-0 items-center gap-2">
            {summary}
            <ChevronDown
              aria-hidden="true"
              size={16}
              className={`mt-0.5 text-text-tertiary transition-transform ${open ? 'rotate-180' : ''}`}
            />
          </div>
        </button>
      ) : (
        <div className="px-4 pt-3">
          <div className="mb-3 flex items-center gap-2">{header}</div>
        </div>
      )}

      {collapsible ? (
        <AnimatePresence initial={false}>
          {open && (
            <motion.div
              ref={panelRef}
              id={panelId}
              role="region"
              aria-labelledby={triggerId}
              {...getSoftCollapseMotion(!!shouldReduceMotion)}
              className="overflow-hidden"
            >
              <div className="border-t border-border px-4 py-3">
                {children}
              </div>
            </motion.div>
          )}
        </AnimatePresence>
      ) : (
        <div className="px-4 pb-3">
          {children}
        </div>
      )}
    </motion.section>
  );
}

export function StatCard({ label, value }: { label: string; value: number | string }) {
  return (
    <div className="rounded-lg bg-surface-2 px-4 py-3">
      <p className="text-xs text-text-tertiary">{label}</p>
      <p className="mt-1 text-xl font-bold text-text-primary">{value}</p>
    </div>
  );
}

interface CollapsiblePanelProps {
  surface?: SettingsSurfaceId;
  title: string;
  description?: string;
  children: ReactNode;
  defaultOpen?: boolean;
  summary?: ReactNode;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  testId?: string;
}

export function CollapsiblePanel({
  title,
  description,
  children,
  defaultOpen = false,
  summary,
  open: controlledOpen,
  onOpenChange,
  testId,
  surface,
}: CollapsiblePanelProps) {
  const { t } = useTranslation();
  const shouldReduceMotion = useReducedMotion();
  const [internalOpen, setInternalOpen] = useState(defaultOpen);
  const { target, ref: surfaceRef } = useSettingsSurface<HTMLDivElement>(surface);
  useEffect(() => { if (target) setInternalOpen(true); }, [target]);
  const open = controlledOpen ?? internalOpen;
  const disclosureId = useId();
  const triggerId = `${disclosureId}-trigger`;
  const panelId = `${disclosureId}-panel`;
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const toggleOpen = () => {
    const next = !open;
    if (!next && panelRef.current?.contains(document.activeElement)) {
      triggerRef.current?.focus();
    }
    if (controlledOpen === undefined) {
      setInternalOpen(next);
    }
    onOpenChange?.(next);
  };

  return (
    <div
      ref={surfaceRef} tabIndex={target ? -1 : undefined}
      className="overflow-hidden rounded-lg border border-border bg-surface-1"
      data-theme-surface="panel"
    >
      <button
        ref={triggerRef}
        id={triggerId}
        type="button"
        onClick={toggleOpen}
        aria-expanded={open}
        aria-controls={panelId}
        data-testid={testId ? `${testId}-trigger` : undefined}
        title={open ? t('common.collapse') : t('common.expand')}
        className="flex w-full items-start justify-between gap-3 px-4 py-3 text-left transition-colors hover:bg-surface-2/70"
      >
        <div className="min-w-0">
          <h4 className="text-sm font-medium text-text-primary">{title}</h4>
          {description && (
            <p className="mt-1 text-xs leading-relaxed text-text-tertiary">{description}</p>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {summary}
          <ChevronDown
            aria-hidden="true"
            size={16}
            className={`mt-0.5 text-text-tertiary transition-transform ${open ? 'rotate-180' : ''}`}
          />
        </div>
      </button>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div
            ref={panelRef}
            id={panelId}
            role="region"
            aria-labelledby={triggerId}
            data-testid={testId ? `${testId}-panel` : undefined}
            {...getSoftCollapseMotion(!!shouldReduceMotion)}
            className="overflow-hidden"
          >
            <div className="border-t border-border px-4 py-3">
              {children}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
