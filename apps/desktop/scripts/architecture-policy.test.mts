import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildAgentChatRequest, invalidWorkerHistory, readWorkerRoutes, readTurnArchitecture } from '../src/lib/agentChatRequest.ts';
import { architectureForSend, conversationDraftKey, discardChatArchitecture, latestArchitectureArtifacts, promoteChatArchitecture, readChatArchitecture, saveChatArchitecture, selectOrchestration } from '../src/lib/chatOrchestrationPolicy.ts';
import { fastPercentile } from '../src/features/computerUse/fastTiming.ts';

test('one preset sets cadence and host limits together, without changing Nexus or requiring roles', () => {
  const initial = {...readChatArchitecture('presets'), powerMode:'nexus' as const};
  for (const [preset, profile] of [
    ['fastReview','balanced'], ['milestone','deep'],
    ['crossModelCodeReview','codeUltra'], ['deepResearch','researchUltra'],
  ] as const) {
    const selected = selectOrchestration(initial,{preset});
    assert.deepEqual(architectureForSend('api',selected),{
      powerMode:'nexus', collaborationMode:'mixtureOfAgents', moaPreset:preset,
      orchestrationProfile:profile, moaRoles:undefined, customOrchestration:null,
    });
    const disabled = selectOrchestration(selected,{preset:'direct'});
    assert.equal(disabled.orchestrationProfile,'balanced');
    assert.equal(disabled.collaborationMode,'direct');
    assert.equal(disabled.powerMode,'nexus');
  }
});

test('role changes keep explicit limits, invalid lineups never silently use the main account', () => {
  const initial = readChatArchitecture('manual-lineup');
  const roles = {reviewer:{connectionId:'outside',provider:'api',model:'review',providerEndpointId:null}};
  const selected = selectOrchestration(initial,{preset:'deepResearch', roles, profile:'custom', custom:{maxParallel:2}});
  saveChatArchitecture('manual-lineup', selected);
  const restored = readChatArchitecture('manual-lineup');
  assert.deepEqual(architectureForSend('api', restored).moaRoles,roles);
  assert.equal(architectureForSend('api', restored).customOrchestration?.maxParallel,2);
  assert.equal(selectOrchestration(restored,{preset:'custom'}),restored);
  assert.equal(selectOrchestration(restored,{preset:'fastReview',roles:{}}),restored);
  const direct = selectOrchestration(restored,{preset:'direct'});
  assert.equal(direct.moaRoles,undefined);
  assert.equal(direct.orchestrationProfile,'custom');
  discardChatArchitecture('manual-lineup');
});

test('worker-only teams round-trip through reload and retry without enabling extra modes',()=>{
  const worker = {connectionId:'acct',model:'native',provider:'hermes',providerEndpointId:null,binding:'b'.repeat(64)};
  const workerRoutes = {review:{...worker,apiKey:'never-echo',launch:{env:{SECRET:'never-echo'}}}};
  const saved = saveAdvisorTeam({name:'Workers only',preset:'direct',profile:'balanced',workerRoutes});
  const team = saved.find(row=>row.name==='Workers only')!;
  assert.deepEqual(team.workerRoutes,{review:worker});
  assert.ok(!JSON.stringify(team).includes('never-echo'));
  const draft = selectOrchestration(readChatArchitecture('teams'),team);
  saveChatArchitecture('teams',draft);
  const loaded=readChatArchitecture('teams');
  assert.equal(loaded.powerMode,'standard');
  assert.equal(loaded.collaborationMode,'direct');
  assert.deepEqual(architectureForSend('api',loaded).workerRoutes,{review:worker});
  const prepared=selectOrchestration(loaded,{preset:'deepResearch'});
  assert.deepEqual(prepared.workerRoutes,{review:worker});
  assert.equal(prepared.orchestrationProfile,'researchUltra');
  const copilot = {...worker,provider:'github_copilot',model:'claude-opus-5.6'};
  const original = {workerRoutes:{general:copilot}};
  for (const policy of [readChatArchitecture('teams', original, true), readChatArchitecture('reopened', original)]) {
    const options = architectureForSend('subscription', policy);
    assert.equal(options.collaborationMode,'direct');
    assert.deepEqual(buildAgentChatRequest({conversationId:'c',message:'retry', retryFromMessageId:'u', ...options}).workerRoutes, original.workerRoutes);
  }
  const restored=readTurnArchitecture({workerRoutes});
  const input={conversationId:'r',message:'repeat',retryFromMessageId:'u',...restored};
  assert.deepEqual(buildAgentChatRequest(input,()=> 'repeat').workerRoutes,{review:worker});
  assert.equal(buildAgentChatRequest({...input,executionMode:'plan'},()=> 'repeat').workerRoutes,undefined);
  assert.equal(invalidWorkerHistory(null),false);
  for (const bad of [{review:{...worker,binding:'stale'}},{review:worker,other:worker},{review:worker,general:{...worker,model:''}}]) {
    assert.equal(readWorkerRoutes(bad),undefined);
    assert.equal(invalidWorkerHistory({workerRoutes:bad}),true);
    assert.throws(()=>buildAgentChatRequest({...input,workerRoutes:bad as any},()=> 'bad'));
  }
  removeAdvisorTeam(team.name);
  discardChatArchitecture('teams');
});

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

