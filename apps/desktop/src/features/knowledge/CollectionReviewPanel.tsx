import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from '../../components/ui/Button';
import { useTranslation } from '../../i18n';
import type { EvidenceCollection } from '../../lib/evidenceCollections';
import { useFilePreview } from '../preview/filePreviewContext';
import {
  sharedIdentifiers,
  type ClaimPassage,
  type CollectionClaim,
  type CollectionReview,
  type ReportInspection,
} from './collectionReview';

const field = 'w-full rounded border border-border bg-surface-1 px-2 py-1';
type SaveOrigin = (claim: CollectionClaim, position: number, origin: number | null, reason: string) => void;

function OriginRow({
  claim,
  position,
  save,
  busy,
}: {
  claim: CollectionClaim;
  position: number;
  save: SaveOrigin;
  busy: boolean;
}) {
  const { t } = useTranslation();
  const { openEvidence } = useFilePreview();
  const p = claim.passages[position];
  const [selection, setSelection] = useState(p.origin?.toString() ?? '');
  const [reason, setReason] = useState(p.reason ?? '');
  const suggestions = claim.passages.flatMap((other, i) =>
    i === position
      ? []
      : sharedIdentifiers(p.quote, [other.quote]).map((identifier) => `[${i + 1}] ${identifier}`),
  );
  return (
    <div className="space-y-2 rounded border border-border p-3">
      <button type="button" className="text-accent" onClick={() => openEvidence?.(p.reference)}>
        [{position + 1}] {p.title}
      </button>
      <blockquote className="max-h-32 overflow-auto whitespace-pre-wrap text-sm">{p.quote}</blockquote>
      {suggestions.length > 0 && (
        <p className="text-sm">
          {t('evidence.sharedId')} {suggestions.join(', ')}
        </p>
      )}
      <label className="block text-sm">
        {t('evidence.observationOrigin')}
        <select
          className={field}
          value={selection}
          onChange={(e) => {
            setSelection(e.target.value);
            setReason('');
          }}
        >
          <option value="">{t('evidence.originUnknown')}</option>
          <option value={position}>{t('evidence.firstHand')}</option>
          {claim.passages.map(
            (other, i) =>
              i !== position &&
              other.origin === i && (
                <option key={i} value={i}>
                  {t('evidence.derivedFrom')} [{i + 1}] {other.title}
                </option>
              ),
          )}
        </select>
      </label>
      {selection !== '' && (
        <label className="block text-sm">
          {t('evidence.originQuote')}
          <input className={field} value={reason} onChange={(e) => setReason(e.target.value)} />
        </label>
      )}
      <Button
        size="sm"
        disabled={
          busy ||
          (selection !== '' && !p.quote.includes(reason.trim())) ||
          (selection !== '' && !reason.trim()) ||
          (selection === (p.origin?.toString() ?? '') && reason === (p.reason ?? ''))
        }
        onClick={() => save(claim, position, selection === '' ? null : Number(selection), reason)}
      >
        {t('common.save')}
      </Button>
    </div>
  );
}

