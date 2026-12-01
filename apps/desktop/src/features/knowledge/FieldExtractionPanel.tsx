import { useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { NexaSelect } from '../../components/ui/overlay';
import { Button } from '../../components/ui/Button';
import { useTranslation, type TranslationKey } from '../../i18n';
import { listSources } from '../../lib/api';
import type { EvidenceCard } from '../../types/evidence';
import { useFilePreview } from '../preview/filePreviewContext';
import {
  anchor,
  cellKey,
  extractCell,
  heldOut,
  isException,
  normalizeValue,
  planKey,
  relevantLines,
  signature,
  type Batch,
  type BatchState,
  type Cell,
  type Decision,
  type Field,
  type InputDocument,
} from './fieldExtraction';

const input = 'w-full rounded border border-border bg-surface-0 p-1.5 text-xs';
const freshField = (): Field => ({
  id: crypto.randomUUID(),
  label: '',
  kind: 'amount',
  unit: '',
  missing: 'review',
  examples: [],
});
const newBatch = (sourceId: string): Batch => ({
  id: crypto.randomUUID(),
  sourceId,
  title: '',
  revision: 0,
  state: { documents: [], fields: [freshField()], decisions: {}, released: '', previewed: '' },
});
const readDoc = (sourceId: string, id: string) =>
  invoke<InputDocument>('read_extraction_document', { sourceId, id });
type Txt = (key: string) => string;
export function FieldExtractionPanel({
  cards,
  sourceIds,
}: {
  cards: EvidenceCard[];
  sourceIds: string[];
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [sources, setSources] = useState<Array<{ id: string; rootPath: string }>>([]);
  const [source, setSource] = useState('');
  const [load, setLoad] = useState(0);
  const [error, setError] = useState('');
  const allowed = sourceIds.join('|');
  useEffect(() => {
    if (!open) return;
    let active = true;
    function invalidate() {
      if (!active) return;
      setSource('');
      setSources([]);
      setLoad((n) => n + 1);
    }
    const listeners = [
      listen('privacy:revoked', invalidate),
      listen('knowledge:source-removed', invalidate),
    ].map((item) => item.catch(() => () => {}));
    return () => {
      active = false;
      for (const item of listeners) void item.then((stop) => stop()).catch(() => {});
    };
  }, [open]);
  useEffect(() => {
    if (!open) return;
    let active = true;
    setError('');
    listSources()
      .then((list) => {
        if (!active) return;
        const options = list.filter((s) => !allowed || allowed.split('|').includes(s.id));
        setSources(options);
        setSource((old) => (options.some((s) => s.id === old) ? old : (options[0]?.id ?? '')));
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    return () => {
      active = false;
    };
  }, [allowed, open, load]);
  return (
    <section className="rounded border border-border p-2" data-testid="field-extraction">
      <button aria-expanded={open} className="cursor-pointer text-sm" onClick={() => setOpen(!open)}>
        {t('knowledge.extractTitle')}
      </button>
      {open && (
        <div className="mt-2 space-y-2">
          <label className="block text-xs">
            {t('knowledge.extractSource')}
            <NexaSelect value={source} className={input} onChange={(e) => setSource(e.target.value)}>
              {sources.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.rootPath}
                </option>
              ))}
            </NexaSelect>
          </label>
          {error && (
            <button role="alert" onClick={() => setLoad((v) => v + 1)}>
              {error} · {t('common.retry')}
            </button>
          )}
          {source && (!allowed || allowed.split('|').includes(source)) && (
            <Editor
              key={source + ':' + load}
              source={source}
              cards={cards.filter((c) => c.sourceId === source)}
            />
          )}
        </div>
      )}
    </section>
  );
}
function Editor({ source, cards }: { source: string; cards: EvidenceCard[] }) {
  const { t } = useTranslation();
  const tr: Txt = (k) => t(('knowledge.extract' + k) as TranslationKey);
  const { openEvidence } = useFilePreview();
  const [batch, setBatch] = useState(() => newBatch(source));
  const [saved, setSaved] = useState<Batch[]>([]);
  const [docs, setDocs] = useState<InputDocument[]>([]);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [teach, setTeach] = useState('');
  const [line, setLine] = useState('');
  const [activeField, setActiveField] = useState(0);
  const [only, setOnly] = useState(true);
  const [review, setReview] = useState<{ doc: InputDocument; field: Field; cell: Cell } | null>(null);
  const [value, setValue] = useState('');
  const [refId, setRefId] = useState('');
  const field = batch.state.fields[activeField] ?? batch.state.fields[0];
  const key = planKey(batch.state);
  const released = batch.state.released === key;
  const previewed = batch.state.previewed === key;
  const sectionCards = useMemo(
    () => [...new Map(cards.filter((c) => c.evidenceRef).map((c) => [c.documentId, c])).values()],
    [cards],
  );
  const teacher = docs.find((d) => d.id === teach);
  const lines = useMemo(() => (teacher ? relevantLines(teacher) : []), [teacher]);
  const patch = (state: Partial<BatchState>) =>
    setBatch((old) => ({ ...old, state: { ...old.state, ...state } }));
  const changeField = (f: Field) =>
    patch({ fields: batch.state.fields.map((x) => (x.id === f.id ? f : x)) });
  useEffect(() => {
    let live = true;
    invoke<Batch[]>('list_extraction_batches', { sourceId: source })
      .then((rows) => {
        if (live) setSaved(rows);
      })
      .catch((e) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
    };
  }, [source, refresh]);
  async function run(fn: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      await fn();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  async function persist(next: Batch) {
    const result = await invoke<Batch>('save_extraction_batch', { batch: next });
    setBatch(result);
    setRefresh((n) => n + 1);
    return result;
  }
  async function getDocs(ids: string[]) {
    const result: InputDocument[] = [];
    for (const id of ids) {
      const current = await readDoc(source, id);
      const previous = docs.find(
        (doc) =>
          doc.id === id && doc.revision === current.revision && doc.incomplete === current.incomplete,
      );
      result.push(previous ?? current);
    }
    return result;
  }
  async function load(id: string) {
    setDocs([]);
    setReview(null);
    setActiveField(0);
    setLine('');
    setTeach('');
    const found = saved.find((b) => b.id === id);
    setBatch(found ?? newBatch(source));
    if (!found) return;
    const plan = planKey(found.state);
    if (found.state.previewed === plan) {
      const data = await getDocs(
        found.state.released === plan ? found.state.documents : heldOut(found.state),
      );
      setDocs(data);
    }
  }
  function resetChoice() {
    setReview(null);
    setLine('');
  }
  const visible = docs.filter((d) => released || (previewed && heldOut(batch.state).includes(d.id)));
  const previewIds = heldOut(batch.state);
  async function preview() {
    const all = [
      ...new Set([
        ...previewIds,
        ...batch.state.fields.flatMap((f) => f.examples.map((e) => e.document)),
      ]),
    ];
    const data = await getDocs(all);
    if (
      batch.state.fields.some((f) =>
        f.examples.some((e) => data.find((d) => d.id === e.document)?.revision !== e.revision),
      )
    )
      throw new Error(tr('StaleSample'));
    await persist({
      ...batch,
      state: {
        ...batch.state,
        previewed: key,
        released: '',
        versions: Object.fromEntries(data.map((d) => [d.id, d.revision])),
      },
    });
    setDocs(data);
    setOnly(false);
  }
  async function release() {
    const data = await getDocs(batch.state.documents);
    if (
      Object.entries(batch.state.versions ?? {}).some(
        ([id, rev]) => data.find((d) => d.id === id)?.revision !== rev,
      )
    ) {
      patch({ previewed: '', released: '' });
      throw new Error(tr('StaleSample'));
    }
    await persist({ ...batch, state: { ...batch.state, released: key } });
    setDocs(data);
    setOnly(true);
  }
  async function exportFile() {
    const data = await getDocs(batch.state.documents);
    setDocs(data);
    if (
      batch.state.fields.some((f) =>
        f.examples.some((e) => data.find((d) => d.id === e.document)?.revision !== e.revision),
      )
    ) {
      patch({ previewed: '', released: '' });
      throw new Error(tr('StaleSample'));
    }
    if (data.some((doc) => docs.find((d) => d.id === doc.id)?.revision !== doc.revision))
      throw new Error(tr('StaleSample'));
    const { workbook } = await import('./extractionWorkbook');
    const bytes = await workbook(batch, data, {
      document: t('knowledge.researchDocument'),
      field: tr('Field'),
      value: tr('Value'),
      status: tr('Status'),
      evidence: t('citation.evidence'),
      state: (s) => tr('State_' + s),
    });
    await invoke('save_evidence_report', bytes, {
      headers: {
        'x-nexa-format': 'xlsx',
        'x-nexa-extraction': JSON.stringify({
          id: batch.id,
          revision: batch.revision,
          documents: Object.fromEntries(data.map((doc) => [doc.id, doc.revision])),
        }),
      },
    });
  }
  function startReview(doc: InputDocument, f: Field, cell: Cell) {
    setReview({ doc, field: f, cell });
    setValue(cell.value);
    setRefId(cell.reference?.blockId ?? '');
  }
  async function saveDecision(blank: boolean) {
    if (!review) return;
    const { doc, field: f } = review;
    const latest = await readDoc(source, doc.id);
    if (latest.revision !== doc.revision) {
      setDocs((current) => current.map((d) => (d.id === doc.id ? latest : d)));
      setReview(null);
      throw new Error(tr('StaleSample'));
    }
    const card = latest.cards.find((c) => c.evidenceRef?.blockId === refId);
    const ref = card?.evidenceRef ?? null;
    const normalized = blank ? '' : normalizeValue(value, f, 'review');
    if (!blank && (!ref || normalized === null)) throw new Error(tr('CheckValue'));
    const decision: Decision = {
      value: normalized ?? '',
      acceptedBlank: blank,
      reference: blank ? null : ref,
      raw: blank ? '' : (card?.content.slice(0, 4000) ?? ''),
      rule: signature(f),
      revision: doc.revision,
    };
    await persist({
      ...batch,
      state: {
        ...batch.state,
        decisions: { ...batch.state.decisions, [cellKey(doc.id, f.id)]: decision },
      },
    });
    setReview(null);
  }
  const ready =
    batch.title.trim() &&
    batch.state.documents.length > 0 &&
    batch.state.fields.every((f) => f.label.trim());
  return (
    <fieldset disabled={busy} className="space-y-2 text-xs" aria-busy={busy}>
      <label className="block">
        {t('knowledge.researchSaved')}
        <NexaSelect
          className={input}
          value={batch.revision ? batch.id : ''}
          onChange={(e) => void run(() => load(e.target.value))}
        >
          <option value="">{t('knowledge.researchNew')}</option>
          {saved.map((b) => (
            <option key={b.id} value={b.id}>
              {b.title}
            </option>
          ))}
        </NexaSelect>
      </label>
      {batch.revision > 0 && (
        <button onClick={() => void run(() => load(''))} className="text-accent">
          {t('knowledge.researchNew')}
        </button>
      )}
      <label className="block">
        {t('knowledge.researchName')}
        <input
          className={input}
          maxLength={120}
          value={batch.title}
          onChange={(e) => setBatch({ ...batch, title: e.target.value })}
        />
      </label>
      <p>{tr('Pick')}</p>
      <div className="max-h-36 overflow-auto">
        {[
          ...new Map([
            ...batch.state.documents.map(
              (id) => [id, docs.find((d) => d.id === id)?.title ?? id] as const,
            ),
            ...sectionCards.map((c) => [c.documentId, c.documentTitle] as const),
          ]).entries(),
        ].map(([id, title]) => (
          <label key={id} className="block">
            <input
              type="checkbox"
              checked={batch.state.documents.includes(id)}
              disabled={
                batch.state.fields.some((f) => f.examples.some((e) => e.document === id)) ||
                (!batch.state.documents.includes(id) && batch.state.documents.length >= 64)
              }
              onChange={(e) =>
                patch({
                  documents: e.target.checked
                    ? [...batch.state.documents, id]
                    : batch.state.documents.filter((x) => x !== id),
                })
              }
            />{' '}
            {title}
          </label>
        ))}
      </div>
      <div className="flex flex-wrap gap-2">
        {batch.state.fields.map((f, i) => (
          <button
            type="button"
            key={f.id}
            aria-pressed={i === activeField}
            className={i === activeField ? 'text-accent' : 'text-text-secondary'}
            onClick={() => {
              setActiveField(i);
              resetChoice();
            }}
          >
            {f.label || tr('Field')} {i + 1}
          </button>
        ))}
        <button
          disabled={batch.state.fields.length >= 12}
          onClick={() => {
            patch({ fields: [...batch.state.fields, freshField()] });
            setActiveField(batch.state.fields.length);
            resetChoice();
          }}
        >
          + {tr('Field')}
        </button>
        <button
          disabled={batch.state.fields.length < 2}
          onClick={() => {
            patch({ fields: batch.state.fields.filter((f) => f.id !== field.id) });
            setActiveField(0);
            resetChoice();
          }}
        >
          {t('common.remove')}
        </button>
      </div>
      <label className="block">
        {tr('Field')}
        <input
          className={input}
          value={field.label}
          maxLength={100}
          onChange={(e) => changeField({ ...field, label: e.target.value })}
        />
      </label>
      <div className="grid grid-cols-2 gap-2">
        <label>
          {tr('Type')}
          <NexaSelect
            className={input}
            value={field.kind}
            onChange={(e) => changeField({ ...field, kind: e.target.value as Field['kind'] })}
          >
            {(['amount', 'date', 'boolean'] as const).map((k) => (
              <option key={k} value={k}>
                {tr(k)}
              </option>
            ))}
          </NexaSelect>
        </label>
        {field.kind === 'amount' && (
          <label>
            {tr('Unit')}
            <input
              className={input}
              value={field.unit}
              maxLength={12}
              onChange={(e) => changeField({ ...field, unit: e.target.value })}
            />
          </label>
        )}
      </div>
      <label>
        <input
          type="checkbox"
          checked={field.missing === 'blank'}
          onChange={(e) => changeField({ ...field, missing: e.target.checked ? 'blank' : 'review' })}
        />{' '}
        {tr('AllowBlank')}
      </label>
      <label className="block">
        {tr('Teach')}
        <NexaSelect
          className={input}
          value={teach}
          onChange={(e) => {
            const id = e.target.value;
            setTeach(id);
            setLine('');
            if (id)
              void run(async () => {
                const doc = await readDoc(source, id);
                setDocs((d) => [...d.filter((x) => x.id !== id), doc]);
              });
          }}
        >
          <option value="">—</option>
          {batch.state.documents.map((id) => (
            <option key={id} value={id}>
              {sectionCards.find((c) => c.documentId === id)?.documentTitle ??
                docs.find((d) => d.id === id)?.title ??
                id}
            </option>
          ))}
        </NexaSelect>
      </label>
      {teacher && (
        <>
          <label className="block">
            {tr('Line')}
            <NexaSelect className={input} value={line} onChange={(e) => setLine(e.target.value)}>
              <option value="">—</option>
              {[...new Set(lines.map((l) => l.line))].slice(0, 400).map((l) => (
                <option key={l} value={l}>
                  {l}
                </option>
              ))}
            </NexaSelect>
          </label>
          <div className="flex gap-3">
            {[true, false].map((positive) => (
              <button
                key={String(positive)}
                disabled={!line || field.examples.length >= 20}
                onClick={() =>
                  changeField({
                    ...field,
                    examples: [
                      ...field.examples.filter((e) => !(e.line === line && e.document === teacher.id)),
                      { document: teacher.id, line, revision: teacher.revision, positive },
                    ],
                  })
                }
              >
                {positive ? tr('Positive') : tr('Negative')}
              </button>
            ))}
          </div>
        </>
      )}
      {field.examples.map((e, i) => (
        <p key={i}>
          {e.positive ? '+' : '−'} {anchor(e.line)} · {e.line}{' '}
          <button
            aria-label={t('common.remove')}
            onClick={() => changeField({ ...field, examples: field.examples.filter((_, j) => j !== i) })}
          >
            ×
          </button>
        </p>
      ))}
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          disabled={!ready}
          onClick={() => void run(() => persist(batch).then(() => {}))}
        >
          {t('common.save')}
        </Button>
        <Button
          size="sm"
          disabled={
            !ready ||
            !previewIds.length ||
            !batch.state.fields.every((f) => f.examples.some((e) => e.positive))
          }
          onClick={() => void run(preview)}
        >
          {tr('Preview')}
        </Button>
        <Button size="sm" disabled={!previewed} onClick={() => void run(release)}>
          {tr('Run')}
        </Button>
      </div>
      {!previewIds.length && <p>{tr('NeedHoldout')}</p>}
      {previewed && (
        <p role="status">
          {released ? tr('Run') : tr('Preview')} · {visible.length}/{batch.state.documents.length}
        </p>
      )}
      {visible.length > 0 && (
        <>
          <label>
            <input type="checkbox" checked={only} onChange={(e) => setOnly(e.target.checked)} />{' '}
            {tr('Only')}
          </label>
          <div className="max-h-80 overflow-auto">
            <table className="w-full text-left">
              <thead>
                <tr>
                  <th>{t('knowledge.researchDocument')}</th>
                  <th>{tr('Field')}</th>
                  <th>{tr('Value')}</th>
                  <th>{tr('Status')}</th>
                </tr>
              </thead>
              <tbody>
                {visible.flatMap((doc) =>
                  batch.state.fields.map((f) => {
                    const cell = extractCell(doc, f, batch.state.decisions[cellKey(doc.id, f.id)]);
                    if (only && !isException(cell)) return null;
                    return (
                      <tr key={cellKey(doc.id, f.id)} className="border-t border-border">
                        <td>{doc.title}</td>
                        <td>{f.label}</td>
                        <td>
                          {cell.value || '—'}{' '}
                          {cell.reference && (
                            <button
                              className="text-accent"
                              onClick={() => openEvidence?.(cell.reference!)}
                            >
                              {t('citation.evidence')}
                            </button>
                          )}
                        </td>
                        <td>
                          <button className="text-accent" onClick={() => startReview(doc, f, cell)}>
                            {tr('State_' + cell.state)}
                          </button>
                        </td>
                      </tr>
                    );
                  }),
                )}
              </tbody>
            </table>
          </div>
        </>
      )}
      {review && (
        <div className="space-y-2 rounded border border-border p-2">
          <strong>
            {review.doc.title} · {review.field.label}
          </strong>
          <label className="block">
            {t('citation.evidence')}
            <NexaSelect className={input} value={refId} onChange={(e) => setRefId(e.target.value)}>
              <option value="">—</option>
              {review.doc.cards
                .filter((c) => c.evidenceRef)
                .map((c) => (
                  <option key={c.chunkId} value={c.evidenceRef!.blockId}>
                    {c.content.slice(0, 240)}
                  </option>
                ))}
            </NexaSelect>
          </label>
          <button
            disabled={!refId}
            onClick={() => {
              const ref = review.doc.cards.find((c) => c.evidenceRef?.blockId === refId)?.evidenceRef;
              if (ref) openEvidence?.(ref);
            }}
          >
            {t('citation.evidence')}
          </button>
          <label className="block">
            {tr('Value')}
            {review.field.kind === 'amount' && review.field.unit.trim() && ` (${review.field.unit.trim()})`}
            <input
              className={input}
              maxLength={400}
              value={value}
              onChange={(e) => setValue(e.target.value)}
            />
          </label>
          <div className="flex gap-3">
            <button onClick={() => void run(() => saveDecision(false))}>{t('common.save')}</button>
            <button onClick={() => void run(() => saveDecision(true))}>{tr('AllowBlank')}</button>
            <button onClick={() => setReview(null)}>{t('common.cancel')}</button>
          </div>
        </div>
      )}
      {released && (
        <Button
          size="sm"
          disabled={docs.length !== batch.state.documents.length}
          onClick={() => void run(exportFile)}
        >
          {tr('Export')}
        </Button>
      )}
      {error && (
        <p role="alert" className="text-danger">
          {error}
        </p>
      )}
      {busy && <p role="status">{t('common.loading')}</p>}
    </fieldset>
  );
}
