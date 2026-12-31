// /models on a chat endpoint cannot prove a region-specific, bidirectional audio session.
const validText = value => typeof value === 'string' && value.length > 0 && value === value.trim();
function validDate(value) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const date = new Date(value + 'T00:00:00Z');
  return Number.isFinite(date.valueOf()) && date.toISOString().slice(0, 10) === value;
}

export function inspectDuplexCatalog(catalog, chatPresets) {
  const errors = [];
  const protocols = new Set();
  const routes = [];
  const profiles = catalog.profiles ?? {};
  const voices = catalog.voiceSets ?? {};
  if (catalog.schemaVersion !== 1 || !Array.isArray(catalog.protocols) || !catalog.protocols.length) {
    errors.push('Missing duplex catalog version or routes');
  }
  if (!validDate(catalog.reviewedAt)) errors.push('Missing or invalid duplex review date');
  for (const [name, values] of Object.entries(voices)) {
    if (!Array.isArray(values) || !values.every(validText) || new Set(values).size !== values.length) {
      errors.push('Invalid duplex voice set ' + name);
    }
  }
  for (const [name, profile] of Object.entries(profiles)) {
    const presets = voices[profile.voiceSet];
    if (!validText(profile.wire) || !Array.isArray(presets)
        || (profile.defaultVoice && !presets.includes(profile.defaultVoice))
        || ['frames', 'customVoice', 'functionTools', 'delegation'].some(key => typeof profile[key] !== 'boolean')) {
      errors.push('Invalid duplex profile ' + name);
    }
  }

  for (const route of Array.isArray(catalog.protocols) ? catalog.protocols : []) {
    const fail = reason => errors.push(route.id + ': ' + reason);
    if (!validText(route.id) || protocols.has(route.id)) fail('duplicate or missing live protocol');
    protocols.add(route.id);
    if (![route.name, route.provider, route.accountLabel].every(validText) || !route.documentationRef?.startsWith('https://')) {
      fail('missing identity or reference');
    }
    if (route.preset && !chatPresets.some(preset => preset.id === route.preset)) {
      fail('unknown linked account preset ' + route.preset);
    }
    const bases = route.accountBases ?? [];
    const router = route.id === 'openRouterRealtime';
    const routerBase = 'https://openrouter.ai/api/v1';
    if (router && (route.provider !== 'openrouter' || route.preset !== 'openrouter' ||
        bases.length !== 1 || bases[0] !== routerBase)) fail('invalid OpenRouter account');
    if (new Set(bases).size !== bases.length || bases.some(base =>
        !(router && base === routerBase) && !/^https:\/\/[a-z0-9.-]+\/v1$/.test(base))) {
      fail('invalid or duplicate account origin');
    }
    const models = route.models ?? [];
    const ids = new Set(models.map(model => model.id));
    if (ids.size !== models.length || !ids.has(route.defaultModel)) fail('duplicate model or missing default');
    if (route.workspaceDefaultModel !== undefined) {
      const preferred = models.find(model => model.id === route.workspaceDefaultModel);
      if (route.id !== 'qwenRealtime' || !preferred || !profiles[preferred.profile]?.workspaceOnly || preferred.status === 'deprecated') {
        fail('invalid workspace default');
      }
    }
    for (const model of models) {
      const profile = profiles[model.profile];
      if (!validText(model.id) || !Object.hasOwn(profiles, model.profile)) fail('invalid model or unresolved profile');
      if (profile?.sessionModel !== undefined && (!validText(profile.sessionModel) || !validText(route.serviceModel))) {
        fail('invalid service/session model mapping ' + model.id);
      }
      if (router && (!/^[a-z0-9-]+\/[a-z0-9.-]+$/.test(model.id) ||
          !['realtime', 'gptLive'].includes(profile?.wire) ||
          (profile?.fastControl && (!profile.frames || !profile.functionTools || !profile.transcriber)))) {
        fail('unsupported OpenRouter conversation capability');
      }
      for (const [host, set] of Object.entries(profile?.voiceSetsByHost ?? {})) {
        if (!bases.includes('https://' + host + '/v1') || !voices[set]?.length) fail('invalid regional voices ' + host);
      }
      if (model.replacement && (!ids.has(model.replacement) || model.id === model.replacement)) fail('invalid replacement ' + model.id);
      if (model.expiresAt && (!validDate(model.expiresAt) || model.status !== 'deprecated' || !model.replacement)) {
        fail('incomplete retirement ' + model.id);
      }
      if (model.id === route.defaultModel && (profile?.workspaceOnly || model.status === 'deprecated')) fail('invalid automatic default');
      if (route.standaloneVoice && profile?.frames) fail('audio-only endpoint cannot advertise frames');
    }
    routes.push({
      protocol: route.id, defaultModel: route.defaultModel, documentationRef: route.documentationRef,
      workspaceDefaultModel: route.workspaceDefaultModel,
      translator: route.translator, serviceModel: route.serviceModel,
      models: models.map(model => {
        const profile = profiles[model.profile];
        const region = profile?.voiceSetsByHost;
        return {
          ...model, wire: profile?.wire, voices: voices[profile?.voiceSet]?.length,
          ...(route.serviceModel && {
            serviceModel: profile?.sessionModel ? model.id : route.serviceModel,
            sessionModel: profile?.sessionModel ?? model.id,
          }),
          ...(region && { voicesByHost: Object.fromEntries(Object.entries(region).map(([host, set]) => [host, voices[set]?.length])) }),
          frameInput: profile?.frames, tools: profile?.functionTools, delegation: profile?.delegation,
        };
      }),
    });
  }
  return {
    errors, reviewedAt: catalog.reviewedAt, routes,
    modelCount: routes.reduce((n, route) => n + route.models.length, 0),
    translatorCount: routes.filter(route => route.translator).length,
    authenticatedInference: false,
  };
}