function ClaimReview({
  claim,
  collection,
  setComparison,
  save,
  busy,
  remove,
}: {
  claim: CollectionClaim;
  collection: EvidenceCollection;
  setComparison: (position: number, index: string) => void;
  save: SaveOrigin;
  busy: boolean;
  remove: () => void;
}) {
  const { t } = useTranslation();
  const count = (f: (p: ClaimPassage, i: number) => boolean) => claim.passages.filter(f).length;
  return (
    <article className="space-y-2 border-t border-border pt-3">
      <h4 className="font-medium">{claim.sentence}</h4>
      <p className="text-sm">
        {t('evidence.originCounts', {
          primary: count((p, i) => p.origin === i),
          derived: count((p, i) => p.origin !== null && p.origin !== i),
          unknown: count((p) => p.origin === null),
        })}
      </p>
      <details>
        <summary className="cursor-pointer text-accent">{t('evidence.reviewOrigins')}</summary>
        <div className="mt-2 space-y-2">
          {claim.passages.map((passage, i) => (
            <div className="space-y-2" key={claim.revision + '-' + i}>
              <OriginRow claim={claim} position={i} save={save} busy={busy} />
              <label className="block text-sm">
                {t('evidence.comparisonSource')}
                <select
                  disabled={busy}
                  className={field}
                  value={
                    passage.comparisonMissing
                      ? 'missing'
                      : passage.comparison
                        ? collection.items
                            .findIndex(
                              (item) =>
                                item.reference.blockId === passage.comparison?.blockId &&
                                item.reference.revision === passage.comparison?.revision,
                            )
                            .toString()
                        : ''
                  }
                  onChange={(e) => setComparison(i, e.target.value)}
                >
                  <option value="">{t('evidence.sameDocument')}</option>
                  {passage.comparisonMissing && (
                    <option disabled value="missing">
                      {t('evidence.unavailable')}
                    </option>
                  )}
                  {collection.items.map(
                    (item, index) =>
                      item.content &&
                      (item.reference.blockId !== passage.reference.blockId ||
                        item.reference.revision !== passage.reference.revision) && (
                        <option key={index} value={index}>
                          [{index + 1}] {item.title}
                        </option>
                      ),
                  )}
                </select>
              </label>
            </div>
          ))}
        </div>
      </details>
      <Button size="sm" variant="ghost" disabled={busy} onClick={remove}>
        {t('common.remove')}
      </Button>
    </article>
  );
}

function Changes({ data, path }: { data: ReportInspection; path: string }) {
  const { t } = useTranslation();
  const { openEvidence, openFilePreview } = useFilePreview();
  return (
    <section aria-live="polite" className="space-y-2">
      {!data.identityMatches && <p>{t('evidence.wrongReport')}</p>}
      {data.unavailable > 0 && <p>{t('evidence.revokedClaims', { count: data.unavailable })}</p>}
      {data.claims.map((c, index) => (
        <article key={index} className="space-y-1 rounded border border-border p-2">
          <p>{c.sentence}</p>
          <p className="text-sm">
            {t(`evidence.anchor_${c.anchorStatus}`)}{' '}
            {c.paragraph !== null && (
              <button
                className="text-accent underline"
                onClick={() => {
                  if (c.paragraph !== null)
                    openFilePreview(path, {
                      locator: { kind: 'document', part: 'word/document.xml', paragraph: c.paragraph },
                      expectedHash: data.documentHash,
                      focusText: c.actual ?? c.sentence,
                    });
                }}
              >
                {t('evidence.reportParagraph', { count: c.paragraph })}
              </button>
            )}
          </p>
          {c.anchorStatus === 'edited' && <blockquote>{c.actual}</blockquote>}
          {c.sources.map((s, i) => (
            <details key={i} open={s.status !== 'unchanged'}>
              <summary className="cursor-pointer">{t(`evidence.change_${s.status}`)}</summary>
              <button className="text-accent" onClick={() => openEvidence?.(s.old)}>
                {t('evidence.oldEvidence')}
              </button>
              <blockquote className="whitespace-pre-wrap">{s.oldQuote}</blockquote>
              {s.current && (
                <button className="text-accent" onClick={() => openEvidence?.(s.current!)}>
                  {t('evidence.currentEvidence')}
                </button>
              )}
              {s.candidateText && s.status !== 'unchanged' && (
                <blockquote className="max-h-48 overflow-auto whitespace-pre-wrap">
                  {s.candidateText}
                </blockquote>
              )}
            </details>
          ))}
        </article>
      ))}
    </section>
  );
}

