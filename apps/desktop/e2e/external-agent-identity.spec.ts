import { expect, test } from '@playwright/test';
import { readFileSync, existsSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const { build } = createRequire(import.meta.resolve('vite'))('esbuild');
const bundle = await build({
  stdin: {
    contents: 'export {publishExternalAgentPresets} from "./externalAgentDirectory"; export {PROVIDER_PRESETS} from "./providerPresets"; export {resolveProviderIconMeta} from "./providerIcons";',
    resolveDir: fileURLToPath(new URL('../src/lib/', import.meta.url)),
  },
  bundle: true, platform: 'node', format: 'esm', write: false,
});
const { publishExternalAgentPresets, PROVIDER_PRESETS, resolveProviderIconMeta } =
  await import(`data:text/javascript;base64,${Buffer.from(bundle.outputFiles[0].text).toString('base64')}`) as
    typeof import('../src/lib/externalAgentDirectory') & typeof import('../src/lib/providerPresets') & typeof import('../src/lib/providerIcons');

const presets = ['external-agent-presets', 'subscription-runtime-presets'].flatMap(name => JSON.parse(readFileSync(new URL(`../../../shared/${name}.json`, import.meta.url), 'utf8')));

test('every external agent resolves a bundled SVG identity independently of its model', () => {
  for (const preset of presets) {
    const icon = resolveProviderIconMeta({ provider: preset.provider, providerId: preset.id, model: 'gpt-6' });
    expect(icon.label, preset.provider).toBe(preset.name);
    expect(icon.asset, preset.provider).toMatch(/^\/provider-icons\/.+\.svg$/);
    expect(existsSync(new URL(`../public${icon.asset}`, import.meta.url)), preset.provider).toBe(true);
  }
});

test('a refreshed ACP registry retains saved identities and only loads bundled agent marks', () => {
  const original = PROVIDER_PRESETS.filter(preset => preset.runtime === 'acp');
  const next = {...original[0], id:'acp-example', provider:'acp_example', name:'Example agent', icon:'https://example.invalid/logo.svg'};
  try {
    publishExternalAgentPresets([next]);
    expect(resolveProviderIconMeta({provider:next.provider,model:'gpt-6'})).toMatchObject({
      label:next.name, asset:'/provider-icons/agents/custom.svg',
    });
    expect(resolveProviderIconMeta({provider:original[0].provider})).toMatchObject({label:original[0].name,asset:original[0].icon});
  } finally {
    publishExternalAgentPresets(original);
  }
});

test('endpoint presets, saved accounts and model publishers keep their respective identities', () => {
  const catalog = (name: string) => JSON.parse(readFileSync(new URL(`../../../shared/${name}-presets.json`, import.meta.url), 'utf8'));
  for (const route of catalog('provider')) {
    for (const providerId of [route.id, undefined]) {
      const icon = resolveProviderIconMeta({ provider: route.provider, providerId, baseUrl: route.baseUrl });
      expect(icon.asset, route.id).toBe(route.icon);
      expect(existsSync(new URL(`../public${route.icon}`, import.meta.url)), route.id).toBe(true);
      if (route.id !== 'openai') expect(icon.asset, route.id).not.toBe('/provider-icons/openai.svg');
    }
  }
  for (const group of ['image-provider', 'embedding-provider', 'tts-provider', 'stt-provider', 'system-one-provider', 'video-provider']) {
    for (const route of catalog(group)) {
      const icon = resolveProviderIconMeta({ provider: route.provider ?? route.providerId ?? route.id, providerId: route.id, baseUrl: route.baseUrl });
      if (/^(custom|local-whisper|sherpa-)/.test(route.id)) {
        expect(icon.glyph, route.id).toBeTruthy();
        continue;
      }
      expect(icon.asset, route.id).toMatch(/^\/provider-icons\/.+\.svg$/);
      expect(existsSync(new URL(`../public${icon.asset}`, import.meta.url)), route.id).toBe(true);
      if (!['openai', 'openai-live'].includes(route.id)) expect(icon.asset, route.id).not.toBe('/provider-icons/openai.svg');
    }
  }
  const gateway = { provider:'open_ai', baseUrl:'https://AI-GATEWAY.VERCEL.SH:443/v1///' };
  expect(resolveProviderIconMeta(gateway).label).toBe('Vercel AI Gateway');
  expect(resolveProviderIconMeta({...gateway,provider:'custom'}).label).toBe('Vercel AI Gateway');
  expect(resolveProviderIconMeta({provider:'open_ai',baseUrl:'https://api.deepseek.com/v1'}).label).toBe('DeepSeek');
  expect(resolveProviderIconMeta({provider:'custom',baseUrl:'https://api.moonshot.cn/v1'}).label).toBe('Moonshot / Kimi');
  expect(resolveProviderIconMeta({provider:'custom',baseUrl:'http://127.0.0.1:8080/v1'}).label).toBe('Custom provider');
  expect(resolveProviderIconMeta({...gateway,providerId:'openai'}).label).toBe('Vercel AI Gateway');
  expect(resolveProviderIconMeta({...gateway,providerId:'openai',baseUrl:'https://custom.invalid/v1'}).label).toBe('Custom provider');
  expect(resolveProviderIconMeta({...gateway, model:'openai/gpt-6'}).label).toBe('OpenAI');
  expect(resolveProviderIconMeta({...gateway, model:'nvidia/nemotron-3-nano-qwen'}).label).toBe('NVIDIA');
  expect(resolveProviderIconMeta({...gateway, model:'unknown/gpt-copy'}).label).toBe('Vercel AI Gateway');
  expect(resolveProviderIconMeta({provider:'alibaba_model_studio',providerId:'qwen-cloud-intl'}).label).toBe('Qwen');
  const sharedUrl = 'https://dashscope-intl.aliyuncs.com/compatible-mode/v1';
  expect(resolveProviderIconMeta({provider:'alibaba_model_studio',providerId:'alibaba-model-studio-sg',baseUrl:sharedUrl}).label).toBe('Alibaba Cloud');
  expect(resolveProviderIconMeta({provider:'open_ai',providerId:'custom'}).label).toBe('Custom provider');
  for (const baseUrl of ['https://unknown.invalid/openai/v1', 'https://api.openai.com.proxy.invalid/v1',
    'https://ai-gateway.vercel.sh:8080/v1', 'https://ai-gateway.vercel.sh/other/v1', 'https://unknown.invalid/?via=openai.com']) {
    expect(resolveProviderIconMeta({provider:'open_ai',baseUrl}).label, baseUrl).toBe('Custom provider');
  }
});

test('external agent SVG assets match their provenance manifest and contain no external content', () => {
  const sources = JSON.parse(readFileSync(new URL('../public/provider-icons/agents/sources.json', import.meta.url), 'utf8'));
  for (const preset of presets.filter(preset => preset.runtime === 'acp')) {
    expect(sources, preset.provider).toContainEqual(expect.objectContaining({ provider: preset.provider, asset: preset.icon }));
  }
  for (const entry of sources) {
    const svg = readFileSync(new URL(`../public${entry.asset}`, import.meta.url), 'utf8');
    expect(createHash('sha256').update(svg).digest('hex')).toBe(entry.sha256);
    expect(svg).toMatch(/<svg\b/);
    expect(svg).not.toMatch(/<(?:script|foreignObject|image)\b|\bon\w+\s*=|(?:href|src)\s*=\s*["'](?!#)|<!ENTITY|<!DOCTYPE/i);
  }
});
