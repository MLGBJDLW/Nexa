import type { CSSProperties } from 'react';
import { Cable, AudioLines } from 'lucide-react';
import { findProviderPreset, normalizePresetBaseUrl, PROVIDER_PRESETS } from './providerPresets';
import externalAgentPresets from '../../../../shared/external-agent-presets.json' with { type: 'json' };
import subscriptionPresets from '../../../../shared/subscription-runtime-presets.json' with { type: 'json' };

const bundledAgents = new Map([...externalAgentPresets, ...subscriptionPresets].map(preset => [preset.provider, preset]));
const bundledAgentIcons = new Set([...bundledAgents.values()].map(preset => preset.icon));
const routesById = new Map(PROVIDER_PRESETS.filter(preset => !preset.runtime).map(preset => [preset.id, preset]));
const publicRoutesByUrl = new Map(PROVIDER_PRESETS.filter(preset => !preset.runtime && preset.baseUrl.startsWith('https://'))
  .map(preset => [normalizePresetBaseUrl(preset.baseUrl), preset]));

// Older gateway accounts may use a generic adapter. A public catalog URL can identify their brand.
function legacyPublicRoute(provider: string, baseUrl: string) {
  if (provider !== 'custom' && provider !== 'open_ai') return undefined;
  try {
    const url = new URL(baseUrl);
    if (url.protocol !== 'https:' || url.username || url.password || url.href.includes('?') || url.href.includes('#')) return undefined;
    return publicRoutesByUrl.get(normalizePresetBaseUrl(url.href));
  } catch { return undefined; }
}

interface ProviderIconMeta {
  label: string;
  asset?: string;
  glyph?: typeof Cable;
}

const brandNames = {
  ai21: 'AI21 Labs', alibabacloud: 'Alibaba Cloud', anthropic: 'Anthropic', antgroup: 'InclusionAI / Ant Group',
  arcee: 'Arcee AI', azureai: 'Azure AI', baichuan: 'Baichuan', baidu: 'Baidu', baiducloud: 'Baidu Qianfan',
  baseten: 'Baseten', bedrock: 'Amazon Bedrock', bytedance: 'ByteDance', cohere: 'Cohere', deepseek: 'DeepSeek',
  deepgram: 'Deepgram', doubao: 'Doubao', elevenlabs: 'ElevenLabs', flux: 'Black Forest Labs', friendli: 'FriendliAI',
  gemini: 'Google Gemini', google: 'Google', groq: 'Groq', inception: 'Inception', inference: 'Inference',
  jina: 'Jina AI', krea: 'Krea', liquid: 'Liquid AI', lmstudio: 'LM Studio', meta: 'Meta',
  microsoft: 'Microsoft AI', minimax: 'MiniMax', mistral: 'Mistral AI', moonshot: 'Moonshot / Kimi',
  nexagi: 'Nex-AGI', nousresearch: 'Nous Research', nova: 'Amazon Nova', nvidia: 'NVIDIA',
  ollama: 'Ollama', openai: 'OpenAI', openrouter: 'OpenRouter', perplexity: 'Perplexity', prismml: 'PrismML',
  qiniu: 'Qiniu AI', qwen: 'Qwen', recraft: 'Recraft', runway: 'Runway', sakana: 'Sakana AI',
  siliconflow: 'SiliconFlow', sourceful: 'Sourceful', stepfun: 'StepFun', strata: 'Strata', tencentcloud: 'Tencent Cloud',
  typesafeai: 'TypeSafe AI', unbiased: 'Unbiased', upstage: 'Upstage', vercel: 'Vercel AI Gateway',
  verda: 'Verda', vertexai: 'Google Vertex AI', volcengine: 'Volcengine Ark', voyage: 'Voyage AI',
  xai: 'xAI', xiaomimimo: 'Xiaomi MiMo', zai: 'Z.ai', zenmux: 'ZenMux', zeroone: '01.AI / Yi', zhipu: 'Zhipu',
} as const;
type Brand = keyof typeof brandNames;

