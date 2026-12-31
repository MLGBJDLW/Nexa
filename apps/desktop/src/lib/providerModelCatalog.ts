import type { ProviderModelPreset } from './providerTypes';
import { credentialFingerprint } from './credentialFingerprint';
import { CatalogCache } from './catalogCache';
import {
  attachModelDescriptors,
  inferModelCatalogRegion,
  modelEndpointId,
  normalizeModelEndpointUrl,
  type ModelDescriptor,
  type ModelModality,
} from './modelCatalog';

export interface ProviderModelCatalogEntry extends Omit<ProviderModelPreset, 'descriptor'> {
  aliases?: string[];
  source: 'official' | 'discovered' | 'curated';
  status: 'active' | 'preview' | 'gated' | 'legacy' | 'deprecated' | 'removed';
  recommended: boolean;
  regions: string[];
  lastVerifiedAt: string | null;
  modalities: ModelModality[];
  supportsTools: boolean | null;
  supportsStructuredOutput: boolean | null;
  reasoningEfforts: string[];
}

export interface ProviderModelCatalogSnapshot {
  schemaVersion?: number;
  provider: string;
  baseUrl: string | null;
  endpointId?: string;
  models: ProviderModelCatalogEntry[];
  descriptors?: ModelDescriptor[];
  tombstones?: ModelDescriptor[];
  refreshedAt: string;
  liveDiscoverySucceeded: boolean;
  capabilityProbeSucceeded?: boolean;
  credentialFingerprint?: string;
}

interface StoredProviderModelCatalog {
  version: 2 | 3;
  snapshot: ProviderModelCatalogSnapshot;
}

export const PROVIDER_MODEL_CATALOG_TTL_MS = 24 * 60 * 60 * 1000;
const CACHE_PREFIX = 'nexa-provider-model-catalog-v1:';
// A picker may close before discovery finishes. Own the read here rather
// than in its component, and never store a credential in the map key.
type PickerRead = {
  route: string;
  until: number;
  value?: ProviderModelCatalogSnapshot;
  pending?: Promise<ProviderModelCatalogSnapshot>;
};
const pickerReads = new CatalogCache<PickerRead>(16);
const latestProbe = new Map<string, PickerRead>();
const parsed = new CatalogCache<{ raw: string; snapshot: ProviderModelCatalogSnapshot; until: number }>(8);
const MEMORY_TTL_MS = 120_000;

function rememberCatalog(key: string, raw: string, snapshot: ProviderModelCatalogSnapshot) {
  parsed.delete(key);
  parsed.set(key, { raw, snapshot, until: Date.now() + MEMORY_TTL_MS });
  parsed.settle();
}

export function invalidatePickerReads() {
  latestProbe.clear();
  pickerReads.clear();
  parsed.clear();
}

export function providerModelCatalogCacheKey(
  provider: string,
  baseUrl: string | null | undefined,
  apiKey: string,
): string {
  return `${CACHE_PREFIX}${encodeURIComponent(`${provider.trim().toLowerCase()}::${normalizeModelEndpointUrl(baseUrl)}::${credentialFingerprint(apiKey)}`)}`;
}

export function bindProviderModelCatalogCredential(
  snapshot: ProviderModelCatalogSnapshot,
  apiKey: string,
): ProviderModelCatalogSnapshot {
  return { ...snapshot, credentialFingerprint: credentialFingerprint(apiKey) };
}

export function catalogMatchesProvider(
  snapshot: ProviderModelCatalogSnapshot,
  provider: string,
  baseUrl: string | null | undefined,
  apiKey: string,
): boolean {
  return snapshot.provider.trim().toLowerCase() === provider.trim().toLowerCase()
    && normalizeModelEndpointUrl(snapshot.baseUrl) === normalizeModelEndpointUrl(baseUrl)
    && snapshot.credentialFingerprint === credentialFingerprint(apiKey);
}

export function isProviderModelCatalogStale(
  snapshot: ProviderModelCatalogSnapshot,
  now = Date.now(),
): boolean {
  const refreshedAt = Date.parse(snapshot.refreshedAt);
  return !Number.isFinite(refreshedAt) || now - refreshedAt > PROVIDER_MODEL_CATALOG_TTL_MS;
}

export function loadProviderModelCatalog(
  provider: string,
  baseUrl: string | null | undefined,
  apiKey: string,
  storage?: Pick<Storage, 'getItem'>,
): ProviderModelCatalogSnapshot | null {
  try {
    const key = providerModelCatalogCacheKey(provider, baseUrl, apiKey);
    const raw = (storage ?? localStorage).getItem(key);
    if (!raw) return null;
    const previous = parsed.get(key);
    if (previous?.raw === raw) return previous.snapshot;
    const stored = JSON.parse(raw) as Partial<StoredProviderModelCatalog>;
    const snapshot = stored.version === 2 || stored.version === 3 ? stored.snapshot : null;
    if (!snapshot || !Array.isArray(snapshot.models) || !catalogMatchesProvider(snapshot, provider, baseUrl, apiKey)) {
      return null;
    }
    rememberCatalog(key, raw, snapshot);
    return snapshot;
  } catch {
    return null;
  }
}

