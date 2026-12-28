import { Database, Pencil, Plus, RefreshCw, Save, Shield, Trash2, X, Zap } from 'lucide-react';
import { useTranslation, type TranslationKey } from '../../i18n';
import type { IndexStats } from '../../types/index-stats';
import type { PrivacyConfig, RedactRule } from '../../types/privacy';
import type { AgentProceduralMemory, UserMemory } from '../../types/conversation';
import { Badge } from '../ui/Badge';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { Section, StatCard } from './SettingsSection';
import { StorageUsageCard } from './StorageUsageCard';
import { useState, type ReactNode } from 'react';
import { Link } from 'react-router';

interface FtsProgress {
  operation?: string | null;
}

interface DataPrivacySettingsTabProps {
  storageLocation: ReactNode;
  stats: IndexStats | null;
  rebuildLoading: boolean;
  optimizeLoading: boolean;
  ftsProgress: FtsProgress | null;
  privacyConfig: PrivacyConfig | null;
  newPattern: string;
  newRule: RedactRule;
  userMemories: UserMemory[];
  agentMemories: AgentProceduralMemory[];
  agentMemoryQuery: string;
  onAgentMemoryQueryChange: (value: string) => void;
  editingMemoryId: string | null;
  editingMemoryDraft: string;
  memoryLoading: boolean;
  agentMemoryLoading: boolean;
  newMemory: string;
  memoryCharLimit: number;
  saveLoading: boolean;
  onRebuild: () => void;
  onOptimize: () => void;
  onNewPatternChange: (value: string) => void;
  onAddPattern: () => void;
  onRemovePattern: (index: number) => void;
  onNewRuleChange: (rule: RedactRule) => void;
  onAddRule: () => void;
  onRemoveRule: (index: number) => void;
  onEditingMemoryDraftChange: (value: string) => void;
  onStartEditMemory: (memory: UserMemory) => void;
  onCancelEditMemory: () => void;
  onUpdateMemory: () => void;
  onDeleteMemory: (id: string) => void;
  onDeleteAgentMemory: (id: string) => void;
  onNewMemoryChange: (value: string) => void;
  onAddMemory: (pinned: boolean) => void;
  onSavePrivacy: () => void;
}

function memorySourceLabel(source: UserMemory['source'], t: ReturnType<typeof useTranslation>['t']): string {
  switch (source) {
    case 'auto_extracted':
      return t('settings.memorySourceAuto');
    case 'agent_tool':
      return t('settings.memorySourceAgent');
    case 'dream':
      return t('settings.memorySourceDream');
    case 'imported':
      return t('settings.memorySourceImported');
    default:
      return t('settings.memorySourceManual');
  }
}

function memorySourceClass(source: UserMemory['source']): string {
  switch (source) {
    case 'auto_extracted':
    case 'agent_tool':
      return 'text-[10px] border-accent/30 text-accent';
    case 'dream':
      return 'text-[10px] border-teal-500/30 text-teal-400';
    case 'imported':
      return 'text-[10px] border-blue-500/30 text-blue-400';
    default:
      return 'text-[10px] border-border text-text-tertiary';
  }
}

const EXCLUDE_PATTERN_EXAMPLES = ['**/.env*', '**/node_modules/**', '**/*.log'];

const REDACT_RULE_EXAMPLES: Array<RedactRule & { labelKey: TranslationKey }> = [
  {
    labelKey: 'settings.redactExampleEmail',
    name: 'email',
    pattern: '[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\\.[a-zA-Z]{2,}',
    replacement: '[EMAIL]',
  },
  {
    labelKey: 'settings.redactExampleApiKey',
    name: 'api_key',
    pattern: "(?i)(?:api[_-]?key|token|secret)\\s*[=:]\\s*[\"']?([A-Za-z0-9\\-_]{16,})[\"']?",
    replacement: '[REDACTED]',
  },
];