const aliases: Record<string, Brand> = {
  'tencent-asr': 'tencentcloud', 'azure-open-ai': 'azureai', 'azure-speech': 'azureai', 'baidu-qianfan': 'baiducloud',
  'deep-seek': 'deepseek', 'lm-studio': 'lmstudio', 'alibaba-model-studio': 'alibabacloud', 'typesafe': 'typesafeai',
  'zhipu-intl': 'zai', 'yi': 'zeroone', 'google': 'gemini', 'vertex': 'vertexai', 'open-ai': 'openai',
};
const publisherAliases: Record<string, Brand> = {
  ...aliases, 'arcee-ai':'arcee', 'black-forest-labs':'flux', 'bytedance-seed':'bytedance', 'deepseek-ai':'deepseek',
  'inclusionai':'antgroup', 'inference-net':'inference', 'kimi':'moonshot', 'meta-llama':'meta', 'meta-models':'meta',
  'minimaxai':'minimax', 'mistralai':'mistral', 'moonshotai':'moonshot', 'nex-agi':'nexagi', 'prism-ml':'prismml',
  'stepfun-ai':'stepfun', 'thudm':'zhipu', 'x-ai':'xai', 'xiaomi':'xiaomimimo', 'z-ai':'zai', 'zai-org':'zai',
};
function namedBrand(key: string, names: Record<string, Brand>): Brand | undefined {
  if (Object.prototype.hasOwnProperty.call(names, key)) return names[key];
  return Object.prototype.hasOwnProperty.call(brandNames, key) ? key as Brand : undefined;
}

function brandMeta(brand: Brand): ProviderIconMeta {
  return { label: brandNames[brand], asset: `/provider-icons/${brand}.svg` };
}

const MODEL_FAMILIES: Array<[RegExp, Brand]> = [
  [/sourceful|riverflow/i, 'sourceful'],
  [/black-forest-labs|flux/i, 'flux'],
  [/krea/i, 'krea'],
  [/microsoft|mai-image/i, 'microsoft'],
  [/recraft/i, 'recraft'],
  [/xiaomi|\bmimo\b/i, 'xiaomimimo'],
  [/cohere|command-a/i, 'cohere'],
  [/inception|mercury/i, 'inception'],
  [/inference-net|schematron/i, 'inference'],
  [/sakana|fugu/i, 'sakana'],
  [/inclusionai|ling-3|antgroup/i, 'antgroup'],
  [/prism-?ml|prism-ml|bonsai/i, 'prismml'],
  [/unbiased|pareto/i, 'unbiased'],
  [/nex-agi|nex-n2/i, 'nexagi'],
  [/openrouter/i, 'openrouter'],
  [/anthropic|claude/i, 'anthropic'],
  [/gemini|google/i, 'gemini'],
  [/deepseek/i, 'deepseek'],
  [/zhipu|glm/i, 'zhipu'],
  [/moonshot|kimi/i, 'moonshot'],
  [/siliconflow|硅基流动/i, 'siliconflow'],
  [/alibaba|dashscope|aliyun|百炼/i, 'alibabacloud'],
  [/qwen|tongyi/i, 'qwen'],
  [/doubao/i, 'doubao'],
  [/\b01\b|01\.ai|\byi\b/i, 'zeroone'],
  [/baichuan/i, 'baichuan'],
  [/ollama/i, 'ollama'],
  [/lm\s*studio/i, 'lmstudio'],
  [/azure/i, 'azureai'],
  [/mistral/i, 'mistral'],
  [/minimax/i, 'minimax'],
  [/\bmeta\b|muse\s*spark/i, 'meta'],
  [/eleven\s*labs/i, 'elevenlabs'],
  [/groq|orpheus/i, 'groq'],
  [/\bjina\b/i, 'jina'],
  [/\bxai\b|\bx\.ai\b|grok/i, 'xai'],
  [/^gpt-|^chatgpt-|^o[134](?:-|$)/i, 'openai'],
];

interface ResolveProviderIconInput {
  provider: string;
  model?: string | null;
  providerId?: string | null;
  baseUrl?: string | null;
}

