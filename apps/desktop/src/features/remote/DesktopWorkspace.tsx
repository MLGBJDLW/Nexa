import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useTranslation } from '../../i18n';
import { remoteButton, remoteField } from './remoteUi';
import { listCollections } from '../../lib/evidenceCollections';
import { useRemoteDesktopStatus } from './remoteDesktopStatus';

type Device = { id: string; name: string; capabilities?: string[] };
type Asset = {
  id: string;
  sender: string;
  name: string;
  kind: string;
  warnings: string[];
  preview: string;
};
export function SendPack({ kind, id }: { kind: string; id: string }) {
  const { t } = useTranslation();
  const { status } = useRemoteDesktopStatus();
  const devices =
    status?.devices.filter((d) =>
      d.capabilities?.includes('portable-workspace-v1'),
    ) || [];
  const [device, setDevice] = useState('');
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState('');
  const target = devices.find((d) => d.id === device)?.id || devices[0]?.id;
  if (!target || !id) return null;
  return (
    <div className="flex flex-wrap items-center gap-2">
      <select
        className={remoteField}
        aria-label={t('remote.devices')}
        value={target}
        onChange={(e) => setDevice(e.target.value)}
      >
        {devices.map((d) => (
          <option key={d.id} value={d.id}>
            {d.name}
          </option>
        ))}
      </select>
      <button
        className={remoteButton}
        disabled={busy}
        onClick={async () => {
          setBusy(true);
          setFeedback('');
          try {
            await invoke('workspace_send_pack', { kind, id, deviceId: target });
            setFeedback(t('remote.workspaceSaved'));
          } catch (e) {
            setFeedback(String(e));
          } finally {
            setBusy(false);
          }
        }}
      >
        {t('remote.toPhone')}
      </button>
      {feedback && <span role="status">{feedback}</span>}
    </div>
  );
}

export function DesktopWorkspace({ devices }: { devices: Device[] }) {
  const { t } = useTranslation();
  const [pending, setPending] = useState<Asset[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [packs, setPacks] = useState<
    { kind: string; id: string; name: string }[]
  >([]);
  const [selected, setSelected] = useState('');
  useEffect(() => {
    let active = true;
    const refresh = () =>
      invoke<Asset[]>('workspace_asset_inbox')
        .then((rows) => {
          if (active && Array.isArray(rows)) setPending(rows);
        })
        .catch((e) => {
          if (active) setError(String(e));
        });
    void refresh();
    window.addEventListener('focus', refresh);
    const subscription = listen('workspace:assets', refresh);
    Promise.all([
      listCollections(),
      invoke<{ id: string; name: string; archived: boolean }[]>(
        'list_projects_cmd',
      ),
    ])
      .then(([cols, projects]) => {
        if (active)
          setPacks([
            ...cols.map((c) => ({
              kind: 'collection',
              id: c.id,
              name: c.title,
            })),
            ...projects
              .filter((p) => !p.archived)
              .map((p) => ({ kind: 'project', id: p.id, name: p.name })),
          ]);
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    return () => {
      active = false;
      window.removeEventListener('focus', refresh);
      void subscription.then((stop) => stop()).catch(() => {});
    };
  }, []);
  const chosen =
    packs.find((p) => p.kind + '/' + p.id === selected) || packs[0];
  if (
    !pending.length &&
    !devices.some((d) => d.capabilities?.includes('portable-workspace-v1'))
  )
    return null;
  async function decide(id: string, accept: boolean) {
    setBusy(true);
    setError('');
    try {
      setPending(await invoke('workspace_asset_inbox', { id, accept }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="space-y-3 border-t border-border pt-6">
      <h2>{t('remote.workingSets')}</h2>
      {error && <p role="alert">{error}</p>}
      {chosen && (
        <>
          <select
            className={remoteField}
            aria-label={t('remote.offlineEvidence')}
            value={chosen.kind + '/' + chosen.id}
            onChange={(e) => setSelected(e.target.value)}
          >
            {packs.map((p) => (
              <option key={p.kind + '/' + p.id} value={p.kind + '/' + p.id}>
                {p.name}
              </option>
            ))}
          </select>
          <SendPack kind={chosen.kind} id={chosen.id} />
        </>
      )}
      {!!pending.length && <h3>{t('remote.receivedAssets')}</h3>}
      {pending.map((item) => (
        <details key={item.id} className="rounded-lg border border-border p-3">
          <summary>
            {item.name} ·{' '}
            {devices.find((d) => d.id === item.sender)?.name || item.sender}
          </summary>
          <pre className="max-h-64 overflow-auto whitespace-pre-wrap">
            {item.preview}
          </pre>
          {item.warnings.map((w, i) => (
            <p key={i}>{w}</p>
          ))}
          <div className="flex gap-2">
            <button
              className={remoteButton}
              disabled={busy}
              onClick={() => void decide(item.id, true)}
            >
              {t('common.save')}
            </button>
            <button
              className={remoteButton}
              disabled={busy}
              onClick={() => void decide(item.id, false)}
            >
              {t('common.delete')}
            </button>
          </div>
        </details>
      ))}
    </section>
  );
}
