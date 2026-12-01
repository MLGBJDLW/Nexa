import {
  NativeError,
  nativeErrorDetail,
} from '../../desktop/src/features/remote/nativeError';
import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useTranslation } from '../../desktop/src/i18n';
import { MobileDialog } from '../../desktop/src/features/remote/MobileChatShell';
import { RemotePreviewProvider } from '../../desktop/src/features/remote/RemotePreviewProvider';
import { useFilePreview } from '../../desktop/src/features/preview/filePreviewContext';
import type {
  RemoteChatClient,
  PairedRemote,
} from '../../desktop/src/features/remote/remoteClient';
import type {
  ChatProjectSnapshot,
  ChatProjectStore,
} from '../../desktop/src/features/remote/useMobileChatProjects';
import type { EvidenceRef } from '../../desktop/src/types/evidence';
import { evidenceLocationLabel } from '../../desktop/src/lib/evidenceLocation';
import { hostLabel, type NativeHost } from './nativeClient';
import { LocalClient } from './localClient';
import { PhoneFieldOrders } from '../../desktop/src/features/remote/PhoneFieldOrders';

type Input = Record<string, unknown>;
type Choice = { id: string; name: string };
type Collection = { id: string; title: string };
type RecordCard = {
  documentTitle: string;
  documentPath: string;
  content: string;
  evidenceRef: EvidenceRef | null;
};
type OfflineCard = {
  id: number;
  title: string;
  path: string | null;
  originalStatus: 'available' | 'protected' | 'unavailable';
  content: string;
  reference: EvidenceRef;
};
type Asset = Choice & { kind: string };
type Review = { id: string; name: string; preview: string; warnings: string[] };
type TreeNode = {
  name: string;
  relativePath: string;
  kind: string;
  path: string;
};
const phone = <T,>(request: Input) =>
  invoke<T>('mobile_workspace', { request });
const rpc = <T,>(hostId: string, method: string, params?: Input) =>
  invoke<T>('mobile_remote', { hostId, action: 'rpc', method, params });
const exchange = <T,>(host: string, request: Input) =>
  rpc<T>(host, 'workspace.exchange', { request });
export const sharesWorkspace = (paired: PairedRemote) =>
  !!paired.device.capabilities?.includes('portable-workspace-v1') &&
  !!paired.manifest.capabilities?.includes('portable-workspace-v1');
