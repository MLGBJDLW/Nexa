import { useState } from 'react';
import { useTranslation, type TranslationKey } from '../../i18n';
import { Input } from '../../components/ui/Input';
import { Button } from '../../components/ui/Button';
import { compareTariffs, type CostRange } from './decisionThreshold';

const fields: [keyof CostRange, TranslationKey][] = [
  ['fixedA', 'practice.fixedA'],
  ['rateA', 'practice.rateA'],
  ['fixedB', 'practice.fixedB'],
  ['rateB', 'practice.rateB'],
  ['low', 'practice.low'],
  ['high', 'practice.high'],
];
export function DecisionComparison({ onSearch }: { onSearch: (q: string) => void }) {
  const { t } = useTranslation();
  const [inputs, setInputs] = useState<CostRange>({
    fixedA: '',
    rateA: '',
    fixedB: '',
    rateB: '',
    low: '',
    high: '',
  });
  const [measure, setMeasure] = useState('');
  const [unit, setUnit] = useState('');
  const [linear, setLinear] = useState(false);
  const result = compareTariffs(inputs);
  return (
    <details
      className="mb-4 rounded-xl border border-border bg-surface-1 p-3"
      data-testid="decision-comparison"
    >
      <summary className="cursor-pointer text-sm font-medium text-text-secondary">
        {t('practice.decide')}
      </summary>
      <div className="mt-3 space-y-3 text-sm">
        <p className="text-text-secondary">{t('practice.pricingHint')}</p>
        <label className="block">
          {t('practice.unit')}
          <Input value={unit} maxLength={60} onChange={(e) => setUnit(e.target.value)} />
        </label>
        <div className="grid gap-2 sm:grid-cols-2">
          {fields.map(([key, label]) => (
            <label key={key}>
              {t(label)}
              <Input
                inputMode="decimal"
                value={inputs[key]}
                onChange={(e) => setInputs({ ...inputs, [key]: e.target.value })}
              />
            </label>
          ))}
        </div>
        <label className="flex items-start gap-2">
          <input type="checkbox" checked={linear} onChange={(e) => setLinear(e.target.checked)} />
          {t('practice.linear')}
        </label>
        {result && linear && unit.trim() ? (
          <div className="space-y-2" aria-live="polite">
            {result.crossover !== null && (
              <p>{t('practice.cross', { value: result.crossover + ' ' + unit.trim() })}</p>
            )}
            <p className="font-medium">
              {result.changesWinner
                ? t('practice.switches', { low: result.lowWinner, high: result.highWinner })
                : result.winner
                  ? t(result.tieAtEdge ? 'practice.edge' : 'practice.stable', { winner: result.winner })
                  : t('practice.equal')}
            </p>
            {result.changesWinner && (
              <label className="block">
                {t('practice.findMeasure')}
                <Input value={measure} maxLength={240} onChange={(e) => setMeasure(e.target.value)} />
                <Button
                  className="mt-2"
                  size="sm"
                  disabled={measure.trim().length < 2}
                  onClick={() => onSearch(measure.trim())}
                >
                  {t('practice.searchUsage')}
                </Button>
              </label>
            )}
          </div>
        ) : (
          !result &&
          Object.values(inputs).every((v) => v.trim()) && (
            <p role="alert" className="text-warning">
              {t('practice.invalidRange')}
            </p>
          )
        )}
      </div>
    </details>
  );
}
