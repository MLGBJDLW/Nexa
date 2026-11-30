import { useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation } from '../../i18n';
import { NativeError, nativeErrorDetail } from './nativeError';

type Source = 'local' | 'incoming' | 'outgoing';
type Account = { id: string; kind: 'web' | 'dictation' | 'readAloud'; name: string; endpoint: string };
type Review = Record<Source, Account[]>;
const headings = {
  local: 'serviceAccounts.local',
  incoming: 'serviceAccounts.incoming',
  outgoing: 'serviceAccounts.outgoing',
} as const;
const kinds = {
  web: 'serviceAccounts.web',
  dictation: 'serviceAccounts.dictation',
  readAloud: 'serviceAccounts.readAloud',
} as const;

export function ServiceAccountSharing({ peer, phone = false }: { peer: string; phone?: boolean }) {
  const { t } = useTranslation();
  const [review, setReview] = useState<Review | null>(null);
  const [checked, setChecked] = useState<string[]>([]);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  async function run(action: 'list' | 'offer' | 'accept' | 'dismiss', ids: string[] = []) {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError('');
    try {
      const updated = await invoke<Review>(
        phone ? 'mobile_service_accounts' : 'remote_service_accounts_cmd',
        phone ? { hostId: peer, action, ids } : { deviceId: peer, action, ids },
      );
      setReview(updated);
      setChecked([]);
    } catch (cause) {
      setError(nativeErrorDetail(cause));
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }
  return (
    <details
      className="w-full min-w-0 py-2 text-sm"
      onToggle={(event) => {
        if (event.currentTarget.open) void run('list');
      }}
    >
      <summary className="cursor-pointer font-medium">{t('serviceAccounts.title')}</summary>
      <p className="my-2 text-xs text-text-secondary">{t('serviceAccounts.consent')}</p>
      <button
        type="button"
        className="rounded border px-3 py-1"
        disabled={busy}
        onClick={() => void run('list')}
      >
        {t('companion.refresh')}
      </button>
      {error && (
        <div role="alert">
          <NativeError detail={error} />
        </div>
      )}
      {review &&
        (['local', 'incoming', 'outgoing'] as const).map((source) => {
          const rows = review[source];
          const selected = rows.filter((row) => checked.includes(row.id)).map((row) => row.id);
          return (
            <fieldset key={source} disabled={busy} className="my-3 min-w-0">
              <legend className="font-medium">{t(headings[source])}</legend>
              {rows.length === 0 && (
                <p className="text-xs text-text-secondary">{t('serviceAccounts.empty')}</p>
              )}
              {rows.map((row) => (
                <label key={row.id} className="flex min-h-10 items-center gap-2">
                  <input
                    type="checkbox"
                    checked={checked.includes(row.id)}
                    onChange={(e) => {
                      const selected=e.currentTarget.checked;
                      setChecked((current) =>
                        selected ? [...current, row.id] : current.filter((id) => id !== row.id),
                      );
                    }}
                  />
                  <span className="min-w-0 break-all">
                    {t(kinds[row.kind])} · {row.name}
                    <small className="block text-text-secondary">{row.endpoint}</small>
                  </span>
                </label>
              ))}
              {!!rows.length && (
                <div className="flex flex-wrap gap-2">
                  {source === 'local' && (
                    <button
                      type="button"
                      className="rounded border px-3 py-1"
                      disabled={!selected.length}
                      onClick={() => void run('offer', selected)}
                    >
                      {t('serviceAccounts.send')}
                    </button>
                  )}
                  {source === 'incoming' && (
                    <button
                      type="button"
                      className="rounded border px-3 py-1"
                      disabled={!selected.length}
                      onClick={() => void run('accept', selected)}
                    >
                      {t('serviceAccounts.accept')}
                    </button>
                  )}
                  {source !== 'local' && (
                    <button
                      type="button"
                      className="rounded border px-3 py-1"
                      disabled={!selected.length}
                      onClick={() => void run('dismiss', selected)}
                    >
                      {t('common.remove')}
                    </button>
                  )}
                </div>
              )}
            </fieldset>
          );
        })}
    </details>
  );
}