function modelPublisher(model: string): Brand | undefined {
  // SiliconFlow's Pro/ prefix selects a deployment tier. The following namespace owns the model.
  const id = model.trim().replace(/^Pro\//i, '').replace(/^~/, '');
  if (/^amazon\/nova[-.]/i.test(id)) return 'nova';
  const separator = id.indexOf('/');
  if (separator !== -1) return namedBrand(id.slice(0, separator).toLowerCase(), publisherAliases);
  return MODEL_FAMILIES.find(([pattern]) => pattern.test(id))?.[1];
}

const custom: ProviderIconMeta = { label: 'Custom provider', glyph: Cable };

export function resolveProviderIconMeta({ provider, model, providerId, baseUrl }: ResolveProviderIconInput): ProviderIconMeta {
  // Directory refreshes can rename an agent or add one that this build has no artwork for yet.
  const bundled = bundledAgents.get(provider);
  if (bundled || provider.startsWith('acp_') || provider.endsWith('_acp')) {
    const runtime = PROVIDER_PRESETS.find(preset => preset.runtime && preset.provider === provider) ?? bundled;
    return {
      label: runtime?.name ?? provider,
      asset: runtime && bundledAgentIcons.has(runtime.icon) ? runtime.icon : '/provider-icons/agents/custom.svg',
    };
  }
  const publisher = model && modelPublisher(model);
  if (publisher) return brandMeta(publisher);

  // The catalog owns endpoint brands. A shared wire protocol or the name a user gives an account cannot identify a gateway.
  const identified = routesById.get(providerId ?? provider);
  // Speech, image and embedding services can share their chat host while having a distinct product brand.
  if (providerId && !identified && provider !== 'open_ai' && provider !== 'custom') {
    const service = namedBrand(provider.toLowerCase().replace(/_/g, '-'), aliases);
    if (service) return brandMeta(service);
  }
  const preset = baseUrl && identified?.baseUrl !== baseUrl
    ? findProviderPreset({ provider, baseUrl }) ?? legacyPublicRoute(provider, baseUrl) : identified;
  if (preset) {
    const brand = /\/([^/]+)\.svg$/.exec(preset.icon)?.[1];
    return { asset: preset.icon, label: brand && Object.prototype.hasOwnProperty.call(brandNames, brand) ? brandNames[brand as Brand] : preset.name };
  }

  const id = (providerId || provider).toLowerCase().replace(/_/g, '-');
  if (id.startsWith('custom') || provider === 'custom') return custom;
  if (id.startsWith('sherpa-') || provider === 'sherpa_onnx') return { label: 'sherpa-onnx', glyph: AudioLines };
  if (id === 'local-whisper') return { label: 'Whisper (local)', glyph: AudioLines };
  if (id.startsWith('alibaba-model-studio-')) return brandMeta('alibabacloud');
  if (id.startsWith('siliconflow-')) return brandMeta('siliconflow');

  if (provider === 'open_ai' && baseUrl) return custom;
  const brand = namedBrand(id, aliases) ?? namedBrand(provider.toLowerCase().replace(/_/g, '-'), aliases);
  return brand ? brandMeta(brand) : custom;
}

interface ProviderIconProps extends ResolveProviderIconInput {
  className?: string;
  size?: 'xs' | 'sm' | 'md' | 'lg';
}

const sizeClasses = { xs:'h-4 w-4', sm:'h-6 w-6', md:'h-8 w-8', lg:'h-10 w-10' };
const glyphSizeClasses = { xs:'h-3 w-3', sm:'h-4 w-4', md:'h-[19px] w-[19px]', lg:'h-[23px] w-[23px]' };

export function ProviderIcon({ className = '', size = 'md', ...input }: ProviderIconProps) {
  const { label, asset, glyph: Glyph } = resolveProviderIconMeta(input);
  const mask = asset ? `url("${asset}") center / contain no-repeat` : undefined;
  const style: CSSProperties = { WebkitMask: mask, mask, backgroundColor: 'currentColor' };
  return (
    <span className={`inline-flex shrink-0 items-center justify-center rounded-md bg-text-primary/5 text-text-primary ${sizeClasses[size]} ${className}`}
      title={label} aria-hidden="true">
      {Glyph ? <Glyph className={glyphSizeClasses[size]}/> : <span className={glyphSizeClasses[size]} style={style}/>}
    </span>
  );
}
