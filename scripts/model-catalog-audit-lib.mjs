import { isChatModelId } from '../shared/chat-model-ids.mjs';

function normalizedValues(values) {
  return [...new Set((Array.isArray(values) ? values : [])
    .map((value) => String(value).trim().toLowerCase())
    .filter(Boolean))].sort();
}

function stringArray(value) {
  return Array.isArray(value) && value.every(item => typeof item === 'string') ? value : undefined;
}

/** Video presets carry operation contracts under their own public schema. */
export function normalizeCatalogModel(surface, model) {
  if (surface !== 'video') return model;
  const status = {
    ga: 'active', preview: 'preview', deprecated: 'deprecated', retired: 'removed',
    unverified: 'gated', contract_pending: 'gated',
  }[model.releaseStatus];
  return { ...model, id: model.modelId, name: model.displayName, ...(status ? { status } : {}) };
}

function liveLifecycle(model) {
  const explicit = String(model?.lifecycle ?? model?.status ?? '').trim().toLowerCase();
  if (explicit) return explicit;
  return model?.deprecated === true || model?.expiration_date ? 'deprecated' : null;
}

export function compareCapabilities(curated, discovered) {
  if (!discovered || typeof discovered !== 'object') return [];
  return Object.entries(discovered).flatMap(([key, value]) => {
    // `reasoning: null` is an explicit withdrawal derived from a complete
    // supported-parameter list; absent fields still mean unknown.
    if (value == null) return key === 'reasoning' && value === null && curated?.[key] != null ? [key] : [];
    if (!curated || !Object.hasOwn(curated, key) || curated[key] == null) {
      if (value === false || (Array.isArray(value) && !value.length)) return [];
      return [key];
    }
    if (value && typeof value === 'object' && !Array.isArray(value)) {
      return compareCapabilities(curated[key], value).map(field => `${key}.${field}`);
    }
    if (Array.isArray(value)) {
      return JSON.stringify(normalizedValues(curated[key])) === JSON.stringify(normalizedValues(value)) ? [] : [key];
    }
    return JSON.stringify(curated[key]) === JSON.stringify(value) ? [] : [key];
  }).sort();
}

/** Compare one endpoint/credential snapshot without crossing identity scopes. */
export function compareEndpointModels(endpoint, liveModels) {
  const curatedById = new Map(endpoint.models.map((model) => [model.id, model]));
  const selectionIds = model => [model.id, model.discoveryId, ...(Array.isArray(model.aliases) ? model.aliases : [])]
    .filter(Boolean).map(id => String(id).trim().toLowerCase());
  const knownIds = new Set(endpoint.models.flatMap(selectionIds));
  const liveSelections = new Map();
  const liveById = new Map();
  const newIdSet = new Set();
  for (const live of Array.isArray(liveModels) ? liveModels : []) {
    if (typeof live?.id !== 'string' || !live.id.trim()) continue;
    const id = live.id.trim().toLowerCase();
    liveSelections.set(id, live);
    if (!knownIds.has(id)) {
      newIdSet.add(live.id);
    }
  }
  // Multiple supported wire aliases can resolve to one discovery ID. Match
  // each selection independently instead of losing aliases to a Map collision.
  for (const curated of endpoint.models) {
    const live = selectionIds(curated).map(id => liveSelections.get(id)).find(Boolean);
    if (live) liveById.set(curated.id, live);
  }
  const newIds = [...newIdSet].sort();
  const missingIds = [...curatedById.keys()].filter((id) => !liveById.has(id)).sort();
  const capabilityChanged = [];
  const lifecycleChanged = [];
  const expirationChanged = [];
  const regionChanged = [];
  const limitChanged = [];
  const modalityChanged = [];
  const parameterChanged = [];

  for (const [id, curated] of curatedById) {
    const live = liveById.get(id);
    if (!live) continue;
    const changed = compareCapabilities(curated.capabilities, live.capabilities);
    if (changed.length) capabilityChanged.push({ id, fields: changed });
    const limits = compareCapabilities(curated.limits, live.limits);
    if (limits.length) limitChanged.push({ id, fields: limits });
    const modalities = ['inputModalities', 'outputModalities'].filter(field =>
      Array.isArray(curated[field]) && Array.isArray(live[field])
      && JSON.stringify(normalizedValues(curated[field])) !== JSON.stringify(normalizedValues(live[field])));
    if (modalities.length) modalityChanged.push({ id, fields: modalities });
    if (Array.isArray(live.supportedParameters)
      && JSON.stringify(normalizedValues(curated.supportedParameters)) !== JSON.stringify(normalizedValues(live.supportedParameters))) {
      parameterChanged.push({ id, curated: curated.supportedParameters ?? null, discovered: live.supportedParameters });
    }
    const lifecycle = liveLifecycle(live);
    if (lifecycle && lifecycle !== curated.lifecycle) {
      lifecycleChanged.push({ id, curated: curated.lifecycle, discovered: lifecycle });
    }
    // Explicit null withdraws an announced expiration; omission remains unknown.
    // Report the change for review without inferring an active lifecycle.
    if (Object.hasOwn(live, 'expiration_date')
      && (live.expiration_date === null || (typeof live.expiration_date === 'string' && live.expiration_date.length > 0))
      && live.expiration_date !== (curated.deprecationDate ?? null)) {
      expirationChanged.push({ id, curated: curated.deprecationDate ?? null, discovered: live.expiration_date });
    }
    if (Array.isArray(live.regions)) {
      const curatedRegions = normalizedValues(curated.regions);
      const discoveredRegions = normalizedValues(live.regions);
      if (JSON.stringify(curatedRegions) !== JSON.stringify(discoveredRegions)) {
        regionChanged.push({ id, curated: curatedRegions, discovered: discoveredRegions });
      }
    }
  }

  return { newIds, missingIds, capabilityChanged, lifecycleChanged, expirationChanged, regionChanged, limitChanged, modalityChanged, parameterChanged };
}

