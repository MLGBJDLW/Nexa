import { ChevronLeft, ChevronRight } from 'lucide-react';

export function PageNavigation({ page, count, label, go }: {
  page: number; count: number; label: string; go: (page: number) => void;
}) {
  const control = 'shrink-0 rounded p-1.5 hover:bg-surface-2 disabled:opacity-35';
  return <div className="flex items-center gap-1 text-xs text-text-secondary">
    <button type="button" className={control} disabled={page <= 1} onClick={() => go(page-1)} aria-label={label + ' ' + (page-1)}><ChevronLeft size={16}/></button>
    <form key={page} className="inline-flex items-center gap-1" onSubmit={event => {
      event.preventDefault();
      const next = Number(new FormData(event.currentTarget).get('page'));
      if (Number.isInteger(next) && next >= 1 && next <= count) go(next);
    }}>
      <input name="page" className="w-14 rounded border border-border bg-surface-0 p-1 text-center" type="number" aria-label={label} min={1} max={count} defaultValue={page}/>
      <span className="whitespace-nowrap">/ {count}</span>
    </form>
    <button type="button" className={control} disabled={page >= count} onClick={() => go(page+1)} aria-label={label + ' ' + (page+1)}><ChevronRight size={16}/></button>
  </div>;
}
