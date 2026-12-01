import { NexaSelect } from '../../components/ui/overlay/NexaSelect';
import { OverlayProvider } from '../../components/ui/overlay/OverlayProvider';
import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation } from '../../i18n';
import type { FieldAnswer, FieldPacket, FieldSummary } from './FieldWorkbook';

type LocalOrder = {
  id: string;
  host: string;
  packet: FieldPacket;
  answers: Record<string, FieldAnswer>;
  received: string[];
};
let database: Promise<IDBDatabase> | undefined;
function openOrders() {
  if (!database)
    database = new Promise((resolve, reject) => {
      const req = indexedDB.open('nexa-field-orders', 1);
      req.onupgradeneeded = () =>
        req.result.createObjectStore('orders', { keyPath: 'id' });
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => {
        database = undefined;
        reject(req.error);
      };
    });
  return database;
}
async function local<T>(
  mode: IDBTransactionMode,
  operation: (store: IDBObjectStore) => IDBRequest<T>,
) {
  const db = await openOrders();
  return new Promise<T>((resolve, reject) => {
    const tx = db.transaction('orders', mode),
      request = operation(tx.objectStore('orders'));
    tx.oncomplete = () => resolve(request.result);
    tx.onerror = tx.onabort = () => reject(tx.error || request.error);
  });
}
async function photograph(file: File) {
  if (file.size > 16 * 1024 * 1024) throw new Error('Photo exceeds 16 MiB.');
  const img = await createImageBitmap(file);
  try {
    const scale = Math.min(1, 1000 / Math.max(img.width, img.height));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(img.width * scale));
    canvas.height = Math.max(1, Math.round(img.height * scale));
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('Photo unavailable.');
    ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
    for (const quality of [0.75, 0.55, 0.35, 0.2]) {
      const data = canvas.toDataURL('image/jpeg', quality);
      if (data.length < 255 * 1024) return data;
    }
    throw new Error('Choose a smaller photo.');
  } finally {
    img.close();
  }
}
function exchange<T>(hostId: string, request: Record<string, unknown>) {
  return invoke<T>('mobile_remote', {
    hostId,
    action: 'rpc',
    method: 'workspace.exchange',
    params: { request },
  });
}

