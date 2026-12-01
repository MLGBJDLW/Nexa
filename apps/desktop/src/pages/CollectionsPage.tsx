import { useCallback, useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { useTranslation } from '../i18n';
import { Button } from '../components/ui/Button';
import { useFilePreview } from '../features/preview/filePreviewContext';
import { evidenceLocationLabel } from '../lib/evidenceLocation';
import { SendPack } from '../features/remote/DesktopWorkspace';
import * as store from '../lib/evidenceCollections';
import { listen } from '@tauri-apps/api/event';
import { CollectionReviewPanel } from '../features/knowledge/CollectionReviewPanel';

export function CollectionsPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { openEvidence } = useFilePreview();
  const [choices, setChoices] = useState<store.CollectionSummary[]>([]);
  const [id, setId] = useState(store.activeCollection);
  const [data, setData] = useState<store.EvidenceCollection | null>(null);
  const [title, setTitle] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [revision, setRevision] = useState(0);
  const [reviewOpen, setReviewOpen] = useState(false);
  useEffect(() => {
    let active = true;
    const invalidate = () => {
      if (!active) return;
      setData(null);
      setRevision((n) => n + 1);
    };
    const subscriptions = [
      listen('privacy:revoked', invalidate),
      listen('knowledge:source-removed', invalidate),
    ];
    return () => {
      active = false;
      for (const subscription of subscriptions) void subscription.then((fn) => fn()).catch(() => {});
    };
  }, []);
  const [format, setFormat] = useState<'md' | 'docx' | 'pptx'>('md');
  const select = useCallback((next: string) => {
    store.selectCollection(next);
    setId(next);
  }, []);
  useEffect(() => {
    let current = true;
    void store
      .listCollections()
      .then((items) => {
        if (!current) return;
        setChoices(items);
        const saved = store.activeCollection();
        select(items.some((x) => x.id === saved) ? saved : (items[0]?.id ?? ''));
      })
      .catch((cause) => {
        if (current) setError(String(cause));
      });
    return () => {
      current = false;
    };
  }, [revision, select]);
  useEffect(() => {
    let current = true;
    setData(null);
    if (id)
      void store
        .getCollection(id)
        .then((value) => {
          if (current) setData(value);
        })
        .catch((cause) => {
          if (current) setError(String(cause));
        });
    return () => {
      current = false;
    };
  }, [id, revision]);
  const run = async (action: () => Promise<void>, refresh = true) => {
    setBusy(true);
    setError('');
    try {
      await action();
      if (refresh) setRevision((n) => n + 1);
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };
  const collection = data?.summary.id === id ? data : null;
  return (
    <section className="mx-auto max-w-5xl space-y-6 p-5">
      <h1 className="text-2xl font-semibold">{t('evidence.collections')}</h1>
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (title.trim() && !busy)
            void run(async () => {
              const item = await store.createCollection(title);
              setTitle('');
              select(item.id);
            });
        }}
      >
        <input
          className="rounded-md border border-border bg-surface-1 px-3 py-2"
          value={title}
          placeholder={t('evidence.collectionTitle')}
          aria-label={t('evidence.collectionTitle')}
          onChange={(e) => setTitle(e.target.value)}
        />
        <Button type="submit" disabled={busy || !title.trim()}>
          {t('evidence.newCollection')}
        </Button>
      </form>
      {error && (
        <p role="alert" className="text-danger">
          {error}{' '}
          <button
            onClick={() => {
              setError('');
              setRevision((n) => n + 1);
            }}
          >
            {t('common.retry')}
          </button>
        </p>
      )}
      <div className="grid gap-4 md:grid-cols-[minmax(10rem,14rem)_1fr]">
        <nav className="space-y-1" aria-label={t('evidence.collections')}>
          {choices.map((item) => (
            <button
              disabled={busy}
              key={item.id}
              aria-current={item.id === id ? 'page' : undefined}
              onClick={() => select(item.id)}
              className="block w-full truncate rounded-md px-2 py-2 text-left hover:bg-surface-2 aria-[current=page]:bg-surface-2"
            >
              {item.title}
            </button>
          ))}
        </nav>
        {collection && (
          <article className="min-w-0 space-y-4">
            <header className="flex items-center justify-between">
              <h2 className="break-words text-xl font-semibold">{collection.summary.title}</h2>
              <Button
                size="sm"
                variant="ghost"
                disabled={busy}
                onClick={() => {
                  if (window.confirm(t('evidence.deleteCollection', { name: collection.summary.title })))
                    void run(() => store.deleteCollection(id));
                }}
              >
                {t('common.delete')}
              </Button>
            </header>
            <div className="flex flex-wrap items-center gap-2">
              <Link to="/" className="text-accent">
                {t('nav.search')}
              </Link>
              <Button
                disabled={busy || !collection.items.length}
                onClick={() => {
                  const sourceIds = [...new Set(collection.items.map((item) => item.reference.sourceId))];
                  navigate('/chat', {
                    state: {
                      sourceIds,
                      collectionContext: {
                        title: collection.summary.title,
                        description: collection.items
                          .map(
                            (item, i) =>
                              `[${i + 1}] ${item.title} · ${evidenceLocationLabel(item.reference.locator, t)} · ${item.reference.blockId}`,
                          )
                          .join('\n'),
                        sourceIds,
                      },
                    },
                  });
                }}
              >
                {t('chat.askAboutThis')}
              </Button>
              <select
                className="rounded border border-border bg-surface-1 p-2"
                aria-label={t('evidence.exportReport')}
                value={format}
                onChange={(e) => setFormat(e.target.value as typeof format)}
              >
                <option value="md">Markdown</option>
                <option value="docx">DOCX</option>
                <option value="pptx">PPTX</option>
              </select>
              <Button
                disabled={busy || !collection.items.length}
                onClick={() =>
                  void run(async () => {
                    const { exportCollection } = await import('../features/knowledge/exportCollection');
                    await exportCollection(collection, format, t);
                  }, false)
                }
              >
                {t('evidence.exportReport')}
              </Button>
              <SendPack kind="collection" id={id} />
            </div>
            <details open={reviewOpen} onToggle={(event) => setReviewOpen(event.currentTarget.open)}>
              <summary className="cursor-pointer font-medium text-accent">
                {t('evidence.claimReview')}
              </summary>
              {reviewOpen && <CollectionReviewPanel key={id + ':' + revision} collection={collection} />}
            </details>
            {!collection.items.length && (
              <p className="text-text-secondary">{t('evidence.emptyCollection')}</p>
            )}
            {collection.items.map(({ reference, title: documentTitle, path, content, assessment }, i) => (
              <section
                key={reference.blockId + reference.revision}
                className="space-y-2 border-t border-border py-3"
              >
                <button
                  className="text-left font-medium text-accent"
                  disabled={reference.status === 'missing'}
                  onClick={() => openEvidence?.(reference)}
                >
                  [{i + 1}] {documentTitle || reference.documentId}
                </button>
                <p className="break-all text-xs text-text-tertiary">
                  {path} · {evidenceLocationLabel(reference.locator, t)} · {reference.revision}
                </p>
                <p className="line-clamp-6 whitespace-pre-wrap break-words text-sm">{content}</p>
                <div className="flex gap-2">
                  <select
                    disabled={busy}
                    aria-label={t('evidence.assessment')}
                    className="rounded border border-border bg-surface-1 p-1"
                    value={assessment}
                    onChange={(e) =>
                      void run(() =>
                        store.reviewEvidence(id, reference, e.target.value as store.EvidenceAssessment),
                      )
                    }
                  >
                    {(['unreviewed', 'supports', 'uncertain', 'conflicts'] as const).map((v) => (
                      <option key={v} value={v}>
                        {t(`evidence.${v}`)}
                      </option>
                    ))}
                  </select>
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() => void run(() => store.reviewEvidence(id, reference, null))}
                  >
                    {t('common.remove')}
                  </Button>
                </div>
              </section>
            ))}
          </article>
        )}
      </div>
    </section>
  );
}
