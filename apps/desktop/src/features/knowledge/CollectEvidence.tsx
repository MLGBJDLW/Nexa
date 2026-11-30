import { useState } from 'react';
import { BookmarkPlus, Check } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { Modal } from '../../components/ui/Modal';
import { Button } from '../../components/ui/Button';
import type { EvidenceRef } from '../../types/evidence';
import {
  activeCollection,
  selectCollection,
  collectEvidence,
  createCollection,
  listCollections,
  type CollectionSummary,
} from '../../lib/evidenceCollections';

export function CollectEvidence({ reference }: { reference: EvidenceRef }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [choices, setChoices] = useState<CollectionSummary[]>([]);
  const [selected, setSelected] = useState('');
  const [title, setTitle] = useState('');
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState('');
  const [error, setError] = useState('');
  const save = async (choose = false) => {
    setBusy(true);
    setError('');
    try {
      let id = choose ? selected : activeCollection();
      if (!choose) {
        const all = await listCollections();
        if (!all.some((item) => item.id === id)) {
          setChoices(all);
          setSelected(all[0]?.id ?? '');
          setOpen(true);
          return;
        }
      }
      if (!id) {
        id = (await createCollection(title.trim())).id;
        setSelected(id);
      }
      await collectEvidence(id, reference);
      selectCollection(id);
      setSaved(reference.blockId + reference.revision);
      setOpen(false);
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <button
        type="button"
        aria-label={t('evidence.collect')}
        title={t('evidence.collect')}
        disabled={busy}
        className="rounded-md p-1.5 text-text-secondary hover:bg-surface-2"
        onClick={() => void save()}
      >
        {saved === reference.blockId + reference.revision ? <Check size={16} /> : <BookmarkPlus size={16} />}
      </button>
      {error && !open && <span role="alert">{error}</span>}
      {open && (
        <Modal
          open={open}
          title={t('evidence.collect')}
          onClose={() => {
            if (!busy) setOpen(false);
          }}
        >
          <div className="space-y-3">
            <select
              className="w-full rounded border border-border bg-surface-1 p-2"
              aria-label={t('evidence.collections')}
              value={selected}
              onChange={(e) => setSelected(e.target.value)}
            >
              {choices.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.title}
                </option>
              ))}
              <option value="">{t('evidence.newCollection')}</option>
            </select>
            {!selected && (
              <input
                className="w-full rounded border border-border bg-surface-1 p-2"
                aria-label={t('evidence.collectionTitle')}
                placeholder={t('evidence.collectionTitle')}
                value={title}
                onChange={(e) => setTitle(e.target.value)}
              />
            )}
            {error && <p role="alert">{error}</p>}
            <Button disabled={busy || (!selected && !title.trim())} onClick={() => void save(true)}>
              {t('common.save')}
            </Button>
          </div>
        </Modal>
      )}
    </>
  );
}
