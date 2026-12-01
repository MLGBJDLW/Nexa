import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from '../../components/ui/Button';
import { useTranslation } from '../../i18n';
import { PracticeConnection, usePracticeRevision } from './PracticeConnection';

interface Sample {
  id: string;
  conversationTitle: string;
  text: string;
}
interface Pair {
  baseline: string;
  candidate: string;
}
interface Result {
  sample: Sample;
  options: [string, string];
  candidateIndex: 0 | 1;
  vote?: 0 | 1 | 'tie';
}
interface Props {
  projectId: string;
  rule: string;
}

export function RuleTrial({ projectId, rule }: Props) {
  const { t } = useTranslation();
  const revision = usePracticeRevision();
  const [open, setOpen] = useState(false);
  return (
    <details
      className="mt-2 rounded border border-border p-2 text-xs"
      onToggle={(e) => setOpen(e.currentTarget.open)}
    >
      <summary className="cursor-pointer font-medium">{t('practice.trial')}</summary>
      {open && <TrialCases key={projectId + revision} projectId={projectId} rule={rule} />}
    </details>
  );
}

function TrialCases({ projectId, rule }: Props) {
  const { t } = useTranslation();
  const [samples, setSamples] = useState<Sample[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [route, setRoute] = useState('');
  const [results, setResults] = useState<Result[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [load, setLoad] = useState(0);
  const version = useRef(0);
  useEffect(() => {
    const id = ++version.current;
    setResults([]);
    setError('');
    setBusy(false);
    return () => {
      if (version.current === id) version.current++;
    };
  }, [rule, route, selected]);
  useEffect(() => {
    let active = true;
    void invoke<Sample[]>('list_rule_samples_cmd', { projectId })
      .then((v) => {
        if (active) setSamples(v);
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    return () => {
      active = false;
      version.current++;
    };
  }, [projectId, load]);
  async function run() {
    const id = version.current;
    setBusy(true);
    setError('');
    setResults([]);
    try {
      for (const sample of samples.filter((s) => selected.includes(s.id))) {
        if (id !== version.current) break;
        const pair = await invoke<Pair>('compare_project_rule_cmd', {
          projectId,
          messageId: sample.id,
          connectionId: route,
          rule,
        });
        if (id !== version.current) break;
        const candidateIndex = (crypto.getRandomValues(new Uint8Array(1))[0] % 2) as 0 | 1;
        const options: [string, string] =
          candidateIndex === 0 ? [pair.candidate, pair.baseline] : [pair.baseline, pair.candidate];
        setResults((old) => [...old, { sample, options, candidateIndex }]);
      }
    } catch (e) {
      if (id === version.current) setError(String(e));
    } finally {
      if (id === version.current) setBusy(false);
    }
  }
  function vote(sampleId: string, choice: 0 | 1 | 'tie') {
    setResults((list) =>
      list.map((row) => (row.sample.id === sampleId ? { ...row, vote: choice } : row)),
    );
  }
  return (
    <div className="mt-3 space-y-3">
      <p>{t('practice.trialHint')}</p>
      <PracticeConnection value={route} onChange={setRoute} disabled={busy} />
      <div className="max-h-48 overflow-auto">
        {samples.map((sample) => (
          <label key={sample.id} className="flex items-start gap-2 py-1">
            <input
              type="checkbox"
              checked={selected.includes(sample.id)}
              disabled={busy || (!selected.includes(sample.id) && selected.length >= 3)}
              onChange={(e) =>
                setSelected(
                  e.target.checked ? [...selected, sample.id] : selected.filter((x) => x !== sample.id),
                )
              }
            />
            <span className="min-w-0 break-words">
              <strong>{sample.conversationTitle}</strong> · {sample.text.slice(0, 240)}
            </span>
          </label>
        ))}
      </div>
      {samples.length === 0 && !error && <p>{t('practice.noSamples')}</p>}
      <Button
        size="sm"
        loading={busy}
        disabled={!rule.trim() || rule.length > 4000 || !route || !selected.length}
        onClick={() => void run()}
      >
        {t('practice.compare', { calls: selected.length * 2 })}
      </Button>
      {error && (
        <p role="alert" className="text-danger">
          {error}{' '}
          <button
            onClick={() => {
              setError('');
              setLoad((v) => v + 1);
            }}
          >
            {t('common.retry')}
          </button>
        </p>
      )}
      {results.map((row) => (
        <section className="space-y-2 border-t border-border pt-2" key={row.sample.id}>
          <p className="font-medium">{row.sample.text.slice(0, 450)}</p>
          <div className="grid gap-2 sm:grid-cols-2">
            {row.options.map((output, index) => (
              <div className="min-w-0 space-y-1 rounded bg-surface-0 p-2" key={index}>
                <strong>
                  {index === 0 ? 'A' : 'B'}{' '}
                  {row.vote !== undefined &&
                    t(index === row.candidateIndex ? 'practice.withRule' : 'practice.withoutRule')}
                </strong>
                <p className="whitespace-pre-wrap break-words">{output}</p>
                {row.vote === undefined && (
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => vote(row.sample.id, index as 0 | 1)}
                  >
                    {t('practice.prefer', { option: index === 0 ? 'A' : 'B' })}
                  </Button>
                )}
              </div>
            ))}
          </div>
          {row.vote === undefined ? (
            <Button size="sm" variant="ghost" onClick={() => vote(row.sample.id, 'tie')}>
              {t('practice.tied')}
            </Button>
          ) : (
            <p role="status">
              {t('practice.vote', {
                option: row.vote === 'tie' ? t('practice.tied') : row.vote === 0 ? 'A' : 'B',
              })}
            </p>
          )}
        </section>
      ))}
    </div>
  );
}