export function saveProviderModelCatalog(
  snapshot: ProviderModelCatalogSnapshot,
  apiKey: string,
  storage?: Pick<Storage, 'setItem'>,
): void {
  const key = providerModelCatalogCacheKey(snapshot.provider, snapshot.baseUrl, apiKey);
  // A manual test/refresh supersedes any older automatic reads.
  latestProbe.delete(key);
  for (const [probe, read] of pickerReads) if (read.route === key) pickerReads.delete(probe);
  persistCatalog(key, bindProviderModelCatalogCredential(snapshot, apiKey), storage);
}

function persistCatalog(
  key: string,
  snapshot: ProviderModelCatalogSnapshot,
  storage?: Pick<Storage, 'setItem'>,
) {
  try {
    const raw = JSON.stringify({ version: 3, snapshot } satisfies StoredProviderModelCatalog);
    (storage ?? localStorage).setItem(key, raw);
    // The picker already has the immutable, credential-bound object. A
    // subsequent read still compares storage bytes for cross-window updates.
    rememberCatalog(key, raw, snapshot);
  } catch {
    // A fresh in-memory catalog remains usable even when browser storage is
    // unavailable or full.
  }
}

/** Cloud inventories use the persisted TTL. Local runtimes are mutable,
 * and Ollama negotiates capabilities for the selected model separately. */
export function readPickerCatalog(
  account: { provider: string; baseUrl: string | null; apiKey: string; model: string },
  fetchCatalog: () => Promise<ProviderModelCatalogSnapshot>,
  force = false,
): Promise<ProviderModelCatalogSnapshot> {
  const { provider, baseUrl, apiKey, model } = account;
  const route = providerModelCatalogCacheKey(provider, baseUrl, apiKey);
  const key = route + '\n' + (provider === 'ollama' ? model : '');
  const current = pickerReads.get(key);
  const local = ['ollama', 'strata', 'lm_studio'].includes(provider);
  if (current?.pending) return current.pending;
  if (!force && current && current.until > Date.now()) {
    return current.value ? Promise.resolve(current.value) : Promise.reject(new Error('Model discovery unavailable'));
  }
  if (!force && !local) {
    const stored = loadProviderModelCatalog(provider, baseUrl, apiKey);
    if (stored?.liveDiscoverySucceeded && !isProviderModelCatalogStale(stored)) return Promise.resolve(stored);
  }
  const entry: PickerRead = { route, until: 0 };
  const request = fetchCatalog().then(snapshot => {
    if (pickerReads.get(key) !== entry || !snapshot?.liveDiscoverySucceeded || !Array.isArray(snapshot.models)) {
      throw new Error('Model discovery unavailable');
    }
    const bound = bindProviderModelCatalogCredential(snapshot, apiKey);
    if (!catalogMatchesProvider(bound, provider, baseUrl, apiKey)) throw new Error('Model connection changed');
    entry.value = bound;
    entry.until = Date.now() + (local ? 10_000 : MEMORY_TTL_MS);
    // A slow previous model can finish last. Only the latest probe can
    // update the shared persisted inventory for this endpoint.
    if (latestProbe.get(route) === entry) persistCatalog(route, bound);
    return bound;
  }).finally(() => {
    if (!entry.value) entry.until = Date.now() + 15_000;
    entry.pending = undefined;
    if (latestProbe.get(route) === entry) latestProbe.delete(route);
    pickerReads.settle();
  });
  entry.pending = request;
  pickerReads.set(key, entry);
  latestProbe.set(route, entry);
  return request;
}

export function projectSnapshotModels(
  snapshot: ProviderModelCatalogSnapshot,
): ProviderModelPreset[] {
  if (snapshot.descriptors?.length) {
    const byId = new Map(snapshot.models.map(model => [model.id.trim().toLowerCase(), model]));
    return snapshot.descriptors.filter(descriptor => descriptor.lifecycle !== 'removed').map((descriptor) => {
      const legacy = byId.get(descriptor.id.trim().toLowerCase());
      const serviceTiers = descriptor.capabilities.serviceTiers ?? legacy?.capabilities?.serviceTiers;
      const serviceTiersUntil = descriptor.capabilities.serviceTiersUntil ?? legacy?.capabilities?.serviceTiersUntil;
      return {
        ...legacy,
        capabilities: { ...legacy?.capabilities, ...(serviceTiers ? {serviceTiers, serviceTiersUntil} : {}),
          ...(descriptor.capabilities.reasoning !== undefined ? {reasoning: descriptor.capabilities.reasoning} : {}) },
        id: descriptor.id,
        name: legacy?.name ?? descriptor.displayName,
        recommended: descriptor.recommended,
        source: descriptor.source,
        status: descriptor.lifecycle,
        regions: descriptor.regions,
        lastVerifiedAt: descriptor.lastVerifiedAt,
        modalities: [...new Set([...descriptor.inputModalities, ...descriptor.outputModalities])],
        supportsTools: descriptor.capabilities.toolCalling ?? null,
        supportsStructuredOutput: descriptor.capabilities.structuredOutput ?? null,
        reasoningEfforts: descriptor.capabilities.reasoning?.effortLevels ?? [],
        descriptor: { ...descriptor, aliases: descriptor.aliases ?? [] },
      };
    });
  }

  const endpointId = snapshot.endpointId ?? modelEndpointId('text', snapshot.provider);
  return attachModelDescriptors(snapshot.models.filter(model => model.status !== 'removed'), {
    surface: 'text',
    providerId: snapshot.provider,
    endpointId,
    region: inferModelCatalogRegion(snapshot.baseUrl),
    apiStyle: 'openai_chat',
  }) as ProviderModelPreset[];
}
