import { useEffect, useState } from 'react';
import { Pin, ListFilter } from 'lucide-react';
import { MobileDialog } from './MobileChatShell';
import { useTranslation } from '../../i18n';
import type { RemoteChatClient } from './remoteClient';

type Scope = { linked: string[]; effective: string[]; pinned: boolean };
type Source = { id: string; name: string };

export function PairedChatScope({
  client,
  id,
  onPin,
}: {
  client: RemoteChatClient;
  id: string;
  onPin: (value: boolean) => void;
}) {
  const { t } = useTranslation();
  const [scope, setScope] = useState<Scope | null>(null);
  const [sources, setSources] = useState<Source[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const exchange = <T,>(request: Record<string, unknown>) =>
    client.rpc<T>('workspace.exchange', { request });
  useEffect(() => {
    let alive = true;
    Promise.all([
      exchange<Scope>({ action: 'chatScope', conversationId: id }),
      exchange<Source[]>({ action: 'sources' }),
    ])
      .then(([value, items]) => {
        if (alive) {
          setScope(value);
          setSources(items);
        }
      })
      .catch((e) => {
        if (alive) setError(String(e));
      });
    return () => {
      alive = false;
    };
  }, [id, client]);
  async function save(pin?: boolean) {
    setBusy(true);
    setError('');
    try {
      if (pin !== undefined) {
        await exchange({ action: 'pin', conversationId: id, pinned: pin });
        onPin(pin);
      } else
        await exchange({
          action: 'setScope',
          conversationId: id,
          sourceIds: selected,
        });
      setScope(
        await exchange<Scope>({ action: 'chatScope', conversationId: id }),
      );
      setOpen(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  const active = sources
    .filter((s) => scope?.effective.includes(s.id))
    .map((s) => s.name)
    .join(', ');
  return (
    <div className="flex items-center gap-2 px-3 text-xs">
      <button
        className="flex min-w-0 items-center gap-1"
        onClick={() => {
          setSelected(scope?.linked || []);
          setOpen(true);
        }}
      >
        <ListFilter size={14} />
        <span className="truncate">{active || t('chat.selectSources')}</span>
      </button>
      {scope && (
        <button
          className="ml-auto"
          aria-label={t('chat.pinned')}
          aria-pressed={scope.pinned}
          disabled={busy}
          onClick={() => void save(!scope.pinned)}
        >
          <Pin size={15} fill={scope.pinned ? 'currentColor' : 'none'} />
        </button>
      )}
      {error && !open && <span role="alert">{error}</span>}
      {open && (
        <MobileDialog
          title={t('chat.selectSources')}
          onClose={() => setOpen(false)}
        >
          <button className="mobile-drawer-new" onClick={() => setSelected([])}>
            {t('remote.scopeDefault')}
          </button>
          {sources.map((source) => (
            <label
              key={source.id}
              className="flex items-center gap-2 break-all py-2"
            >
              <input
                type="checkbox"
                checked={selected.includes(source.id)}
                onChange={(e) =>
                  setSelected((items) =>
                    e.target.checked
                      ? [...items, source.id]
                      : items.filter((v) => v !== source.id),
                  )
                }
              />
              {source.name}
            </label>
          ))}
          {error && <p role="alert">{error}</p>}
          <button
            className="mobile-primary"
            disabled={busy || !scope}
            onClick={() => void save()}
          >
            {t('common.save')}
          </button>
        </MobileDialog>
      )}
    </div>
  );
}
