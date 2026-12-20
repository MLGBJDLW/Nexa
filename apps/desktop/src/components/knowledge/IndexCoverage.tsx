import { useTranslation } from '../../i18n';

export function IndexCoverage({ label, count, total }: { label: string; count: number; total: number }) {
  const { locale } = useTranslation();
  return <div className="min-w-0 space-y-1.5">
    <div className="flex flex-wrap justify-between gap-x-2 gap-y-1 text-xs">
      <span className="text-text-secondary">{label}</span>
      <span className="tabular-nums text-text-primary">{total ? count.toLocaleString(locale) + ' / ' + total.toLocaleString(locale) : '—'}</span>
    </div>
    <div className="h-1 rounded-full bg-surface-3">
      <div className="h-full rounded-full bg-accent" style={{width: (total ? Math.min(100, count * 100 / total) : 0) + '%'}}/>
    </div>
  </div>;
}
