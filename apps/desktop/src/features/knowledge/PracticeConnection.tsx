import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useTranslation } from '../../i18n';
import { NexaSelect } from '../../components/ui/overlay';

interface Connection {
  id: string;
  name: string;
  model: string;
}
export function PracticeConnection({
  value,
  onChange,
  disabled,
}: {
  value: string;
  onChange: (id: string) => void;
  disabled: boolean;
}) {
  const { t } = useTranslation();
  const [routes, setRoutes] = useState<Connection[] | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    let active = true;
    void invoke<Connection[]>('list_practice_connections_cmd')
      .then((v) => {
        if (active) setRoutes(v);
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    return () => {
      active = false;
    };
  }, []);
  return (
    <label className="block text-xs">
      {t('practice.route')}
      <NexaSelect
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(e.target.value)}
        className="mt-1 w-full rounded-md border border-border bg-surface-0 p-2"
      >
        <option value="">{t('practice.chooseRoute')}</option>
        {routes?.map((r) => (
          <option value={r.id} key={r.id}>
            {r.name} · {r.model}
          </option>
        ))}
      </NexaSelect>
      {routes?.length === 0 && <span role="status">{t('practice.noRoute')}</span>}
      {error && <span role="alert">{error}</span>}
    </label>
  );
}

// Remount the ephemeral views after a privacy change, discarding both displayed
// text and any pending response owned by the previous mount.
export function usePracticeRevision() {
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    let mounted = true;
    const stop = listen('privacy:revoked', () => {
      if (mounted) setRevision((v) => v + 1);
    }).catch(() => undefined);
    return () => {
      mounted = false;
      void stop.then((fn) => fn?.()).catch(() => {});
    };
  }, []);
  return revision;
}
