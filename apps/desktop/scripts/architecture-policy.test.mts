import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildAgentChatRequest, readTurnArchitecture } from '../src/lib/agentChatRequest.ts';
import { architectureForSend, conversationDraftKey, discardChatArchitecture, latestArchitectureArtifacts, promoteChatArchitecture, readChatArchitecture, saveChatArchitecture } from '../src/lib/chatOrchestrationPolicy.ts';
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

test('only the accepted conversation owns its project draft, including roles and custom limits', () => {
  const key = conversationDraftKey(null, 'project-a');
  const role = { connectionId: 'review', model: 'test', provider: 'mock', providerEndpointId: null };
  const policy = { ...readChatArchitecture(key), powerMode:'nexus' as const, collaborationMode:'mixtureOfAgents' as const,
    moaPreset:'custom' as const, moaRoles:{ reviewer:role }, orchestrationProfile:'custom' as const,
    customOrchestration:{ ...readChatArchitecture(key).customOrchestration, maxParallel:2, retryLimit:0 } };
  saveChatArchitecture(key,policy);
  promoteChatArchitecture('project-a','chat-a');
  assert.deepEqual(readChatArchitecture('chat-a'), policy);
  assert.equal(readChatArchitecture(key).powerMode,'standard');
  assert.equal(readChatArchitecture('chat-b').collaborationMode,'direct');
  assert.equal(architectureForSend('subscription',policy).collaborationMode,'direct');
  assert.equal(architectureForSend('acp',policy).collaborationMode,'mixtureOfAgents');
  assert.equal(architectureForSend('acp',{...policy,moaRoles:undefined}).collaborationMode,'direct');
  discardChatArchitecture('chat-a');
  assert.equal(readChatArchitecture('chat-a').powerMode,'standard');
});

test('previous durable launch repairs missing preferences but never overrides explicit off', () => {
  const artifacts = {
    powerMode:{kind:'agentPowerMode',version:1,mode:'nexus'},
    collaborationMode:{kind:'agentCollaborationMode',version:1,mode:'mixtureOfAgents',preset:'custom'},
    moaRoles:{analyst:{connectionId:'id',provider:'api',model:'foo',apiKey:'never-copy'}},
  };
  const row = { id:'user',conversationId:'chat',role:'user',artifacts };
  const history = [row,{...row,id:'temp-1',artifacts:null},{...row,id:'steer',artifacts:{kind:'steering'}}] as any;
  assert.equal(latestArchitectureArtifacts('other', history, false),null);
  assert.equal(latestArchitectureArtifacts('chat', history, true),null);
  const previous = latestArchitectureArtifacts('chat',history,false);
  const recovered = readChatArchitecture('chat',previous);
  assert.equal(recovered.powerMode,'nexus');
  assert.equal(recovered.moaRoles?.analyst?.model,'foo');
  assert.equal(JSON.stringify(recovered).includes('never-copy'),false);
  saveChatArchitecture('chat',readChatArchitecture('empty'));
  assert.equal(readChatArchitecture('chat',previous).powerMode,'standard');
  assert.equal(readChatArchitecture('chat',previous).collaborationMode,'direct');
  assert.equal(readChatArchitecture('chat',previous,true).powerMode,'nexus');
  discardChatArchitecture('chat');
});