export function DataPrivacySettingsTab({
  storageLocation,
  stats,
  rebuildLoading,
  optimizeLoading,
  ftsProgress,
  privacyConfig,
  newPattern,
  newRule,
  userMemories,
  agentMemories,
  agentMemoryQuery,
  onAgentMemoryQueryChange,
  editingMemoryId,
  editingMemoryDraft,
  memoryLoading,
  agentMemoryLoading,
  newMemory,
  memoryCharLimit,
  saveLoading,
  onRebuild,
  onOptimize,
  onNewPatternChange,
  onAddPattern,
  onRemovePattern,
  onNewRuleChange,
  onAddRule,
  onRemoveRule,
  onEditingMemoryDraftChange,
  onStartEditMemory,
  onCancelEditMemory,
  onUpdateMemory,
  onDeleteMemory,
  onDeleteAgentMemory,
  onNewMemoryChange,
  onAddMemory,
  onSavePrivacy,
}: DataPrivacySettingsTabProps) {
  const { t } = useTranslation();
  const [memoryQuery, setMemoryQuery] = useState('');
  const [pinPreference, setPinPreference] = useState(false);
  const [memoryLimit, setMemoryLimit] = useState(25);
  const query = memoryQuery.trim().toLocaleLowerCase();
  const matchingMemories = userMemories.filter(memory =>
    !query || memory.content.toLocaleLowerCase().includes(query)
  );

  return (
    <>
      <StorageUsageCard />
      {storageLocation}

      <Section
        icon={<Database size={20} />}
        title={t('settings.indexSection')}
        delay={0.05}
        collapsible
        defaultOpen={false}
        summary={stats ? (
          <span className="rounded-full border border-border/60 bg-surface-2 px-2 py-1 text-[11px] text-text-secondary">
            {stats.totalDocuments} {t('settings.totalDocs')}
          </span>
        ) : undefined}
      >
        <div className="mb-3 grid grid-cols-1 gap-3 sm:grid-cols-3">
          <StatCard label={t('settings.totalDocs')} value={stats?.totalDocuments ?? '—'} />
          <StatCard label={t('settings.totalChunks')} value={stats?.totalChunks ?? '—'} />
          <StatCard label={t('settings.ftsEntries')} value={stats?.ftsRows ?? '—'} />
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <Button variant="secondary" size="sm" icon={<RefreshCw size={14} />} loading={rebuildLoading} onClick={onRebuild}>
            {t('settings.rebuildIndex')}
          </Button>
          <Button variant="secondary" size="sm" icon={<Zap size={14} />} loading={optimizeLoading} onClick={onOptimize}>
            {t('settings.optimizeIndex')}
          </Button>
        </div>
        {ftsProgress && (
          <div className="mt-2">
            <div className="flex items-center gap-2 text-xs text-muted">
              <RefreshCw size={12} className="animate-spin" />
              <span>{ftsProgress.operation === 'rebuild-fts' ? t('settings.rebuildingIndex') : t('settings.optimizingIndex')}</span>
            </div>
            <div className="w-full bg-surface-3 rounded h-1 mt-1 overflow-hidden">
              <div className="bg-accent h-1 rounded animate-pulse w-full" />
            </div>
          </div>
        )}
      </Section>

      <Section
        icon={<Shield size={20} />}
        surface="data-privacy"
        title={t('settings.privacySection')}
        delay={0.1}
        collapsible
        defaultOpen={false}
        summary={privacyConfig ? (
          <span className="rounded-full border border-border/60 bg-surface-2 px-2 py-1 text-[11px] text-text-secondary">
            {privacyConfig.excludePatterns.length + privacyConfig.redactPatterns.length} {t('settings.redactRules')}
          </span>
        ) : undefined}
      >
        {privacyConfig && (
          <div className="min-w-0 space-y-3">
            <div>
              <h3 className="mb-2 text-sm font-medium text-text-primary">{t('settings.excludePatterns')}</h3>
              <p className="mb-3 text-xs text-text-tertiary">{t('settings.excludePatternsDesc')}</p>

              <div className="mb-3 rounded-lg border border-border/70 bg-surface-2/50 px-3 py-2.5">
                <p className="text-xs leading-relaxed text-text-secondary">{t('settings.excludePatternGuide')}</p>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {EXCLUDE_PATTERN_EXAMPLES.map((pattern) => (
                    <button
                      key={pattern}
                      type="button"
                      onClick={() => onNewPatternChange(pattern)}
                      className="rounded-md border border-border/70 bg-surface-1 px-2 py-1 font-mono text-[11px] text-text-secondary transition-colors hover:border-accent/50 hover:text-text-primary"
                      aria-label={`${t('settings.excludePatternExampleLabel')} ${pattern}`}
                    >
                      {pattern}
                    </button>
                  ))}
                </div>
              </div>

              {privacyConfig.excludePatterns.length > 0 && (
                <div className="mb-3 flex flex-wrap gap-2">
                  {privacyConfig.excludePatterns.map((pattern, index) => (
                    <Badge key={index} variant="default" className="gap-1.5 pl-2.5 pr-1.5 py-1">
                      <span className="font-mono text-[11px]">{pattern}</span>
                      <button
                        onClick={() => onRemovePattern(index)}
                        className="ml-0.5 rounded hover:bg-surface-4 p-0.5 text-text-tertiary hover:text-danger transition-colors cursor-pointer"
                        aria-label={`${t('common.remove')} ${pattern}`}
                      >
                        <Trash2 size={12} />
                      </button>
                    </Badge>
                  ))}
                </div>
              )}

              <div className="flex gap-2">
                <Input
                  placeholder={t('settings.excludePatternPlaceholder')}
                  value={newPattern}
                  onChange={(event) => onNewPatternChange(event.target.value)}
                  onKeyDown={(event) => { if (event.key === 'Enter') onAddPattern(); }}
                  className="flex-1"
                />
                <Button variant="ghost" size="md" icon={<Plus size={16} />} onClick={onAddPattern} disabled={!newPattern.trim()}>
                  {t('settings.addPattern')}
                </Button>
              </div>
            </div>

            <div>
              <h3 className="mb-2 text-sm font-medium text-text-primary">{t('settings.redactRules')}</h3>
              <p className="mb-3 text-xs text-text-tertiary">{t('settings.redactRulesDesc')}</p>

              <div className="mb-3 rounded-lg border border-border/70 bg-surface-2/50 px-3 py-2.5">
                <p className="text-xs leading-relaxed text-text-secondary">{t('settings.redactRuleGuide')}</p>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {REDACT_RULE_EXAMPLES.map((rule) => (
                    <button
                      key={rule.name}
                      type="button"
                      onClick={() => onNewRuleChange({
                        name: rule.name,
                        pattern: rule.pattern,
                        replacement: rule.replacement,
                      })}
                      className="rounded-md border border-border/70 bg-surface-1 px-2 py-1 text-[11px] text-text-secondary transition-colors hover:border-accent/50 hover:text-text-primary"
                    >
                      {t(rule.labelKey)}
                    </button>
                  ))}
                </div>
              </div>

              {privacyConfig.redactPatterns.length > 0 && (
                <div className="mb-3 overflow-hidden rounded-lg border border-border">
                  <table className="w-full text-sm">
                    <thead>
                      <tr className="border-b border-border bg-surface-2">
                        <th className="px-3 py-2 text-left text-xs font-medium text-text-tertiary">{t('settings.ruleName')}</th>
                        <th className="px-3 py-2 text-left text-xs font-medium text-text-tertiary">{t('settings.rulePattern')}</th>
                        <th className="px-3 py-2 text-left text-xs font-medium text-text-tertiary">{t('settings.ruleReplacement')}</th>
                        <th className="w-10 px-3 py-2" />
                      </tr>
                    </thead>
                    <tbody>
                      {privacyConfig.redactPatterns.map((rule, index) => (
                        <tr key={index} className="border-b border-border last:border-0 hover:bg-surface-2/50 transition-colors">
                          <td className="px-3 py-2 text-text-primary">{rule.name}</td>
                          <td className="px-3 py-2 font-mono text-xs text-text-secondary">{rule.pattern}</td>
                          <td className="px-3 py-2 font-mono text-xs text-text-secondary">{rule.replacement}</td>
                          <td className="px-3 py-2 text-right">
                            <button
                              onClick={() => onRemoveRule(index)}
                              className="rounded p-1 text-text-tertiary hover:text-danger hover:bg-danger/10 transition-colors cursor-pointer"
                              aria-label={`${t('common.delete')} ${rule.name}`}
                            >
                              <Trash2 size={14} />
                            </button>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}

              <div className="grid gap-2 lg:grid-cols-[minmax(0,0.85fr)_minmax(0,1.65fr)_minmax(0,1fr)_auto] lg:items-start">
                <label className="space-y-1">
                  <span className="text-xs font-medium text-text-secondary">{t('settings.ruleName')}</span>
                  <Input
                    placeholder={t('settings.ruleNamePlaceholder')}
                    value={newRule.name}
                    onChange={(event) => onNewRuleChange({ ...newRule, name: event.target.value })}
                  />
                  <span className="block text-[11px] leading-relaxed text-text-tertiary">{t('settings.ruleNameHelp')}</span>
                </label>
                <label className="space-y-1">
                  <span className="text-xs font-medium text-text-secondary">{t('settings.rulePattern')}</span>
                  <Input
                    placeholder={t('settings.rulePatternPlaceholder')}
                    value={newRule.pattern}
                    onChange={(event) => onNewRuleChange({ ...newRule, pattern: event.target.value })}
                  />
                  <span className="block text-[11px] leading-relaxed text-text-tertiary">{t('settings.rulePatternHelp')}</span>
                </label>
                <label className="space-y-1">
                  <span className="text-xs font-medium text-text-secondary">{t('settings.ruleReplacement')}</span>
                  <Input
                    placeholder={t('settings.ruleReplacementPlaceholder')}
                    value={newRule.replacement}
                    onChange={(event) => onNewRuleChange({ ...newRule, replacement: event.target.value })}
                  />
                  <span className="block text-[11px] leading-relaxed text-text-tertiary">{t('settings.ruleReplacementHelp')}</span>
                </label>
                <Button
                  variant="ghost"
                  size="md"
                  icon={<Plus size={16} />}
                  onClick={onAddRule}
                  disabled={!newRule.name.trim() || !newRule.pattern.trim()}
                  className="lg:mt-6"
                >
                  {t('settings.addRule')}
                </Button>
              </div>
            </div>

            <div>
              <h3 className="mb-2 text-sm font-medium text-text-primary">{t('settings.memorySection')}</h3>
              <p className="mb-3 text-xs text-text-tertiary">{t('settings.memoryDescription')}</p>
              <Input
                type="search"
                aria-label={t('settings.memorySection')}
                placeholder={t('nav.search')}
                value={memoryQuery}
                onChange={event => {
                  setMemoryQuery(event.target.value);
                  setMemoryLimit(25);
                }}
              />
              <div className="my-3 max-h-96 space-y-2 overflow-y-auto">
                {matchingMemories.length === 0 && (
                  <div className="rounded-md border border-dashed border-border px-3 py-2 text-xs text-text-tertiary">
                    {t('settings.memoryEmpty')}
                  </div>
                )}
                {matchingMemories.slice(0, memoryLimit).map((memory) => (
                  <div key={memory.id} className="flex items-start gap-2 rounded-md border border-border bg-surface-2 px-3 py-2">
                    {editingMemoryId === memory.id ? (
                      <div className="flex-1 space-y-2">
                        <Input
                          value={editingMemoryDraft}
                          onChange={(event) => onEditingMemoryDraftChange(event.target.value)}
                          maxLength={memoryCharLimit}
                          disabled={memoryLoading}
                          className="w-full"
                        />
                        <div className="flex items-center justify-between gap-2">
                          <p className="text-xs text-text-tertiary">
                            {editingMemoryDraft.length}/{memoryCharLimit}
                          </p>
                          <div className="flex items-center gap-1">
                            <button
                              type="button"
                              onClick={onUpdateMemory}
                              disabled={!editingMemoryDraft.trim() || memoryLoading}
                              className="rounded p-1 text-text-tertiary hover:text-accent hover:bg-accent/10 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
                              aria-label={t('common.save')}
                            >
                              <Save size={14} />
                            </button>
                            <button
                              type="button"
                              onClick={onCancelEditMemory}
                              disabled={memoryLoading}
                              className="rounded p-1 text-text-tertiary hover:text-text-primary hover:bg-surface-3 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
                              aria-label={t('common.cancel')}
                            >
                              <X size={14} />
                            </button>
                          </div>
                        </div>
                      </div>
                    ) : (
                      <>
                        <div className="min-w-0 flex-1">
                          <div className="mb-1 flex flex-wrap items-center gap-1.5">
                            <Badge
                              variant="default"
                              className={memorySourceClass(memory.source)}
                            >
                              {memorySourceLabel(memory.source, t)}
                            </Badge>
                            {memory.pinned && <Badge variant="default">{t('settings.pinnedPreference')}</Badge>}
                            {memory.validUntil && (
                              <span className="text-xs text-text-tertiary">
                                {t('settings.memorySuperseded', { date: memory.validUntil.slice(0, 10) })}
                              </span>
                            )}
                            {memory.originConversationId && memory.originMessageId && (
                              <Link
                                className="text-xs text-accent hover:underline"
                                to={`/chat/${encodeURIComponent(memory.originConversationId)}?message=${encodeURIComponent(memory.originMessageId)}`}
                              >
                                {t('chat.openFullChat')}
                              </Link>
                            )}
                          </div>
                          <p className="text-sm text-text-primary whitespace-pre-wrap" style={{ overflowWrap: 'break-word' }}>
                            {memory.content}
                          </p>
                        </div>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => onStartEditMemory(memory)}
                            disabled={memoryLoading || Boolean(memory.validUntil)}
                            className="mt-0.5 rounded p-1 text-text-tertiary hover:text-accent hover:bg-accent/10 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
                            aria-label={t('common.edit')}
                          >
                            <Pencil size={14} />
                          </button>
                          <button
                            type="button"
                            onClick={() => onDeleteMemory(memory.id)}
                            disabled={memoryLoading}
                            className="mt-0.5 rounded p-1 text-text-tertiary hover:text-danger hover:bg-danger/10 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
                            aria-label={t('common.delete')}
                          >
                            <Trash2 size={14} />
                          </button>
                        </div>
                      </>
                    )}
                  </div>
                ))}
                {matchingMemories.length > memoryLimit && (
                  <Button variant="ghost" size="sm" onClick={() => setMemoryLimit(count => count + 25)}>
                    {t('common.expand')} ({matchingMemories.length - memoryLimit})
                  </Button>
                )}
              </div>

              <div className="flex gap-2">
                <Input
                  placeholder={t('settings.memoryPlaceholder')}
                  value={newMemory}
                  onChange={(event) => onNewMemoryChange(event.target.value)}
                  maxLength={memoryCharLimit}
                  onKeyDown={(event) => { if (event.key === 'Enter' && !event.nativeEvent.isComposing && !memoryLoading) { event.preventDefault(); onAddMemory(pinPreference); } }}
                  className="flex-1"
                />
                <Button variant="ghost" size="md" icon={<Plus size={16} />} onClick={() => onAddMemory(pinPreference)} loading={memoryLoading} disabled={!newMemory.trim()}>
                  {t('settings.addMemory')}
                </Button>
              </div>
              <label className="mt-2 flex items-center gap-2 text-xs text-text-secondary">
                <input type="checkbox" checked={pinPreference} onChange={event => setPinPreference(event.target.checked)} />
                {t('settings.pinPreference')}
              </label>
              <p className="mt-2 text-xs text-text-tertiary">
                {t('settings.memoryCharHelper', { length: String(newMemory.length), limit: String(memoryCharLimit) })}
              </p>
            </div>

            <div>
              <h3 className="mb-2 text-sm font-medium text-text-primary">{t('settings.agentMemorySection')}</h3>
              <p className="mb-3 text-xs text-text-tertiary">{t('settings.agentMemoryDescription')}</p>
              <Input
                type="search"
                aria-label={t('settings.agentMemorySection')}
                placeholder={t('nav.search')}
                value={agentMemoryQuery}
                onChange={event => onAgentMemoryQueryChange(event.target.value)}
              />
              <div className="mt-3 max-h-96 space-y-2 overflow-y-auto">
                {agentMemories.length === 0 && (
                  <div className="rounded-md border border-dashed border-border px-3 py-2 text-xs text-text-tertiary">
                    {t('settings.agentMemoryEmpty')}
                  </div>
                )}
                {agentMemories.map((memory) => (
                  <div key={memory.id} className="flex items-start gap-2 rounded-md border border-border bg-surface-2 px-3 py-2">
                    <div className="min-w-0 flex-1">
                      <div className="mb-1 flex flex-wrap items-center gap-1.5">
                        <p className="truncate text-sm font-medium text-text-primary">{memory.title}</p>
                        <Badge variant="default" className="text-[10px] border-border text-text-tertiary">
                          {Math.round(memory.confidence * 100)}%
                        </Badge>
                        {memory.tags.slice(0, 4).map((tag) => (
                          <Badge key={tag} variant="default" className="text-[10px] border-border text-text-tertiary">
                            {tag}
                          </Badge>
                        ))}
                      </div>
                      <p className="text-sm text-text-secondary whitespace-pre-wrap" style={{ overflowWrap: 'break-word' }}>
                        {memory.content}
                      </p>
                      <p className="mt-1 text-xs text-text-tertiary">
                        {t('settings.agentMemorySource')}: {memory.source}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => onDeleteAgentMemory(memory.id)}
                      disabled={agentMemoryLoading}
                      className="mt-0.5 rounded p-1 text-text-tertiary hover:text-danger hover:bg-danger/10 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
                      aria-label={t('common.delete')}
                    >
                      <Trash2 size={14} />
                    </button>
                  </div>
                ))}
              </div>
            </div>

            <div data-settings-actions className="flex justify-end border-t border-border pt-4">
              <Button variant="primary" size="md" icon={<Save size={16} />} loading={saveLoading} onClick={onSavePrivacy}>
                {t('settings.saveConfig')}
              </Button>
            </div>
          </div>
        )}
      </Section>
    </>
  );
}