export function desktopProjects(client: RemoteChatClient): ChatProjectStore {
  const readOnly = async (): Promise<ChatProjectSnapshot> => {
    throw new Error('Manage desktop projects on the computer.');
  };
  return {
    foldersReadOnly: true,
    list: () =>
      client.rpc('workspace.exchange', { request: { action: 'projects' } }),
    move: (conversationId, projectId) =>
      client.rpc('workspace.exchange', {
        request: { action: 'move', conversationId, projectId },
      }),
    create: readOnly,
    rename: readOnly,
    remove: readOnly,
  };
}
export function WorkspaceSheet({
  hosts,
  initialHost,
  onClose,
}: {
  hosts: NativeHost[];
  initialHost: string;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [host, setHost] = useState(
    hosts.find((h) => h.id === initialHost && sharesWorkspace(h))?.id || '',
  );
  const client = useMemo(() => new LocalClient(), []);
  const [pocketRevision, setPocketRevision] = useState(0);
  const [policyRevision, setPolicyRevision] = useState(0);
  useEffect(() => {
    let active = true;
    const reloadPocket = () => { if (active) setPocketRevision(value => value + 1); };
    const revoke = () => {
      if (active) setPolicyRevision(value => value + 1);
      reloadPocket();
    };
    const foreground = () => { if (!document.hidden) reloadPocket(); };
    const listeners = [
      listen('privacy:revoked', revoke),
      listen('mobile:pocket-changed', reloadPocket),
    ];
    // Recheck the current policy after both subscriptions are ready.
    void Promise.all(listeners).then(revoke).catch(reloadPocket);
    document.addEventListener('visibilitychange', foreground);
    return () => {
      active = false;
      document.removeEventListener('visibilitychange', foreground);
      for (const pending of listeners) void pending.then(off => off()).catch(() => {});
    };
  }, []);
  return (
    <MobileDialog title={t('remote.workingSets')} onClose={onClose}>
      <label>
        {t('remote.mobileTarget')}
        <select value={host} onChange={(e) => setHost(e.target.value)}>
          <option value="">{t('remote.mobilePhone')}</option>
          {hosts.filter(sharesWorkspace).map((h) => (
            <option key={h.id} value={h.id}>
              {hostLabel(h)}
            </option>
          ))}
        </select>
      </label>
      {!hosts.some(sharesWorkspace) && (
        <p className="mobile-section-hint">{t('remote.workspaceRePair')}</p>
      )}
      <PhoneFieldOrders key={host} host={host}/>
      {host ? (
        <Workspace key={`${host}:${policyRevision}`} host={host} />
      ) : (
        <RemotePreviewProvider key={pocketRevision} client={client} pocketOriginals>
          <Pocket />
        </RemotePreviewProvider>
      )}
    </MobileDialog>
  );
}
function Pocket() {
  const { t } = useTranslation();
  const { openFilePreview } = useFilePreview();
  const [input, setInput] = useState('');
  const [query, setQuery] = useState('');
  const [page, setPage] = useState(0);
  const [results, setResults] = useState<OfflineCard[]>([]);
  const [error, setError] = useState('');
  const [packs, setPacks] = useState<
    { host: string; id: string; title: string; count: number }[]
  >([]);
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    let live = true;
    phone<typeof packs>({ action: 'listPacks' })
      .then((items) => {
        if (live) setPacks(items);
      })
      .catch((e) => {
        if (live) setError(nativeErrorDetail(e));
      });
    return () => {
      live = false;
    };
  }, [revision]);
  useEffect(() => {
    let active = true;
    setError('');
    phone<OfflineCard[]>({ action: 'offline', query, offset: page * 20 })
      .then((rows) => {
        if (active) setResults(rows);
      })
      .catch((e) => {
        if (active) setError(nativeErrorDetail(e));
      });
    return () => {
      active = false;
    };
  }, [query, page, revision]);
  return (
    <section className="mobile-settings-section">
      <h3>{t('remote.offlineEvidence')}</h3>
      <p>{t('remote.workspaceOfflineHint')}</p>
      {!packs.length && <p className="mobile-section-hint">{t('remote.pocketRefreshHint')}</p>}
      {packs.map((pack) => (
        <div className="flex justify-between gap-2" key={pack.host + pack.id}>
          <span>
            {pack.title} · {pack.count}
          </span>
          <button
            onClick={() =>
              void phone({ action: 'removePack', host: pack.host, id: pack.id })
                .then(() => setRevision((v) => v + 1))
                .catch((e) => setError(nativeErrorDetail(e)))
            }
          >
            {t('common.remove')}
          </button>
        </div>
      ))}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          setPage(0);
          setQuery(input);
        }}
      >
        <input
          aria-label={t('nav.search')}
          value={input}
          onChange={(e) => setInput(e.target.value)}
        />
        <button className="mobile-primary">{t('nav.search')}</button>
      </form>
      {error && (
        <div role="alert">
          <NativeError detail={error} />
        </div>
      )}
      {results.map((item) => (
        <article key={item.id}>
          {item.originalStatus === 'available' && item.path?.startsWith('pocket://') ? <button
            className="mobile-drawer-new"
            onClick={() =>
              openFilePreview(item.path!, {
                locator: item.reference.locator,
                expectedHash: item.reference.documentHash,
                focusText: item.content,
              })
            }
          >
            {item.title}
          </button> : <strong>{item.title}</strong>}
          {item.reference.locator && <p className="mobile-section-hint">{evidenceLocationLabel(item.reference.locator, t)}</p>}
          <p>{item.content}</p>
          {item.originalStatus === 'protected' ? <details><summary>{t('remote.pocketOriginalProtected')}</summary>
            <p>{t('remote.pocketOriginalProtectionReason')}</p></details>
            : (!item.path?.startsWith('pocket://') || item.originalStatus !== 'available') && <p className="mobile-section-hint">{t('remote.pocketOriginalUnavailable')}</p>}
        </article>
      ))}
      {page > 0 && (
        <button onClick={() => setPage(page - 1)}>
          {t('search.previous')}
        </button>
      )}
      {results.length === 20 && (
        <button onClick={() => setPage(page + 1)}>{t('search.next')}</button>
      )}
    </section>
  );
}
function Workspace({ host }: { host: string }) {
  const { t } = useTranslation();
  const [offers, setOffers] = useState<Collection[]>([]);
  const [review, setReview] = useState<Review | null>(null);
  const [tree, setTree] = useState<TreeNode[]>([]);
  const [folder, setFolder] = useState('');
  const [sources, setSources] = useState<Choice[]>([]);
  const [source, setSource] = useState('');
  const [collections, setCollections] = useState<Collection[]>([]);
  const [collection, setCollection] = useState('');
  const [projects, setProjects] = useState<Choice[]>([]);
  const [project, setProject] = useState('');
  const [files, setFiles] = useState<string[]>([]);
  const [file, setFile] = useState('');
  const [remoteChats, setRemoteChats] = useState<Collection[]>([]);
  const [localChats, setLocalChats] = useState<Collection[]>([]);
  const [remoteCursor, setRemoteCursor] = useState<string | null>(null);
  const [localCursor, setLocalCursor] = useState<string | null>(null);
  const [remoteChat, setRemoteChat] = useState('');
  const [localChat, setLocalChat] = useState('');
  const [query, setQuery] = useState('');
  const [cards, setCards] = useState<RecordCard[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [page, setPage] = useState(0);
  const [remoteAssets, setRemoteAssets] = useState<Asset[]>([]);
  const [localAssets, setLocalAssets] = useState<Asset[]>([]);
  const [remoteAsset, setRemoteAsset] = useState('');
  const [localAsset, setLocalAsset] = useState('');
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState('');
  const [error, setError] = useState('');
  const transferIds = useRef(new Map<string, string>());
  const inFlight = useRef(false);
  useEffect(() => {
    let live = true;
    const refresh = () =>
      exchange<Collection[]>(host, { action: 'offers' })
        .then((r) => {
          if (live) setOffers(r);
        })
        .catch((e) => {
          if (live) setError(nativeErrorDetail(e));
        });
    void refresh();
    window.addEventListener('focus', refresh);
    const subscription = listen<{ hostId: string; event: string }>(
      'mobile:remote',
      ({ payload }) => {
        if (payload.hostId === host && payload.event === 'workspace:offers')
          void refresh();
      },
    );
    return () => {
      live = false;
      window.removeEventListener('focus', refresh);
      void subscription.then((stop) => stop()).catch(() => {});
    };
  }, [host]);
  useEffect(() => {
    let live = true;
    setTree([]);
    if (source)
      exchange<{ nodes: TreeNode[] }>(host, {
        action: 'tree',
        sourceId: source,
        relativePath: folder,
      })
        .then((r) => {
          if (live) setTree(r.nodes);
        })
        .catch((e) => {
          if (live) setError(nativeErrorDetail(e));
        });
    return () => {
      live = false;
    };
  }, [source, folder, host]);
  const chats = (remote: boolean, before: string | null) =>
    remote
      ? rpc<{ items: Collection[]; nextCursor: string | null }>(
          host,
          'chat.list',
          { before },
        )
      : invoke<{ items: Collection[]; nextCursor: string | null }>(
          'mobile_local',
          { action: 'list', input: { before } },
        );
  useEffect(() => {
    let active = true;
    function load<T>(request: Promise<T>, show: (items: T) => void) {
      void request
        .then((items) => {
          if (active) show(items);
        })
        .catch((e) => {
          if (active) setError(nativeErrorDetail(e));
        });
    }
    load(
      phone<(Review & { sender: string })[]>({ action: 'pendingAssets' }),
      (pending) => setReview(pending.find((a) => a.sender === host) ?? null),
    );
    load(exchange<Choice[]>(host, { action: 'sources' }), setSources);
    load(exchange<Collection[]>(host, { action: 'collections' }), (cols) => {
      setCollections(cols);
      setCollection(cols[0]?.id || '');
    });
    load(exchange<ChatProjectSnapshot>(host, { action: 'projects' }), (prj) =>
      setProjects(prj.projects),
    );
    load(invoke<string[]>('mobile_files', { action: 'list' }), setFiles);
    load(chats(true, null), (page) => {
      setRemoteChats(page.items);
      setRemoteCursor(page.nextCursor);
    });
    load(chats(false, null), (page) => {
      setLocalChats(page.items);
      setLocalCursor(page.nextCursor);
    });
    load(exchange<Asset[]>(host, { action: 'assets' }), setRemoteAssets);
    load(phone<Asset[]>({ action: 'assets' }), setLocalAssets);
    return () => {
      active = false;
    };
  }, [host]);
  async function act(run: () => Promise<unknown>, notify = true) {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setMessage('');
    setError('');
    try {
      await run();
      if (notify) setMessage(t('remote.workspaceSaved'));
    } catch (e) {
      setError(nativeErrorDetail(e));
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }
  function search(offset: number) {
    void act(async () => {
      const r = await exchange<{ evidenceCards: RecordCard[]; hasMore?: boolean }>(host, {
        action: 'search',
        query,
        sourceIds: source ? [source] : [],
        offset,
      });
      setCards(r.evidenceCards);
      setHasMore(r.hasMore ?? r.evidenceCards.length === 20);
      setPage(offset);
    }, false);
  }
  async function handoff(pull: boolean) {
    const id = pull ? remoteChat : localChat;
    const key = String(pull) + id;
    const transferId = transferIds.current.get(key) ?? crypto.randomUUID();
    transferIds.current.set(key, transferId);
    await phone({
      action: pull ? 'pullChat' : 'pushChat',
      hostId: host,
      conversationId: id,
      transferId,
    });
    transferIds.current.delete(key);
  }
  function choose(
    label: string,
    value: string,
    options: Choice[],
    change: (id: string) => void,
  ) {
    return (
      <select
        aria-label={label}
        value={value}
        onChange={(e) => change(e.target.value)}
      >
        <option value="">{label}</option>
        {options.map((o) => (
          <option key={o.id} value={o.id}>
            {o.name}
          </option>
        ))}
      </select>
    );
  }
  const assetKey = (a: Asset) => JSON.stringify([a.kind, a.id]);
  return (
    <fieldset disabled={busy} className="mobile-settings-form">
      {error && (
        <div role="alert" className="mobile-error">
          <NativeError detail={error} />
        </div>
      )}
      {message && <p role="status">{message}</p>}
      {!!offers.length && (
        <section>
          <h3>{t('remote.offlineEvidence')}</h3>
          {offers.map((item) => (
            <button
              className="mobile-drawer-new"
              key={item.id}
              onClick={() =>
                void act(async () => {
                  await phone({
                    action: 'savePack',
                    hostId: host,
                    offerId: item.id,
                  });
                  setOffers((rows) => rows.filter((r) => r.id !== item.id));
                })
              }
            >
              {t('remote.downloadPack')} · {item.title}
            </button>
          ))}
        </section>
      )}
      <section>
        <h3>{t('nav.search')}</h3>
        {choose(t('knowledge.sources'), source, sources, (id) => {
          setSource(id);
          setFolder('');
        })}
        {source && (
          <details>
            <summary>{t('remote.mobileFiles')}</summary>
            {folder && (
              <button
                onClick={() =>
                  setFolder(folder.split('/').slice(0, -1).join('/'))
                }
              >
                ↑ {folder}
              </button>
            )}
            <ul>
              {tree.map((n) => (
                <li key={n.relativePath}>
                  {n.kind === 'directory' ? (
                    <button onClick={() => setFolder(n.relativePath)}>
                      {n.name}/
                    </button>
                  ) : (
                    <span>{n.name}</span>
                  )}
                </li>
              ))}
            </ul>
          </details>
        )}
        <form
          onSubmit={(e) => {
            e.preventDefault();
            search(0);
          }}
        >
          <input
            value={query}
            aria-label={t('nav.search')}
            onChange={(e) => setQuery(e.target.value)}
          />
          <button className="mobile-primary" disabled={!query.trim()}>
            {t('nav.search')}
          </button>
        </form>
        {choose(
          t('remote.collections'),
          collection,
          collections.map((c) => ({ id: c.id, name: c.title })),
          setCollection,
        )}
        <button
          className="mobile-drawer-new"
          disabled={!collection}
          onClick={() =>
            void act(() =>
              phone({
                action: 'savePack',
                hostId: host,
                collectionId: collection,
              }),
            )
          }
        >
          {t('remote.downloadPack')}
        </button>
        {cards.map((card) => (
          <article key={card.evidenceRef?.blockId || card.documentPath}>
            <h4>{card.documentTitle}</h4>
            <p>{card.content}</p>
            {card.evidenceRef && (
              <div>
                <button
                  disabled={!collection}
                  onClick={() =>
                    void act(() =>
                      exchange(host, {
                        action: 'saveEvidence',
                        id: collection,
                        reference: card.evidenceRef,
                      }),
                    )
                  }
                >
                  {t('common.save')}
                </button>
                <button
                  onClick={() =>
                    void act(() =>
                      phone({
                        action: 'saveFile',
                        hostId: host,
                        path: card.documentPath,
                        expectedHash: card.evidenceRef!.documentHash,
                      }),
                    )
                  }
                >
                  {t('remote.toPhone')}
                </button>
              </div>
            )}
          </article>
        ))}
        {page > 0 && (
          <button onClick={() => search(page - 20)}>
            {t('search.previous')}
          </button>
        )}
        {hasMore && (
          <button onClick={() => search(page + 20)}>{t('search.next')}</button>
        )}
      </section>
      <section>
        <h3>{t('remote.workspaceInbox')}</h3>
        {choose(
          t('remote.mobileFiles'),
          file,
          files.map((path) => ({ id: path, name: path })),
          setFile,
        )}
        {choose(t('remote.chatProjects'), project, projects, setProject)}
        <button
          className="mobile-drawer-new"
          disabled={!project || !file}
          onClick={() =>
            void act(() =>
              phone({
                action: 'sendFile',
                hostId: host,
                projectId: project,
                path: file,
              }),
            )
          }
        >
          {t('remote.toComputer')}
        </button>
      </section>
      <section>
        <h3>{t('remote.handoff')}</h3>
        {[true, false].map((pull) => {
          const list = pull ? remoteChats : localChats;
          const id = pull ? remoteChat : localChat;
          const cursor = pull ? remoteCursor : localCursor;
          return (
            <div key={String(pull)}>
              {choose(
                t(pull ? 'remote.mobileComputer' : 'remote.mobilePhone'),
                id,
                list.map((c) => ({
                  id: c.id,
                  name: c.title || t('remote.newChat'),
                })),
                pull ? setRemoteChat : setLocalChat,
              )}
              {cursor && (
                <button
                  onClick={() =>
                    void act(async () => {
                      const next = await chats(pull, cursor);
                      (pull ? setRemoteChats : setLocalChats)((rows) => [
                        ...rows,
                        ...next.items,
                      ]);
                      (pull ? setRemoteCursor : setLocalCursor)(
                        next.nextCursor,
                      );
                    }, false)
                  }
                >
                  {t('remote.moreChats')}
                </button>
              )}
              <button
                className="mobile-drawer-new"
                disabled={!id}
                onClick={() => void act(() => handoff(pull))}
              >
                {t(pull ? 'remote.toPhone' : 'remote.toComputer')}
              </button>
            </div>
          );
        })}
      </section>
      <section>
        <h3>{t('remote.personalAssets')}</h3>
        {[true, false].map((pull) => {
          const items = pull ? remoteAssets : localAssets;
          const key = pull ? remoteAsset : localAsset;
          const item = items.find((a) => assetKey(a) === key);
          return (
            <div key={String(pull)}>
              {choose(
                t(pull ? 'remote.mobileComputer' : 'remote.mobilePhone'),
                key,
                items.map((a) => ({ id: assetKey(a), name: a.name })),
                pull ? setRemoteAsset : setLocalAsset,
              )}
              <button
                className="mobile-drawer-new"
                disabled={!item}
                onClick={() =>
                  item &&
                  void act(async () => {
                    if (pull)
                      setReview(
                        await phone<Review>({
                          action: 'pullAsset',
                          hostId: host,
                          kind: item.kind,
                          id: item.id,
                        }),
                      );
                    else
                      await phone({
                        action: 'pushAsset',
                        hostId: host,
                        kind: item.kind,
                        id: item.id,
                      });
                  }, !pull)
                }
              >
                {t(pull ? 'remote.toPhone' : 'remote.toComputer')}
              </button>
            </div>
          );
        })}
      </section>
      {review && (
        <section>
          <h3>{review.name}</h3>
          <pre className="max-h-48 overflow-auto whitespace-pre-wrap">
            {review.preview}
          </pre>
          {review.warnings.map((w, i) => (
            <p key={i}>{w}</p>
          ))}
          {[false, true].map((accept) => (
            <button
              className="mobile-drawer-new"
              key={String(accept)}
              onClick={() =>
                void act(async () => {
                  await phone({ action: 'decideAsset', id: review.id, accept });
                  setReview(null);
                }, accept)
              }
            >
              {t(accept ? 'common.confirm' : 'common.cancel')}
            </button>
          ))}
        </section>
      )}
    </fieldset>
  );
}
