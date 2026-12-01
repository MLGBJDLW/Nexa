import { NexaSelect } from '../../components/ui/overlay/NexaSelect';
import { OverlayProvider } from '../../components/ui/overlay/OverlayProvider';
import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ClipboardList } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { useRemoteDesktopStatus } from './remoteDesktopStatus';

export type FieldSummary = {
  id: string;
  title: string;
  sheet: string;
  keyColumn: string;
  fieldColumn: string;
  count: number;
};
export type FieldPacket = Omit<FieldSummary, 'count'> & {
  keys: string[];
  requirePhoto?: boolean;
};
export type FieldAnswer = {
  key: string;
  value: string;
  photo: string | null;
  unresolved?: boolean;
};
type Review = {
  workbookHash: string;
  answers: {
    key: string;
    value: string;
    hasPhoto: boolean;
    unresolved?: boolean;
  }[];
  rows: {
    key: string;
    current: string | null;
    status: 'ready' | 'duplicate' | 'conflict';
  }[];
};
type Schema = { sheet: string; sheets: string[]; columns: string[] };

export function FieldWorkbook({ path }: { path: string }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        className="inline-flex h-8 items-center gap-1 rounded-md px-2 text-xs hover:bg-surface-2"
        onClick={() => setOpen(true)}
        title={t('fieldDesk.orders')}
      >
        <ClipboardList size={15} />
        {t('fieldDesk.orders')}
      </button>
      {open && (
        <FieldWorkbookDialog
          key={path}
          path={path}
          close={() => setOpen(false)}
        />
      )}
    </>
  );
}

