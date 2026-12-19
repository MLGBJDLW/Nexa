// Import a reviewed, saved official ACP registry. This never installs packages.
import fs from 'node:fs';
import crypto from 'node:crypto';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const input = process.argv[2];
if (!input) throw new Error('Usage: node scripts/sync-external-agent-registry.mjs <reviewed-registry.json>');
const raw = fs.readFileSync(input);
const registry = JSON.parse(raw);
if (registry.version !== '1.0.0' || !Array.isArray(registry.agents)) throw new Error('Unsupported ACP registry');
const output = path.join(root, 'shared/external-agent-presets.json');
const previous = JSON.parse(fs.readFileSync(output, 'utf8'));
const retired = new Set(JSON.parse(fs.readFileSync(path.join(root, 'shared/retired-external-agents.json'), 'utf8')));
const legacy = { gemini:'gemini_cli', opencode:'opencode', 'github-copilot-cli':'github_copilot_acp', 'claude-acp':'claude_code_acp', 'codex-acp':'codex_acp', 'qwen-code':'qwen_code', goose:'goose', auggie:'auggie' };
const seen = new Set();
const presets = registry.agents.filter(agent => !retired.has(agent.id)).map(agent => {
  if (!/^[a-z0-9][a-z0-9-]*$/.test(agent.id) || seen.has(agent.id) || !agent.version) throw new Error('Invalid/duplicate registry identity');
  seen.add(agent.id);
  for (const value of [agent.repository, agent.website].filter(Boolean)) {
    const url = new URL(value); if (url.protocol !== 'https:' || url.username || url.password) throw new Error('Invalid registry link');
  }
  const provider = legacy[agent.id] ?? `acp_${agent.id.replaceAll('-', '_')}`;
  const existing = previous.find(preset => preset.provider === provider);
  // The compatibility ID uses the same publisher mark as OpenCode.
  const iconId = agent.id === 'opencode-v2' ? 'opencode' : agent.id;
  const bundledIcon = `/provider-icons/agents/${iconId}.svg`;
  // New directory entries use the same inert bundled fallback as live
  // discovery. Remote SVG documents are never executed or fetched by the UI.
  const icon = fs.existsSync(path.join(root, 'apps/desktop/public', bundledIcon))
    ? bundledIcon : '/provider-icons/agents/custom.svg';
  const distribution = agent.distribution;
  if (!distribution || !['npx','uvx','binary'].some(kind => distribution[kind])) throw new Error(`No launch contract for ${agent.id}`);
  // Some publishers omit hashes in the ACP feed. Keep Nexa's reviewed pins
  // only for the identical archive and entrypoint; a new artifact needs a new pin.
  for (const [platform, binary] of Object.entries(distribution.binary ?? {})) {
    const pinned = existing?.distribution?.binary?.[platform];
    if (!binary.sha256 && pinned?.archive === binary.archive && pinned.cmd === binary.cmd
        && /^[a-f0-9]{64}$/i.test(pinned.sha256 ?? '')) {
      binary.sha256 = pinned.sha256;
    }
  }
  // Claude's publisher also ships Windows archives outside the directory.
  if (agent.id === 'claude-acp' && existing?.registryVersion === agent.version && distribution.binary) {
    for (const platform of ['windows-aarch64', 'windows-x86_64']) {
      const pinned = existing.distribution?.binary?.[platform];
      if (!distribution.binary[platform] && /^[a-f0-9]{64}$/i.test(pinned?.sha256 ?? '')) {
        distribution.binary[platform] = pinned;
      }
    }
  }
  // Match runtime discovery. Only local, previously reviewed constraints for
  // this exact release may influence the package runner.
  for (const kind of ['npx', 'uvx']) {
    const runner = distribution[kind];
    if (!runner) continue;
    delete runner.runnerArgs;
    const pinned = existing?.distribution?.[kind];
    if (runner.package === pinned?.package && pinned?.runnerArgs) {
      runner.runnerArgs = pinned.runnerArgs;
    }
  }
  let command, args, env;
  if (distribution.npx) {
    command = 'npx'; args = [...(distribution.npx.runnerArgs ?? []),'--yes',distribution.npx.package,...(distribution.npx.args ?? [])]; env=distribution.npx.env ?? {};
  } else if (distribution.uvx) {
    command = 'uvx'; args = [...(distribution.uvx.runnerArgs ?? []),distribution.uvx.package,...(distribution.uvx.args ?? [])]; env=distribution.uvx.env ?? {};
  } else {
    const platform = distribution.binary['linux-x86_64'] ?? distribution.binary['darwin-aarch64'] ?? Object.values(distribution.binary)[0];
    command = platform.cmd.replaceAll('\\','/').split('/').at(-1); args=platform.args ?? []; env=platform.env ?? {};
  }
  if (existing && legacy[agent.id]) {
    // Preserve installed-CLI ownership, including native argv, across imports.
    command = existing.command; args = existing.args;
  }
  // Our GLM description reflects the plan defaults supplied for this package.
  const keepGlmDescription = agent.id === 'glm-acp-agent' && existing?.distribution?.npx
    && existing.distribution.npx.package === distribution.npx?.package;
  return { id:existing?.id ?? `acp-${agent.id}`,name:existing?.name ?? agent.name,provider,runtime:'acp',baseUrl:'',requiresApiKey:false,models:[],
    icon,description:keepGlmDescription ? existing.description : agent.description,command,args,env,docsUrl:agent.website ?? agent.repository,
    registryId:agent.id,registryVersion:agent.version,registrySource:'https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json',
    distribution };
});
presets.push(...previous.filter(preset => !preset.registryId && preset.provider === 'hermes'));
presets.push({id:'custom-acp',name:'Custom ACP agent',provider:'custom_acp',runtime:'acp',baseUrl:'',requiresApiKey:false,models:[],icon:'/provider-icons/agents/custom.svg',
  description:'Connect any installed ACP v1 agent using its executable, arguments and environment.',command:'',args:[],docsUrl:'https://agentclientprotocol.com/overview/agents'});
fs.writeFileSync(output, JSON.stringify(presets,null,2)+'\n');
console.log(`Imported ${registry.agents.filter(agent => !retired.has(agent.id)).length} supported agents; payload SHA-256 ${crypto.createHash('sha256').update(raw).digest('hex')}`);