export function PhoneFieldOrders({ host }: { host: string }) {
  const { t } = useTranslation();
  const [saved, setSaved] = useState<LocalOrder[]>([]),
    [offers, setOffers] = useState<FieldSummary[]>([]);
  const [active, setActive] = useState(''),
    [key, setKey] = useState('');
  const [error, setError] = useState(''),
    [busy, setBusy] = useState(false),
    [message, setMessage] = useState('');
  const [value, setValue] = useState(''),
    [photo, setPhoto] = useState<string | null>(null);
  const [unresolved, setUnresolved] = useState(false);
  const lock = useRef(false);
  const current = saved.find((j) => j.id === active);
  const reload = async () => {
    const jobs = await local(
      'readonly',
      (s) => s.getAll() as IDBRequest<LocalOrder[]>,
    );
    setSaved(jobs);
    return jobs;
  };
  useEffect(() => {
    void reload().catch((e) => setError(String(e)));
  }, []);
  useEffect(() => {
    setActive('');
    setOffers([]);
    setError('');
    setMessage('');
  }, [host]);
  useEffect(() => {
    const answer = current?.answers[JSON.stringify(key)];
    setValue(answer?.value || '');
    setPhoto(answer?.photo || null);
    setUnresolved(!!answer?.unresolved);
  }, [current, key]);
  async function act(f: () => Promise<void>) {
    if (lock.current) return;
    lock.current = true;
    setBusy(true);
    setError('');
    setMessage('');
    try {
      await f();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      lock.current = false;
    }
  }
  async function saveOrder(job: LocalOrder) {
    await local('readwrite', (s) => s.put(job));
    setSaved((old) => [job, ...old.filter((j) => j.id !== job.id)]);
  }
  function select(job: LocalOrder) {
    setActive(job.id);
    setKey(
      job.packet.keys.find((k) => !job.received.includes(k)) ||
        job.packet.keys[0],
    );
  }
  const isReceived = !!current?.received.includes(key);
  const unsaved =
    !!current &&
    (value !== (current.answers[JSON.stringify(key)]?.value || '') ||
      photo !== (current.answers[JSON.stringify(key)]?.photo || null) ||
      unresolved !== !!current.answers[JSON.stringify(key)]?.unresolved);
  return (
    <details className="my-3 rounded-md border border-border p-2">
      <OverlayProvider local>
        <summary>{t('fieldDesk.orders')}</summary>
        <fieldset disabled={busy} className="grid gap-2 py-2">
          {host && (
            <button
              type="button"
              onClick={() =>
                void act(async () => {
                  const list = await exchange<FieldSummary[]>(host, {
                    action: 'fieldOrders',
                  });
                  setOffers(list);
                  if (!list.length) setMessage(t('fieldDesk.waiting'));
                })
              }
            >
              {t('fieldDesk.fetch')}
            </button>
          )}
          {offers
            .filter((o) => !saved.some((j) => j.id === host + '/' + o.id))
            .map((o) => (
              <button
                key={o.id}
                onClick={() =>
                  void act(async () => {
                    const packet = await exchange<FieldPacket>(host, {
                      action: 'fieldPacket',
                      id: o.id,
                    });
                    const job = {
                      id: host + '/' + o.id,
                      host,
                      packet,
                      answers: {},
                      received: [],
                    };
                    await saveOrder(job);
                    select(job);
                  })
                }
              >
                {t('fieldDesk.offline')} · {o.title} · {o.fieldColumn} (
                {o.count})
              </button>
            ))}
          {saved
            .filter((j) => !host || j.host === host)
            .map((j) => (
              <button key={j.id} disabled={unsaved} onClick={() => select(j)}>
                {j.packet.title} · {j.packet.fieldColumn} ({j.received.length}/
                {j.packet.keys.length})
              </button>
            ))}
          {current && (
            <>
              <label>
                {current.packet.sheet} · {current.packet.keyColumn}
                <NexaSelect
                  disabled={unsaved}
                  value={key}
                  onChange={(e) => setKey(e.target.value)}
                >
                  {current.packet.keys.map((k) => (
                    <option key={k} value={k}>
                      {current.received.includes(k) ? '✓ ' : ''}
                      {k}
                    </option>
                  ))}
                </NexaSelect>
              </label>
              <label>
                {unresolved
                  ? t('fieldDesk.reason')
                  : current.packet.fieldColumn}
                <textarea
                  disabled={isReceived}
                  value={value}
                  maxLength={2048}
                  onChange={(e) => setValue(e.target.value)}
                />
              </label>
              <label>
                <input
                  type="checkbox"
                  disabled={isReceived}
                  checked={unresolved}
                  onChange={(e) => setUnresolved(e.target.checked)}
                />
                {t('fieldDesk.unresolved')}
              </label>
              {!isReceived && (
                <label>
                  {t(
                    current.packet.requirePhoto
                      ? 'fieldDesk.photoRequired'
                      : 'fieldDesk.photo',
                  )}
                  <input
                    type="file"
                    accept="image/*"
                    capture="environment"
                    onChange={(e) => {
                      const f = e.target.files?.[0];
                      if (f)
                        void act(async () => setPhoto(await photograph(f)));
                      e.target.value = '';
                    }}
                  />
                </label>
              )}
              {photo && <img src={photo} alt={key} className="max-h-36" />}
              <button
                disabled={
                  isReceived ||
                  !value.trim() ||
                  !unsaved ||
                  (current.packet.requirePhoto && !unresolved && !photo)
                }
                onClick={() =>
                  void act(async () => {
                    await saveOrder({
                      ...current,
                      answers: {
                        ...current.answers,
                        [JSON.stringify(key)]: {
                          key,
                          value,
                          photo,
                          unresolved,
                        },
                      },
                    });
                    setMessage(t('fieldDesk.offlineSaved'));
                  })
                }
              >
                {t('common.save')}
              </button>
              {unsaved && (
                <button
                  onClick={() => {
                    const a = current.answers[JSON.stringify(key)];
                    setValue(a?.value || '');
                    setPhoto(a?.photo || null);
                    setUnresolved(!!a?.unresolved);
                  }}
                >
                  {t('common.cancel')}
                </button>
              )}
              <button
                disabled={
                  unsaved ||
                  !Object.values(current.answers).some(
                    (a) => !current.received.includes(a.key),
                  )
                }
                onClick={() =>
                  void act(async () => {
                    let latest = current;
                    for (const a of Object.values(current.answers).filter(
                      (a) => !current.received.includes(a.key),
                    )) {
                      const reply = await exchange<{ status: string }>(
                        current.host,
                        {
                          action: 'fieldAnswer',
                          id: current.packet.id,
                          answer: a,
                        },
                      );
                      if (reply.status === 'conflict')
                        throw new Error(
                          t('fieldDesk.responseConflict') + ' ' + a.key,
                        );
                      if (!['received', 'duplicate'].includes(reply.status))
                        throw new Error(t('fieldDesk.responseConflict'));
                      latest = {
                        ...latest,
                        received: [...latest.received, a.key],
                      };
                      await saveOrder(latest);
                    }
                    setMessage(t('fieldDesk.sent'));
                  })
                }
              >
                {t('fieldDesk.sync')}
              </button>
            </>
          )}
        </fieldset>
        {error && <p role="alert">{error}</p>}
        {message && <p role="status">{message}</p>}
      </OverlayProvider>
    </details>
  );
}
