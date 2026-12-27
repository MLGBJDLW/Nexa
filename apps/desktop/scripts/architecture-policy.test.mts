import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildAgentChatRequest, readTurnArchitecture } from '../src/lib/agentChatRequest.ts';
import { fastPercentile } from '../src/features/computerUse/fastTiming.ts';

test('retry keeps the submitted cadence, role identities and limits, independently of the next draft', () => {
  const role = { connectionId: 'review', model: 'test', provider: 'mock', providerEndpointId: null };
  const saved = readTurnArchitecture({
    collaborationMode: { kind: 'agentCollaborationMode', version: 1, mode: 'mixtureOfAgents', preset: 'milestone' },
    powerMode: { kind: 'agentPowerMode', version: 1, mode: 'nexus' },
    orchestrationProfile: { kind: 'orchestrationProfile', version: 1, profile: 'custom' },
    customOrchestration: { maxParallel: 2, retryLimit: 0, unrelated: 42 },
    moaRoles: { reviewer: { ...role, apiKey: 'never-copy' } },
  });
  const request = buildAgentChatRequest({ conversationId: 'chat', message: 'retry', ...saved }, () => 'retry');
  assert.equal(request.moaPreset, 'milestone');
  assert.equal(request.powerMode, 'nexus');
  assert.deepEqual(request.moaRoles, { reviewer: role });
  assert.deepEqual(request.customOrchestration, { maxParallel: 2, retryLimit: 0 });
  assert.deepEqual(readTurnArchitecture({ collaborationMode: { mode: 'mixtureOfAgents' } }), {});
  assert.deepEqual(readTurnArchitecture(null), {});
  assert.equal(buildAgentChatRequest({ conversationId: 'chat', message: 'direct', moaRoles: request.moaRoles }, () => 'direct').moaRoles, undefined);
});

test('response timing uses the midpoint for an even median and omits missing actions', () => {
  const rows = [2200, undefined, 600, 1000, 800].map(delivery => ({ source: 'keyboard' as const, delivery }));
  assert.equal(fastPercentile(rows, 'delivery', 0.5), 900);
  assert.equal(fastPercentile(rows, 'delivery', 0.9), 2200);
  assert.equal(fastPercentile(rows, 'verification', 0.5), null);
});