/** Project explicit catalog evidence only; absent metadata is not a negative. */
export function normalizeDiscoveredModel(endpointId, model) {
  const surface = endpointId.split(':')[0];
  const deepseek = endpointId === 'text:deepseek';
  const context = deepseek ? model.context_window : model.context_length;
  const output = deepseek ? model.max_output_tokens : model.top_provider?.max_completion_tokens;
  const advertised = deepseek ? model.effort && {
    supported_efforts: stringArray(model.effort.supported_levels),
    default_effort: model.effort.default_level,
  } : model.reasoning;
  const parameters = stringArray(model.supported_parameters);
  const inputModalities = stringArray(model.architecture?.input_modalities ?? model.input_modalities);
  const outputModalities = stringArray(model.architecture?.output_modalities ?? model.output_modalities)
    ?.map(value => value === 'embeddings' ? 'embedding' : value);
  const reasoningParameters = parameters?.some(parameter =>
    parameter.startsWith('reasoning') || ['include_reasoning', 'thinking', 'thinking_budget'].includes(parameter));
  const reasoningEvidence = advertised?.mandatory === true || advertised?.supports_max_tokens === true
    || stringArray(advertised?.supported_efforts)?.length > 0
    || (parameters == null && (typeof advertised?.default_enabled === 'boolean' || typeof advertised?.default_effort === 'string'));
  const reasoningUnsupported = parameters && !reasoningParameters && !reasoningEvidence;
  const reasoning = (reasoningParameters || reasoningEvidence) && advertised && typeof advertised === 'object' && !Array.isArray(advertised) ? {
    ...(typeof advertised.mandatory === 'boolean' ? { mode: advertised.mandatory ? 'always' : 'optional' } : {}),
    ...(typeof advertised.default_enabled === 'boolean' ? { defaultEnabled: advertised.default_enabled }
      : advertised.mandatory === true ? { defaultEnabled: true } : {}),
    ...(Array.isArray(advertised.supported_efforts) ? { effortLevels: normalizedValues(advertised.supported_efforts) } : {}),
    ...(typeof advertised.default_effort === 'string' ? { defaultEffort: advertised.default_effort } : {}),
    ...(typeof advertised.supports_max_tokens === 'boolean' ? { thinkingBudget: { enabled: advertised.supports_max_tokens } } : {}),
  } : reasoningUnsupported ? null : undefined;
  return {
    ...model,
    id: endpointId === 'embedding:jina' ? model.id?.replace(/^jina-ai\//, '') : model.id,
    ...(endpointId === 'text:openai' && typeof model.shutdown_date === 'string'
      && /^\d{4}-\d{2}-\d{2}$/.test(model.shutdown_date)
      && Number.isFinite(Date.parse(model.shutdown_date))
      && new Date(model.shutdown_date).toISOString().startsWith(model.shutdown_date)
      ? { expiration_date: model.shutdown_date, lifecycle: model.shutdown_date < new Date().toISOString().slice(0, 10) ? 'removed' : 'deprecated' } : {}),
    ...(inputModalities ? { inputModalities } : {}),
    ...(outputModalities ? { outputModalities } : {}),
    ...(parameters ? { supportedParameters: parameters } : {}),
    capabilities: {
      ...(model.capabilities ?? {}),
      ...(parameters ? {
        toolCalling: parameters.includes('tools'),
        structuredOutput: parameters.includes('structured_outputs')
          || (endpointId !== 'text:openrouter' && parameters.includes('response_format')),
      } : {}),
      ...(inputModalities ? { vision: inputModalities.includes('image'), audioInput: inputModalities.includes('audio'), videoInput: inputModalities.includes('video') } : {}),
      ...(reasoning !== undefined ? { reasoning } : {}),
    },
    limits: {
      ...(model.limits ?? {}),
      ...(Number.isSafeInteger(context) && context > 0 ? { contextTokens: context } : {}),
      ...(surface === 'text' && Number.isSafeInteger(output) && output > 0 ? { maxOutputTokens: output } : {}),
    },
  };
}

/** Gemini model-list methods identify the operation, not just the vendor. */
export function googleCatalogMethod(endpoint) {
  return { text: 'generateContent', embedding: 'embedContent' }[endpoint.endpointId.split(':')[0]] ?? null;
}

/** Mistral publishes file and realtime transcription as separate model capabilities. */
export function mistralCatalogCapability(endpoint) {
  const [base, provider, capability] = {
    'text:mistral': ['https://api.mistral.ai/v1', 'open_ai', 'completion_chat'],
    'speech_to_text:mistral': ['https://api.mistral.ai/v1', 'mistral', 'audio_transcription'],
    'speech_to_text:mistral-realtime': ['https://api.mistral.ai/v1/audio/transcriptions/realtime', 'mistral', 'audio_transcription_realtime'],
    'text_to_speech:mistral': ['https://api.mistral.ai/v1', 'mistral', 'audio_speech'],
  }[endpoint.endpointId] ?? [];
  if (endpoint.baseUrl !== base || endpoint.provider !== provider) return null;
  return capability ?? null;
}

export function normalizeMistralCatalog(capability, rows) {
  if (rows.some(row => typeof row?.id !== 'string' || !row.id.trim()
    || !row.capabilities || typeof row.capabilities !== 'object' || Array.isArray(row.capabilities)
    || (row.capabilities[capability] !== undefined && typeof row.capabilities[capability] !== 'boolean'))) {
    throw new Error('invalid_catalog');
  }
  return rows.filter(row => row.capabilities[capability] === true).map(row => {
    const { capabilities, ...model } = row;
    if (capability !== 'completion_chat') return model;
    return {
      ...model,
      context_length: model.max_context_length,
      capabilities: {
        ...(typeof capabilities.vision === 'boolean' ? { vision: capabilities.vision } : {}),
        ...(typeof capabilities.function_calling === 'boolean' ? { toolCalling: capabilities.function_calling } : {}),
      },
    };
  });
}

// SiliconFlow returns ordinary model IDs. The authenticated query identifies the operation.
export function siliconFlowCatalogSubtype(endpoint) {
  const [surface, preset] = endpoint.endpointId.split(':');
  const expectedBaseUrl = {
    siliconflow: 'https://api.siliconflow.cn/v1',
    'siliconflow-cn': 'https://api.siliconflow.cn/v1',
    'siliconflow-international': 'https://api.siliconflow.com/v1',
  }[preset];
  if (endpoint.provider !== 'siliconflow' || !expectedBaseUrl || endpoint.baseUrl !== expectedBaseUrl) return null;
  return { text: 'chat', embedding: 'embedding', speech_to_text: 'speech-to-text' }[surface] ?? null;
}

/** Untyped OpenAI-compatible /models inventories do not identify operations. */
export function supportsCatalogOperation(endpoint, operationSpecific) {
  const surface = endpoint.endpointId.split(':')[0];
  if (surface === 'text' || operationSpecific) return true;
  if (endpoint.endpointId === 'embedding:baidu-qianfan' && endpoint.baseUrl === 'https://qianfan.baidubce.com/v2') return true;
  return surface === 'embedding' && endpoint.provider === 'google'
    && endpoint.baseUrl?.includes('generativelanguage.googleapis.com');
}

export function normalizeGoogleCatalog(endpoint, rows) {
  const surface = endpoint.endpointId.split(':')[0];
  const method = googleCatalogMethod(endpoint);
  // generateContent alone is not authoritative evidence of image or speech
  // output. Those operation catalogs require their own discovery contract.
  if (!method) return null;
  return rows.filter(model => stringArray(model.supportedGenerationMethods)?.includes(method))
    .map(model => ({
      ...model,
      id: String(model.name ?? model.id).replace(/^models\//, ''),
      ...(Number.isSafeInteger(model.inputTokenLimit) && model.inputTokenLimit > 0 ? { context_length: model.inputTokenLimit } : {}),
      ...(Number.isSafeInteger(model.outputTokenLimit) && model.outputTokenLimit > 0 ? { top_provider: { max_completion_tokens: model.outputTokenLimit } } : {}),
      ...(surface === 'embedding' ? { output_modalities: ['embeddings'] } : {}),
    }));
}

// A Friendli deprecation notice is advisory. An explicit null withdraws the
// notice, while an omitted or malformed timestamp gives us no new evidence.
function friendliDeprecation(value) {
  if (value === null) return { expiration_date: null };
  if (typeof value !== 'string' || !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z$/.test(value)) return {};
  const day = value.slice(0, 10);
  const date = new Date(value);
  return Number.isFinite(date.getTime()) && date.toISOString().startsWith(day) ? { expiration_date: day } : {};
}

/** Gateways discover the rest of the chat picker from their live catalog. */
export function normalizeGatewayChatCatalog(endpointId, rows) {
  if (endpointId === 'text:vercel-ai-gateway') {
    return rows.filter(row => row.type === 'language' && isChatModelId(row.id ?? '', 'vercel-ai-gateway')).map(row => ({
      ...row,
      context_length: row.context_window,
      top_provider: { max_completion_tokens: row.max_tokens },
      input_modalities: stringArray(row.modalities?.input)?.map(input => input === 'pdf' ? 'file' : input),
      output_modalities: row.modalities?.output,
      reasoning: { supported_efforts: row.reasoning_options?.find(option => option.type === 'effort')?.values },
    }));
  }
  if (endpointId === 'text:qiniu-ai') {
    return rows.filter(row => row.service_status === 'available').map(row => ({
      ...row,
      top_provider: { max_completion_tokens: row.max_tokens },
    }));
  }
  if (endpointId === 'text:friendli') {
    return rows.filter(row => row.mode === 'chat').map(row => ({
      ...row,
      ...friendliDeprecation(row.deprecation_date),
      top_provider: { max_completion_tokens: row.max_completion_tokens },
      capabilities: {
        toolCalling: row.functionality?.tool_call,
        structuredOutput: row.functionality?.structured_output,
      },
    }));
  }
  if (endpointId === 'text:zenmux') {
    return rows.filter(row => row.output_modalities?.includes('text')).map(row => ({
      ...row,
      top_provider: { max_completion_tokens: row.max_tokens },
      // A support flag identifies a reasoning model without declaring any controls.
      ...(typeof row.capabilities?.reasoning === 'boolean' ? {
        capabilities: { ...row.capabilities, reasoning: row.capabilities.reasoning ? {} : null },
      } : {}),
    }));
  }
  return rows;
}

/** New IDs are review candidates, not automatic support or retirement claims. */
export function compareCatalogInventory(endpoint, rows) {
  const surface = endpoint.endpointId.split(':')[0];
  const subtype = siliconFlowCatalogSubtype(endpoint);
  if (subtype && rows.some(model => typeof model?.id !== 'string' || !model.id.trim()
    || (model.sub_type != null && model.sub_type !== subtype))) {
    throw new Error('invalid_catalog');
  }
  const expectedModality = { text: 'text', image: 'image', embedding: 'embeddings', decision: 'decisions', video: 'video', speech_to_text: 'transcription', text_to_speech: 'speech' }[surface];
  const live = rows.filter(model => {
    // ColBERT emits token-level multi-vectors; Nexa's embedding operation
    // consumes one dense vector per input. Catalog presence cannot bridge it.
    if (endpoint.endpointId === 'embedding:jina' && model.id?.replace(/^jina-ai\//, '') === 'jina-colbert-v2') return false;
    const outputs = stringArray(model.architecture?.output_modalities ?? model.output_modalities);
    if (endpoint.endpointId === 'embedding:baidu-qianfan') {
      // Qianfan mixes every operation in /models. Only text embeddings can be indexed.
      const inputs = stringArray(model.architecture?.input_modalities);
      const compatibleOutput = !outputs || outputs.some(value => ['embedding', 'embeddings'].includes(value));
      return model.type === 'embeddings' && compatibleOutput && (!inputs || inputs.includes('text'));
    }
    if (surface !== 'text' && !outputs && !endpoint.operationSpecific) return false;
    if (outputs && !outputs.includes(expectedModality)) return false;
    if (surface === 'text' && (!isChatModelId(model.id ?? '')
      || (stringArray(model.architecture?.input_modalities ?? model.input_modalities)?.includes('text') === false)
      || (Array.isArray(model.endpoints) && !model.endpoints.includes('/api/v1/chat/completions')))) return false;
    return true;
  }).map(model => normalizeDiscoveredModel(endpoint.endpointId, model));
  const active = endpoint.models.filter(model => model.lifecycle !== 'removed');
  const comparison = compareEndpointModels({ ...endpoint, models: active }, live);
  if (surface === 'embedding') {
    // The current embedding adapter deliberately sends text only. Extra vendor
    // input types do not change its wire contract; withdrawals still matter.
    const liveById = new Map(live.map(model => [model.id.toLowerCase(), model]));
    comparison.capabilityChanged = comparison.capabilityChanged.map(change => ({
      ...change,
      fields: change.fields.filter(field => !['vision', 'audioInput', 'videoInput'].includes(field)
        || liveById.get(change.id.toLowerCase())?.capabilities[field] === false),
    })).filter(change => change.fields.length);
    comparison.modalityChanged = comparison.modalityChanged.map(change => ({
      ...change,
      fields: change.fields.filter(field => field !== 'inputModalities'
        || !liveById.get(change.id.toLowerCase())?.inputModalities?.includes('text')),
    })).filter(change => change.fields.length);
  }
  // A returning exact route needs review. A historical alias alone does not
  // establish that the saved route works again.
  const retiredIds = new Set(endpoint.models.filter(model => model.lifecycle === 'removed').map(model => model.id.toLowerCase()));
  const listedIds = new Set(live
    .filter(model => typeof model.id === 'string' && !['deprecated', 'removed', 'retired'].includes(liveLifecycle(model)))
    .map(model => model.id.toLowerCase()));
  comparison.relistedIds = comparison.newIds.filter(id => retiredIds.has(id.toLowerCase()) && listedIds.has(id.toLowerCase()));
  const known = new Set(endpoint.models.flatMap(model => [model.id, model.discoveryId, ...(model.aliases ?? [])])
    .filter(Boolean).map(id => id.toLowerCase()));
  comparison.newIds = comparison.newIds.filter(id => !known.has(id.toLowerCase()));
  if (['text:vercel-ai-gateway', 'text:qiniu-ai', 'text:friendli', 'text:zenmux'].includes(endpoint.endpointId)) {
    comparison.dynamicallyDiscoveredCount = comparison.newIds.length;
    comparison.newIds = [];
  }
  return comparison;
}

/** Deepgram v1 lists separate voices and many per-language/per-version ASR rows.
 * Keep only streaming Nova 2+ and Aura. Flux uses the independent v2 API. */
export function deepgramCatalogRows(payload) {
  const { stt, tts } = payload ?? {};
  const valid = row => typeof row?.canonical_name === 'string' && row.canonical_name.trim();
  if (!Array.isArray(stt) || !Array.isArray(tts)
    || stt.some(row => !valid(row) || typeof row.streaming !== 'boolean')
    || tts.some(row => !valid(row))) throw new Error('invalid_catalog');
  const nova = stt.filter(row => row.streaming && /^nova-(?:[2-9]|\d{2,})(?:-|$)/.test(row.canonical_name));
  const aura = tts.filter(row => row.canonical_name.startsWith('aura-'));
  if (!nova.length || !aura.length) throw new Error('incomplete_catalog');
  const project = (rows, operation) => [...new Set(rows.map(row => row.canonical_name))]
    .map(id => ({ id, operation }));
  return [...project(nova, 'speech_to_text'), ...project(aura, 'text_to_speech')];
}

/** Follow catalog-owned pagination under one deadline and origin boundary. */
export async function fetchCatalogPages(initialUrl, { headers, fetchImpl = fetch, readPage } = {}) {
  const origin = new URL(initialUrl).origin;
  const seen = new Set();
  const rows = [];
  const signal = AbortSignal.timeout(15_000);
  let url = initialUrl;
  let total = null;
  while (url) {
    const parsed = new URL(url);
    if (parsed.origin !== origin || parsed.username || parsed.password || seen.has(parsed.href)) throw new Error('invalid_pagination');
    seen.add(parsed.href);
    const response = await fetchImpl(parsed.href, { headers, signal, redirect: 'error' });
    if (!response.ok) throw new Error(`http_${response.status}`);
    const payload = await response.json();
    const page = readPage ? readPage(payload) : payload?.data ?? payload?.models;
    if (!Array.isArray(page) || page.some(model => typeof (model?.id ?? model?.name) !== 'string')) throw new Error('invalid_catalog');
    rows.push(...page);
    if (Number.isInteger(payload.total_count)) total = payload.total_count;
    const next = payload.links?.next;
    if (next) url = new URL(next, parsed).href;
    else if (payload.nextPageToken) {
      parsed.searchParams.set('pageToken', payload.nextPageToken);
      url = parsed.href;
    } else if (payload.has_more) {
      if (!payload.last_id) throw new Error('invalid_pagination');
      parsed.searchParams.set('after_id', payload.last_id);
      url = parsed.href;
    } else url = null;
  }
  if (total != null && rows.length < total) throw new Error('incomplete_catalog');
  return rows;
}

export function driftDetected(comparison) {
  return ['newIds', 'relistedIds', 'missingIds', 'capabilityChanged', 'lifecycleChanged', 'expirationChanged', 'regionChanged', 'limitChanged', 'modalityChanged', 'parameterChanged']
    .some(field => comparison[field]?.length > 0);
}

/** Voices, formats and text limits reported by each routed speech backend. */
export function summarizeSpeechInventory(rows) {
  const speech = row => (Array.isArray(row?.output_modalities) ? row.output_modalities : [])
    .find(modality => modality?.type === 'speech');
  const values = item => item?.type === 'enum' ? stringArray(item.values) : undefined;
  const textLimit = row => (Array.isArray(row?.input_modalities) ? row.input_modalities : [])
    .find(modality => modality?.type === 'text')?.max_characters;
  const capabilities = output => ({
    ...(values(output?.supported_parameters?.voice) ? { voices: [...new Set(output.supported_parameters.voice.values)] } : {}),
    ...(values(output?.supported_parameters?.response_format) ? { formats: [...new Set(output.supported_parameters.response_format.values)] } : {}),
  });
  return rows.flatMap(row => {
    const output = speech(row);
    if (!output || typeof row?.id !== 'string' || !row.id.trim()) return [];
    const backends = Array.isArray(row.endpoints) ? row.endpoints : [];
    const endpoints = backends.flatMap(endpoint => {
      const provider = endpoint?.provider_slug;
      const endpointOutput = speech(endpoint);
      return typeof provider === 'string' && provider && endpointOutput
        ? [{ provider, ...capabilities(endpointOutput) }] : [];
    });
    // A single backend's ceiling is unsafe as a limit for an entire route.
    const limit = textLimit(row);
    const agreed = Number.isSafeInteger(limit) && limit > 0 && backends.length > 0
      && backends.every(endpoint => textLimit(endpoint) === limit);
    return [{ id: row.id, ...capabilities(output), ...(agreed ? { maxInputCharacters: limit } : {}), endpoints }];
  });
}

/** A general audio listing needs the model's exact speech operation and modalities. */
export function summarizeAudioOperationModels(rows, surface, speechModels = []) {
  const transcription = surface === 'speech_to_text';
  const limits = new Map(speechModels.map(model => [model.id, model.maxInputCharacters]));
  const path = transcription ? '/api/v1/audio/transcriptions' : '/api/v1/audio/speech';
  const models = rows.flatMap(row => {
    const inputs = row?.architecture?.input_modalities;
    const outputs = row?.architecture?.output_modalities;
    return typeof row?.id === 'string' && row.id.trim()
      && Array.isArray(inputs) && inputs.includes(transcription ? 'audio' : 'text')
      && Array.isArray(outputs) && outputs.includes(transcription ? 'transcription' : 'speech')
      && Array.isArray(row.endpoints) && row.endpoints.includes(path)
      ? [{
        id: row.id,
        ...(Object.hasOwn(row, 'expiration_date') ? { expiration_date: row.expiration_date } : {}),
        ...(!transcription && limits.get(row.id) ? { limits: { maxInputCharacters: limits.get(row.id) } } : {}),
      }] : [];
  });
  if (rows.length && !models.length) throw new Error('invalid_catalog');
  return models;
}