export function CollectionReviewPanel({ collection }: { collection: EvidenceCollection }) {
  const { t } = useTranslation();
  const id = collection.summary.id;
  const [data, setData] = useState<CollectionReview | null>(null);
  const [sentence, setSentence] = useState('');
  const [quotes, setQuotes] = useState<Record<number, string>>({});
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [check, setCheck] = useState<{ id: string; data: ReportInspection } | null>(null);
  const serial = useRef(0);
  const load = useCallback(async () => {
    const current = ++serial.current;
    const result = await invoke<CollectionReview>('get_collection_review', { id });
    if (current === serial.current) setData(result);
  }, [id]);
  useEffect(() => {
    void load().catch((e) => setError(String(e)));
    return () => {
      serial.current++;
    };
  }, [load]);
  const run = async (action: () => Promise<void>) => {
    setError('');
    setBusy(true);
    try {
      await action();
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  const save: SaveOrigin = (claim, position, origin, reason) =>
    void run(async () => {
      await invoke('set_observation_origin', {
        id,
        input: { claimId: claim.id, revision: claim.revision, position, origin, reason },
      });
    });
  const chosen = Object.entries(quotes);
  return (
    <section className="space-y-4 py-2">
      {error && (
        <p role="alert" className="text-danger">
          {error} <button onClick={() => void run(async () => {})}>{t('common.retry')}</button>
        </p>
      )}
      <form
        className="space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (busy) return;
          void run(async () => {
            await invoke('add_collection_claim', {
              id,
              input: {
                sentence,
                passages: chosen.map(([index, quote]) => {
                  const { blockId, revision } = collection.items[Number(index)].reference;
                  return { blockId, revision, quote };
                }),
              },
            });
            setSentence('');
            setQuotes({});
          });
        }}
      >
        <label className="block font-medium">
          {t('evidence.trackedStatement')}
          <input
            className={field}
            value={sentence}
            maxLength={1000}
            onChange={(e) => setSentence(e.target.value)}
          />
        </label>
        <p className="text-sm">{t('evidence.choosePassages')}</p>
        {collection.items.map((p, i) => (
          <div key={p.reference.blockId + p.reference.revision}>
            <label>
              <input
                type="checkbox"
                disabled={busy || !p.content || (!(i in quotes) && chosen.length >= 12)}
                checked={i in quotes}
                onChange={(e) =>
                  setQuotes((prev) => {
                    const next = { ...prev };
                    if (e.target.checked) next[i] = p.content;
                    else delete next[i];
                    return next;
                  })
                }
              />{' '}
              [{i + 1}] {p.title}
            </label>
            {i in quotes && (
              <textarea
                aria-label={t('evidence.sourceQuote')}
                className={field}
                rows={2}
                value={quotes[i]}
                onChange={(e) => setQuotes({ ...quotes, [i]: e.target.value })}
              />
            )}
          </div>
        ))}
        <Button
          type="submit"
          disabled={
            busy ||
            !sentence.trim() ||
            !chosen.length ||
            chosen.some(([i, q]) => !q.trim() || !collection.items[Number(i)].content.includes(q.trim()))
          }
        >
          {t('evidence.saveClaim')}
        </Button>
      </form>
      {data?.claims.map((claim) => (
        <ClaimReview
          collection={collection}
          setComparison={(position, index) =>
            void run(async () => {
              const target = index === '' ? null : collection.items[Number(index)].reference;
              await invoke('set_claim_comparison', {
                id,
                input: {
                  claimId: claim.id,
                  revision: claim.revision,
                  position,
                  passage: target && { blockId: target.blockId, revision: target.revision },
                },
              });
              setCheck(null);
            })
          }
          key={claim.id}
          claim={claim}
          save={save}
          busy={busy}
          remove={() => {
            if (window.confirm(t('evidence.removeClaim')))
              void run(async () => {
                await invoke('remove_collection_claim', { id, claimId: claim.id });
                setCheck(null);
              });
          }}
        />
      ))}
      {!!data?.claims.length && (
        <Button
          disabled={busy}
          onClick={() =>
            void run(async () => {
              const { exportTrackedCollection } = await import('./exportCollection');
              await exportTrackedCollection(collection, data.claims, t);
            })
          }
        >
          {t('evidence.exportTracked')}
        </Button>
      )}
      {data?.reports.map((report) => (
        <div key={report.id} className="space-y-2 border-t border-border pt-2">
          <div className="flex flex-wrap items-center gap-2">
            <span className="break-all text-sm">{report.path}</span>
            <Button
              size="sm"
              disabled={busy}
              onClick={() =>
                void run(async () => {
                  setCheck(null);
                  const result = await invoke<ReportInspection>('check_collection_report', {
                    id,
                    reportId: report.id,
                  });
                  setCheck({ id: report.id, data: result });
                })
              }
            >
              {t('evidence.checkReport')}
            </Button>
          </div>
          {check?.id === report.id && <Changes data={check.data} path={report.path} />}
        </div>
      ))}
    </section>
  );
}
