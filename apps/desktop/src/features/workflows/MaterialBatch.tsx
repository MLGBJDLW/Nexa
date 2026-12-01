import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation, type TranslationKey } from '../../i18n';
import type { WorkflowAutomationTrigger } from '../../types/workflows';

type Batch = Extract<WorkflowAutomationTrigger, { kind: 'material_batch' }>;
const control = 'w-full rounded border border-border bg-surface-0 px-2 py-1 text-sm';
export function MaterialBatchFields({
  value,
  onChange,
}: {
  value: Batch;
  onChange: (value: Batch) => void;
}) {
  const { t } = useTranslation();
  const setRole = (index: number, key: keyof Batch['roles'][number], text: string) =>
    onChange({
      ...value,
      roles: value.roles.map((role, at) => (at === index ? { ...role, [key]: text } : role)),
    });
  return (
    <fieldset className="space-y-2 rounded border border-border p-3">
      <legend>{t('workflows.batch')}</legend>
      <p className="text-xs text-text-tertiary">{t('workflows.batchHint')}</p>
      {(['store', 'period'] as const).map((key) => (
        <label key={key} className="block text-xs">
          {t(key === 'store' ? 'workflows.batchStore' : 'workflows.batchPeriod')}
          <input
            className={control}
            value={value[key]}
            onChange={(e) => onChange({ ...value, [key]: e.target.value })}
          />
        </label>
      ))}
      {value.roles.map((role, index) => (
        <div key={index} className="grid gap-2 rounded border border-border p-2">
          {(['name', 'filename', 'header'] as const).map((key, at) => (
            <label key={key} className="block text-xs">
              {t((['workflows.batchRole', 'workflows.batchFile', 'workflows.batchHeader'] as const)[at])}
              <input
                className={control}
                value={role[key]}
                onChange={(event) => setRole(index, key, event.target.value)}
              />
            </label>
          ))}
          <button
            type="button"
            className="text-xs text-text-secondary"
            disabled={value.roles.length === 1}
            onClick={() => onChange({ ...value, roles: value.roles.filter((_, i) => i !== index) })}
          >
            {t('common.remove')}
          </button>
        </div>
      ))}
      <button
        type="button"
        className="text-sm text-accent"
        disabled={value.roles.length >= 12}
        onClick={() =>
          onChange({
            ...value,
            roles: [...value.roles, { name: '', filename: '{store}-{period}-.xlsx', header: '' }],
          })
        }
      >
        {t('workflows.batchAdd')}
      </button>
    </fieldset>
  );
}
interface Status {
  ready: boolean;
  claimed: boolean;
  changed: boolean;
  items: Array<{ role: string; state: string; files: string[] }>;
}
export function MaterialBatchStatus({ id, revision }: { id: string; revision: number }) {
  const { t } = useTranslation();
  const [attempt, setAttempt] = useState(0);
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    let active = true;
    setStatus(null);
    setError('');
    invoke<Status>('material_batch_status_cmd', { id, verifyBytes: attempt > 0 })
      .then((result) => {
        if (active) setStatus(result);
      })
      .catch((reason) => {
        if (active) setError(String(reason));
      });
    return () => {
      active = false;
    };
  }, [id, revision, attempt]);
  return (
    <div className="mt-2 text-xs">
      <button className="text-accent" onClick={() => setAttempt((n) => n + 1)}>
        {t('workflows.batchInspect')}
      </button>
      {error && <p role="alert">{error}</p>}
      {status && (
        <>
          <p>
            {t(
              (status.changed
                ? 'workflows.batchChanged'
                : status.claimed
                  ? 'workflows.batchClaimed'
                  : status.ready
                    ? 'workflows.batchReady'
                    : 'workflows.batchWaiting') as TranslationKey,
            )}
          </p>
          <ul>
            {status.items.map((item) => (
              <li key={item.role}>
                {item.role} · {t(('workflows.batchState_' + item.state) as TranslationKey)}{' '}
                {item.files.join(', ')}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}
