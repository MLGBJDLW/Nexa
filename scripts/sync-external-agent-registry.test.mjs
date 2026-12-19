import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

test('registry refresh keeps reviewed constraints only for matching packages, archives and entrypoints', () => {
  const temporaryRoot = path.resolve(os.tmpdir());
  const root = fs.mkdtempSync(path.join(temporaryRoot, 'nexa-acp-registry-'));
  try {
    for (const directory of ['scripts', 'shared', 'apps/desktop/public/provider-icons/agents']) {
      fs.mkdirSync(path.join(root, directory), { recursive: true });
    }
    const script = path.join(root, 'scripts/sync-external-agent-registry.mjs');
    fs.copyFileSync(new URL('./sync-external-agent-registry.mjs', import.meta.url), script);
    fs.copyFileSync(new URL('../shared/retired-external-agents.json', import.meta.url), path.join(root, 'shared/retired-external-agents.json'));
    fs.writeFileSync(path.join(root, 'apps/desktop/public/provider-icons/agents/example.svg'), '<svg/>');
    const output = path.join(root, 'shared/external-agent-presets.json');
    const input = path.join(root, 'registry.json');
    const runnerArgs = ['--with', 'agent-client-protocol==0.8.1'];
    const original = { archive: 'https://example.org/agy.tar.gz', cmd: './antigravity', sha256: 'a'.repeat(64) };
    fs.writeFileSync(output, JSON.stringify([
      { provider: 'acp_example', registryId: 'example', distribution: { uvx: { package: 'example==1.0.0', runnerArgs } } },
      { provider: 'acp_antigravity_acp', registryId: 'antigravity-acp', distribution: { binary: {
        'linux-x86_64': original, 'darwin-aarch64': original, 'windows-x86_64': original,
      } } },
    ]));
    for (const version of ['1.0.0', '2.0.0']) {
      fs.writeFileSync(input, JSON.stringify({ version: '1.0.0', agents: [{
        id: 'example', name: 'Example', version, repository: 'https://example.org/agent',
        distribution: { uvx: { package: `example==${version}`, runnerArgs: ['--offline'], args: ['acp'] } },
      }, { id: 'kimi', name: 'Retired agent', version: '1.0.0', distribution: { npx: { package: 'agent@1.0.0' } } },
      { id: 'agoragentic-acp', name: 'Withdrawn agent', version: '1.3.0', distribution: { npx: { package: 'agoragentic-mcp@1.3.0' } } },
      { id: 'antigravity-acp', name: 'Google Antigravity', version, distribution: { binary: {
        'linux-x86_64': { cmd: original.cmd, args: ['acp', '--process-per-session'], archive: original.archive },
        'darwin-aarch64': { cmd: original.cmd, archive: 'https://example.org/agy-v2.tar.gz' },
        'windows-x86_64': { cmd: 'other.exe', archive: original.archive },
      } } }] }));
      execFileSync(process.execPath, [script, input], { stdio: 'pipe' });
      const entries = JSON.parse(fs.readFileSync(output, 'utf8'));
      const imported = entries.find(agent => agent.registryId === 'example');
      const antigravity = entries.find(agent => agent.provider === 'acp_antigravity_acp');
      const binaries = antigravity.distribution.binary;
      assert.ok(!entries.some(agent => ['kimi', 'agoragentic-acp'].includes(agent.registryId)));
      assert.deepEqual(antigravity.args, ['acp', '--process-per-session']);
      assert.equal(binaries['linux-x86_64'].sha256, original.sha256);
      assert.equal(binaries['darwin-aarch64'].sha256, undefined);
      assert.equal(binaries['windows-x86_64'].sha256, undefined);
      assert.deepEqual(imported.distribution.uvx.runnerArgs, version === '1.0.0' ? runnerArgs : undefined);
      assert.deepEqual(imported.args, [...(version === '1.0.0' ? runnerArgs : []), `example==${version}`, 'acp']);
    }
  } finally {
    assert.equal(path.dirname(path.resolve(root)), temporaryRoot);
    assert(path.basename(root).startsWith('nexa-acp-registry-'));
    fs.rmSync(root, { recursive: true, force: true });
  }
});