function FieldWorkbookDialog({
  path,
  close,
}: {
  path: string;
  close: () => void;
}) {
  const { t } = useTranslation();
  const { status } = useRemoteDesktopStatus();
  const devices =
    status?.devices.filter((device) =>
      device.capabilities?.includes('portable-workspace-v1'),
    ) || [];
  const [device, setDevice] = useState('');
  const [requirePhoto, setRequirePhoto] = useState(false);
  const [schema, setSchema] = useState<Schema>();
  const [key, setKey] = useState(''),
    [field, setField] = useState('');
  const [gaps, setGaps] = useState<string[] | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [orders, setOrders] = useState<FieldSummary[]>([]);
  const [order, setOrder] = useState('');
  const [review, setReview] = useState<Review>();
  const [approved, setApproved] = useState<string[]>([]);
  const [image, setImage] = useState<{
    order: string;
    key: string;
    url: string;
  } | null>(null);
  const [error, setError] = useState(''),
    [message, setMessage] = useState(''),
    [busy, setBusy] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const lock = useRef(false);
  const offerId = useRef('');
  function call<T>(request: Record<string, unknown>) {
    return invoke<T>('field_workbook_cmd', { path, request });
  }
  async function act(f: () => Promise<void>) {
    if (lock.current) return;
    lock.current = true;
    setBusy(true);
    setError('');
    setMessage('');
    try {
      await f();
    } catch (e) {
      if (String(e).includes('FIELD_WORKBOOK_CHANGED')) {
        setReview(undefined);
        setApproved([]);
        setError(t('fieldDesk.reviewChangedWorkbook'));
      } else {
        setError(String(e));
      }
    } finally {
      lock.current = false;
      setBusy(false);
    }
  }
  async function schemaFor(sheet?: string) {
    const data = await call<Schema>({ action: 'inspect', sheet });
    setSchema(data);
    setKey(data.columns[0] || '');
    setField(data.columns[1] || '');
    setGaps(null);
  }
  async function refresh() {
    const list = await call<FieldSummary[]>({ action: 'list' });
    setOrders(list);
    return list;
  }
  useEffect(() => {
    dialog.current?.showModal();
    void act(async () => {
      const list = await refresh();
      setOrder(list[0]?.id || '');
      await schemaFor();
    });
  }, []);
  const target = devices.find((d) => d.id === device)?.id || devices[0]?.id;
  return (
    <dialog
      ref={dialog}
      onCancel={close}
      className="m-auto max-h-[85vh] w-[min(40rem,90vw)] overflow-auto rounded-xl border border-border bg-surface-1 p-5 text-text-primary shadow-xl backdrop:bg-black/50"
    >
      <OverlayProvider local>
        <div className="mb-4 flex items-center justify-between">
          <h2>{t('fieldDesk.orders')}</h2>
          <button onClick={close}>{t('common.close')}</button>
        </div>
        <fieldset
          disabled={busy}
          className="grid gap-3 text-sm [&_select]:rounded [&_select]:border [&_select]:border-border [&_select]:bg-surface-2 [&_select]:p-1 [&_button]:rounded [&_button]:border [&_button]:border-border [&_button]:p-2"
        >
          {schema && (
            <>
              <label>
                {t('preview.sheets')}{' '}
                <NexaSelect
                  value={schema.sheet}
                  aria-label={t('preview.sheets')}
                  onChange={(e) => void act(() => schemaFor(e.target.value))}
                >
                  {schema.sheets.map((s) => (
                    <option key={s}>{s}</option>
                  ))}
                </NexaSelect>
              </label>
              {(
                [
                  ['key', key, setKey],
                  ['field', field, setField],
                ] as const
              ).map(([kind, value, set]) => (
                <label key={kind}>
                  {t(kind === 'key' ? 'fieldDesk.key' : 'fieldDesk.field')}{' '}
                  <NexaSelect
                    value={value}
                    aria-label={t(
                      kind === 'key' ? 'fieldDesk.key' : 'fieldDesk.field',
                    )}
                    onChange={(e) => {
                      set(e.target.value);
                      setGaps(null);
                    }}
                  >
                    {schema.columns.map((s) => (
                      <option key={s}>{s}</option>
                    ))}
                  </NexaSelect>
                </label>
              ))}
              <button
                disabled={!key || !field || key === field}
                onClick={() =>
                  void act(async () => {
                    const result = await call<{ keys: string[] }>({
                      action: 'gaps',
                      sheet: schema.sheet,
                      keyColumn: key,
                      fieldColumn: field,
                    });
                    setGaps(result.keys);
                    offerId.current = crypto.randomUUID();
                    setSelected(result.keys);
                  })
                }
              >
                {t('fieldDesk.find')}
              </button>
              {gaps && (
                <>
                  <div className="max-h-40 overflow-y-auto">
                    {gaps.length === 0 && t('fieldDesk.noGaps')}
                    {gaps.map((k) => (
                      <label key={k} className="flex gap-2">
                        <input
                          type="checkbox"
                          checked={selected.includes(k)}
                          onChange={(e) =>
                            setSelected((old) =>
                              e.target.checked
                                ? [...old, k]
                                : old.filter((x) => x !== k),
                            )
                          }
                        />
                        {k}
                      </label>
                    ))}
                  </div>
                  <label>
                    {t('remote.devices')}{' '}
                    <NexaSelect
                      value={target || ''}
                      onChange={(e) => setDevice(e.target.value)}
                    >
                      {!target && <option>{t('fieldDesk.pair')}</option>}
                      {devices.map((d) => (
                        <option key={d.id} value={d.id}>
                          {d.name}
                        </option>
                      ))}
                    </NexaSelect>
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={requirePhoto}
                      onChange={(e) => setRequirePhoto(e.target.checked)}
                    />{' '}
                    {t('fieldDesk.photoRequired')}
                  </label>
                  <button
                    disabled={!selected.length || !target}
                    onClick={() =>
                      void act(async () => {
                        const id = await call<string>({
                          action: 'send',
                          id: offerId.current,
                          sheet: schema.sheet,
                          keyColumn: key,
                          fieldColumn: field,
                          deviceId: target,
                          requirePhoto,
                          keys: selected,
                        });
                        await refresh();
                        setOrder(id);
                        setReview(undefined);
                        setGaps(null);
                        setMessage(t('fieldDesk.sent'));
                      })
                    }
                  >
                    {t('remote.toPhone')} ({selected.length})
                  </button>
                </>
              )}
            </>
          )}
          {orders.length > 0 && (
            <>
              <hr />
              <label>
                {t('fieldDesk.returns')}{' '}
                <NexaSelect
                  value={order}
                  onChange={(e) => {
                    setOrder(e.target.value);
                    setReview(undefined);
                    setApproved([]);
                  }}
                >
                  {orders.map((o) => (
                    <option value={o.id} key={o.id}>
                      {o.sheet} · {o.fieldColumn} ({o.count}) ·{' '}
                      {o.id.slice(0, 8)}
                    </option>
                  ))}
                </NexaSelect>
              </label>
              <button
                disabled={!order}
                onClick={() =>
                  void act(async () => {
                    setReview(
                      await call<Review>({ action: 'review', id: order }),
                    );
                    setApproved([]);
                  })
                }
              >
                {t('fieldDesk.review')}
              </button>
              {review && (
                <>
                  {review.rows.length === 0 && <p>{t('fieldDesk.waiting')}</p>}
                  {review.rows.map((row, i) => {
                    const answer = review.answers[i];
                    return (
                      <div
                        key={row.key}
                        className="border-b border-border pb-2"
                      >
                        <label className="flex items-start gap-2">
                          <input
                            type="checkbox"
                            checked={approved.includes(row.key)}
                            disabled={
                              row.status !== 'ready' || answer.unresolved
                            }
                            onChange={(e) =>
                              setApproved((old) =>
                                e.target.checked
                                  ? [...old, row.key]
                                  : old.filter((x) => x !== row.key),
                              )
                            }
                          />
                          <span>
                            {row.key} · {answer.value} ·{' '}
                            {t(
                              answer.unresolved
                                ? 'fieldDesk.unresolved'
                                : `fieldDesk.${row.status}`,
                            )}
                            {row.current && <> · {row.current}</>}
                          </span>
                        </label>
                        {answer.hasPhoto && (
                          <button
                            onClick={() =>
                              void act(async () => {
                                const url = await call<string | null>({
                                  action: 'photo',
                                  id: order,
                                  key: row.key,
                                });
                                if (url) setImage({ order, key: row.key, url });
                              })
                            }
                          >
                            {t('live.camera')}
                          </button>
                        )}
                        {image?.order === order && image.key === row.key && (
                          <img
                            src={image.url}
                            alt={row.key}
                            className="mt-1 max-h-40 max-w-full"
                          />
                        )}
                      </div>
                    );
                  })}
                  <button
                    disabled={!approved.length}
                    onClick={() =>
                      void act(async () => {
                        const draft = await call<string | null>({
                          action: 'export',
                          id: order,
                          keys: approved,
                          workbookHash: review.workbookHash,
                        });
                        if (draft) setMessage(draft);
                      })
                    }
                  >
                    {t('fieldDesk.export')} ({approved.length})
                  </button>
                </>
              )}
            </>
          )}
        </fieldset>
        {error && (
          <p role="alert" className="mt-3 text-error">
            {error}
          </p>
        )}
        {message && (
          <p role="status" className="mt-3 break-all">
            {message}
          </p>
        )}
      </OverlayProvider>
    </dialog>
  );
}
