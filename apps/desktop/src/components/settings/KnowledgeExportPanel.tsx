import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Share2 } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { listSources } from '../../lib/api';
import type { Source } from '../../types/source';
import { Button } from '../ui/Button';
import { Section } from './SettingsSection';

interface Grant { id: string; sourceIds: string[]; rootPaths: string[] }

export function KnowledgeExportPanel() {
  const { t } = useTranslation();
  return (
    <Section icon={<Share2 size={16} />} title={t('knowledge.exportTitle')} description={t('knowledge.exportDescription')} collapsible>
      <KnowledgeExportControls />
    </Section>
  );
}

function KnowledgeExportControls() {
  const { t } = useTranslation();
  const [sources, setSources] = useState<Source[]>([]);
  const [grants, setGrants] = useState<Grant[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [issued, setIssued] = useState<{ grant: Grant; configuration: object }>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    let active = true;
    Promise.all([listSources(), invoke<Grant[]>('list_knowledge_exports')])
      .then(([rows, activeGrants]) => {
        if (active) { setSources(rows); setGrants(activeGrants); }
      })
      .catch(reason => { if (active) setError(String(reason)); });
    return () => { active = false; };
  }, []);

  async function approve() {
    setBusy(true);
    setError('');
    try {
      const result = await invoke<{ grant: Grant; configuration: object }>('approve_knowledge_export', { sourceIds: selected });
      setGrants(previous => [...previous, result.grant]);
      setIssued(result);
      setSelected([]);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }

  async function revoke(id: string) {
    setBusy(true);
    setError('');
    try {
      await invoke('revoke_knowledge_export', { id });
      setGrants(previous => previous.filter(grant => grant.id !== id));
      setIssued(previous => previous?.grant.id === id ? undefined : previous);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <fieldset disabled={busy} className="space-y-3">
        {sources.map(source => (
          <label key={source.id} className="flex items-start gap-2 break-all text-sm">
            <input type="checkbox" checked={selected.includes(source.id)} onChange={event => {
              setSelected(event.target.checked ? [...selected, source.id] : selected.filter(id => id !== source.id));
            }} />
            {source.rootPath}
          </label>
        ))}
        <Button size="sm" disabled={!selected.length} onClick={approve}>{t('knowledge.exportApprove')}</Button>
        {issued && (
          <label className="block space-y-2 text-sm">
            {t('knowledge.exportConfig')}
            <textarea readOnly spellCheck={false} className="block w-full rounded border border-border bg-surface p-2 font-mono text-xs"
              rows={7} value={JSON.stringify(issued.configuration, null, 2)} onFocus={event => event.target.select()} />
          </label>
        )}
        {grants.map(grant => (
          <div key={grant.id} className="flex flex-wrap items-center justify-between gap-2 text-sm">
            <span className="min-w-0 break-all">{grant.rootPaths.join(', ')}</span>
            <Button variant="ghost" size="sm" onClick={() => revoke(grant.id)}>{t('knowledge.exportRevoke')}</Button>
          </div>
        ))}
      </fieldset>
      {error && <p role="alert" className="break-words text-xs text-danger">{error}</p>}
    </>
  );
}