import { advisorRoutes, readMoaRoles } from '../src/lib/agentChatRequest.ts';
import { latestAdvisorReview } from '../src/lib/streaming/taskTimeline.ts';

test('custom lineup preserves order and briefs, strips keys and rejects partial recovery',()=>{
  const route = {connectionId:'one',provider:'mock',model:'model-a',apiKey:'omit-me'};
  const advisors = Array.from({length:8},(_,i)=>({name:'Expert '+i,brief:'  Check requirement '+i+'  ',route}));
  const safe = readMoaRoles({advisors})!;
  assert.equal(advisorRoutes(safe).length,8);
  assert.equal(safe.advisors![7].brief,'Check requirement 7');
  assert.equal(JSON.stringify(safe).includes('omit-me'),false);
  const request = { conversationId:'one',message:'check',collaborationMode:'mixtureOfAgents' as const,
    moaPreset:'milestone' as const,moaRoles:safe };
  assert.deepEqual(buildAgentChatRequest(request,()=> 'id').moaRoles,safe);
  const saved = {...readChatArchitecture('lineup'),...request};
  saveChatArchitecture('lineup', saved);
  assert.deepEqual(readChatArchitecture('lineup').moaRoles,safe);
  discardChatArchitecture('lineup');
  for (const invalid of [{advisors,architect:route},{advisors:[advisors[0],{...advisors[0],name:' expert 0 '}]},
    {advisors:[{...advisors[0],brief:'x'.repeat(1201)}]},{advisors:[null],analyst:route},
    {advisors:[{...advisors[0],route:{...route,model:''}}]}]) {
    assert.equal(readMoaRoles(invalid),undefined);
    assert.throws(()=>buildAgentChatRequest({...request,moaRoles:invalid as any},()=> 'id'));
    const restored = readTurnArchitecture({moaRoles:invalid,collaborationMode:{
      kind:'agentCollaborationMode',version:1,mode:'mixtureOfAgents',preset:'milestone'}});
    assert.notEqual(restored.collaborationMode,'mixtureOfAgents');
  }
});

test('advisor review replay uses only bounded, public receipts from the selected run',()=>{
  const receipt = {slot:'custom-1',status:'completed',tokens:13};
  const row = (id:string, status:string, visibility='user')=>({runId:id,
    payload:{taskTimeline:{kind:'advisorReview',version:1,visibility,payload:{receipts:[{...receipt,status,brief:'private'}]}}}} as any);
  const history = [row('a','failed'),row('a','completed'),row('a','failed','developer'),row('b','skipped')];
  assert.deepEqual(latestAdvisorReview('a',history),[receipt]);
  assert.equal(latestAdvisorReview('b',history)[0].status,'skipped');
  assert.deepEqual(latestAdvisorReview('c',history),[]);
  assert.deepEqual(latestAdvisorReview('a',[...history,row('a','forged')]),[]);
});

import { advisorTeams, saveAdvisorTeam, removeAdvisorTeam } from '../src/lib/chatOrchestrationPolicy.ts';
test('named teams are opt-in, reusable and cannot smuggle a different actor or secret',()=>{
  const route = {connectionId:'account',provider:'api',model:'a',providerEndpointId:null,apiKey:'private'};
  const team = {name:'Review',roles:{advisors:[{name:'UX',brief:'Inspect forms',route}]},
    preset:'milestone' as const,profile:'custom' as const,custom:{maxParallel:3,unknown:'private'},powerMode:'nexus'};
  saveAdvisorTeam(team);
  saveAdvisorTeam({...team,profile:'deep'});
  const entries = advisorTeams();
  assert.equal(entries.length,1);
  assert.deepEqual(entries[0].custom,{maxParallel:3});
  assert.equal(JSON.stringify(entries).includes('private'),false);
  assert.equal(JSON.stringify(entries).includes('nexus'),false);
  assert.equal(readChatArchitecture('other-chat').collaborationMode,'direct');
  removeAdvisorTeam(team.name);
  assert.deepEqual(advisorTeams(),[]);
});
