import { useEffect, useRef, useState } from 'react';
import { NexaSelect } from '../../components/ui/overlay/NexaSelect';
import { useTranslation } from '../../i18n';
import {
  getCollection,
  listCollections,
  type CollectedEvidence,
  type CollectionSummary,
} from '../../lib/evidenceCollections';
import { evidenceLocationLabel } from '../../lib/evidenceLocation';
import type { EvidenceRef } from '../../types/evidence';

interface Props {
  primary: EvidenceRef;
  value: EvidenceRef | null;
  onChange: (ref: EvidenceRef | null) => void;
  disabled: boolean;
}

function passageKey(ref: EvidenceRef) {
  return JSON.stringify([ref.sourceId, ref.documentId, ref.blockId, ref.revision, ref.contentHash]);
}

function otherOriginal(ref: EvidenceRef, primary: EvidenceRef) {
  if (ref.status === 'missing' || ref.extractionMethod === 'model_summary') return false;
  if (ref.contentHash && ref.contentHash === primary.contentHash) return false;
  return (
    ref.sourceId !== primary.sourceId ||
    ref.documentId !== primary.documentId ||
    ref.blockId !== primary.blockId
  );
}

function eligible(item: CollectedEvidence, primary: EvidenceRef) {
  return !!item.content.trim() && otherOriginal(item.reference, primary);
}

export function RehearsalComparisonPicker({ primary, value, onChange, disabled }: Props) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [collections, setCollections] = useState<CollectionSummary[] | null>(null);
  const [collectionId, setCollectionId] = useState('');
  const [loaded, setLoaded] = useState<{ id: string; items: CollectedEvidence[] } | null>(null);
  const [error, setError] = useState('');
  const [retry, setRetry] = useState(0);
  const current = useRef({ primary, value, onChange });
  current.current = { primary, value, onChange };
  useEffect(() => {
    if (value && !otherOriginal(value, primary)) current.current.onChange(null);
  }, [value, primary]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    setCollections(null);
    setError('');
    void listCollections()
      .then((list) => {
        if (active) setCollections(list);
      })
      .catch((cause) => {
        if (active) setError(String(cause));
      });
    return () => {
      active = false;
    };
  }, [open, retry]);

  useEffect(() => {
    if (!open || !collectionId) return;
    let active = true;
    setLoaded(null);
    setError('');
    void getCollection(collectionId)
      .then((collection) => {
        if (!active || collection.summary.id !== collectionId) return;
        setLoaded({ id: collectionId, items: collection.items });
        const selected = current.current.value;
        if (
          selected &&
          !collection.items.some(
            (item) =>
              eligible(item, current.current.primary) && passageKey(item.reference) === passageKey(selected),
          )
        ) {
          current.current.onChange(null);
        }
      })
      .catch((cause) => {
        if (active) {
          setError(String(cause));
          setLoaded(null);
          current.current.onChange(null);
        }
      });
    return () => {
      active = false;
    };
  }, [open, collectionId, retry]);

  const items = loaded?.id === collectionId ? loaded.items.filter((item) => eligible(item, primary)) : [];
  return (
    <details
      className="rounded border border-border p-2 text-sm"
      onToggle={(event) => setOpen(event.currentTarget.open)}
    >
      <summary
        className="cursor-pointer"
        aria-disabled={disabled}
        onClick={(event) => {
          if (disabled) event.preventDefault();
        }}
      >
        {t('practice.otherPassage')}
        {value && ` · ${evidenceLocationLabel(value.locator, t)}`}
      </summary>
      {open && (
        <div className="mt-2 grid gap-2">
          <NexaSelect
            aria-label={t('evidence.collections')}
            disabled={disabled || !collections}
            value={collectionId}
            onChange={(event) => {
              setLoaded(null);
              setError('');
              setCollectionId(event.target.value);
              onChange(null);
            }}
          >
            <option value="">{t('common.none')}</option>
            {collections?.map((collection) => (
              <option key={collection.id} value={collection.id}>
                {collection.title}
              </option>
            ))}
          </NexaSelect>
          {collectionId && loaded?.id === collectionId && (
            <NexaSelect
              aria-label={t('practice.otherPassage')}
              disabled={disabled}
              value={value ? passageKey(value) : ''}
              onChange={(event) => {
                const selected = items.find((item) => passageKey(item.reference) === event.target.value);
                onChange(selected?.reference ?? null);
              }}
            >
              <option value="">{t('common.none')}</option>
              {items.map((item) => (
                <option key={passageKey(item.reference)} value={passageKey(item.reference)}>
                  {(item.title || item.path) + ' · ' + evidenceLocationLabel(item.reference.locator, t)}
                </option>
              ))}
            </NexaSelect>
          )}
          {!error && (!collections || (collectionId && loaded?.id !== collectionId)) && (
            <span role="status">{t('common.loading')}</span>
          )}
          {error && (
            <p role="alert">
              {error}{' '}
              <button disabled={disabled} onClick={() => setRetry((n) => n + 1)}>
                {t('common.retry')}
              </button>
            </p>
          )}
        </div>
      )}
    </details>
  );
}
