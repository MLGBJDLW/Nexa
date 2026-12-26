import {
  buildSlashCommandOptions,
  getMatchingSlashCommands,
  getSlashCommandTrigger,
  resolveSlashCommandSelection,
  resolveSlashCommandMessage,
  resolveComposerCommandInput,
} from '../src/lib/slashCommands';
import {
  activeGoalFromSnapshot,
  getActiveGoalContext,
} from '../src/lib/goalContext';
import type { ConversationMessage } from '../src/types/conversation';
import type { Skill } from '../src/types/extensions';

type TestFn = () => void | Promise<void>;

const tests: Array<{ name: string; fn: TestFn }> = [];

function test(name: string, fn: TestFn): void {
  tests.push({ name, fn });
}

function assert(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

function assertEqual<T>(actual: T, expected: T, message: string): void {
  if (actual !== expected) {
    throw new Error(`${message}: expected ${String(expected)}, got ${String(actual)}`);
  }
}

function skill(overrides: Partial<Skill> = {}): Skill {
  return {
    id: 'builtin-frontend-design',
    name: 'frontend-design',
    description: 'Create polished production-grade frontend interfaces.',
    content: 'Use this skill when building UI.',
    enabled: true,
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
    builtin: true,
    interface: {
      displayName: 'Frontend Design',
      shortDescription: 'Design and implement refined UI.',
      defaultPrompt: 'Use frontend-design for this UI task.\n\nTask:\n{{input}}',
    },
    dependencies: { tools: [] },
    policy: { allowImplicitInvocation: true },
    sourcePath: null,
    resources: [],
    ...overrides,
    canonicalName: overrides.canonicalName ?? 'frontend-design',
  };
}

function message(
  id: string,
  role: ConversationMessage['role'],
  content: string,
  artifacts: ConversationMessage['artifacts'] = null,
): ConversationMessage {
  return {
    id,
    conversationId: 'conversation-1',
    role,
    content,
    toolCallId: null,
    toolCalls: [],
    artifacts,
    tokenCount: 0,
    createdAt: `2026-06-26T00:00:0${id.length}.000Z`,
    sortOrder: id.length,
    thinking: null,
  };
}

test('detects slash command trigger without matching urls', () => {
  assert(getSlashCommandTrigger('/pla', 4)?.query === 'pla', 'detects leading slash query');
  assert(getSlashCommandTrigger('please /pla', 11)?.query === 'pla', 'detects whitespace-prefixed slash query');
  assertEqual(getSlashCommandTrigger('https://example.com/a', 21), null, 'does not detect URL slashes');
});

test('composer buttons expose local slash commands without sending prompts', () => {
  const options = buildSlashCommandOptions([], []);
  for (const name of ['nexus', 'moa', 'quality', 'normal', 'voice', 'screen', 'emoji', 'checkpoints', 'stop']) {
    const resolved = resolveSlashCommandMessage(`/${name}`, options);
    assert(resolved, `/${name} should resolve`);
    assertEqual(resolved.localAction, 'composer', `/${name} stays local`);
    assertEqual(resolved.message, '', `/${name} never fabricates a model prompt`);
    assertEqual(resolveSlashCommandMessage(`Please inspect the /${name} route.`, options), null, 'ordinary prose stays intact');
  }
});

test('runtime slash arguments are explicit and preserve the remaining draft', () => {
  assertEqual(resolveComposerCommandInput('nexus', 'on keep my draft').argument, 'on', 'Nexus enables explicitly');
  assertEqual(resolveComposerCommandInput('nexus', 'off keep my draft').message, 'keep my draft', 'only consumes the argument');
  assertEqual(resolveComposerCommandInput('quality', 'code-ultra').argument, 'codeUltra', 'readable quality spelling');
  assertEqual(resolveComposerCommandInput('quality', 'researchUltra').argument, 'researchUltra', 'wire spelling works too');
  assertEqual(resolveComposerCommandInput('moa', 'cross-model-code-review').argument, 'crossModelCodeReview', 'readable MoA preset');
  assertEqual(resolveComposerCommandInput('nexus', 'unknown').invalidArgument, true, 'invalid arguments cannot toggle a mode');
  assertEqual(resolveComposerCommandInput('quality', '').argument, undefined, 'bare quality opens its chooser');
  assertEqual(resolveComposerCommandInput('model', 'keep all text').message, 'keep all text', 'non-parameter commands preserve draft');
});

test('registered button actions automatically become slash commands without overriding curated commands', () => {
  const options = buildSlashCommandOptions([], [], ['browser', 'terminal', 'sidebar', 'reasoning', 'nexus'].map(name => ({ id: `chat.${name}`, title: name, keywords: name })));
  for (const name of ['browser', 'terminal', 'sidebar', 'reasoning']) {
    const resolved = resolveSlashCommandMessage(`/${name}`, options);
    assertEqual(resolved?.localAction, 'composer', `/${name} runs locally`);
    assertEqual(resolved?.command.appCommandId, `chat.${name}`, 'keeps the registered action identity');
  }
  assertEqual(options.filter(option => option.name === 'nexus').length, 1, 'curated command is not duplicated');
  assert(options.find(option => option.name === 'nexus')?.description.includes('on|off'), 'curated argument help remains intact');
});

test('builds direct skill slash commands', () => {
  const options = buildSlashCommandOptions([skill()], []);
  const matches = getMatchingSlashCommands(options, 'front');
  const frontend = matches.find((option) => option.skillId === 'builtin-frontend-design');
  assert(frontend, 'frontend skill command should be returned');
  assertEqual(frontend.name, 'frontend-design', 'skill command uses readable slash slug');
});

test('resolves skill command into a pinned skill and clean prompt', () => {
  const options = buildSlashCommandOptions([skill()], []);
  const resolved = resolveSlashCommandMessage('/frontend-design build a dense dashboard', options);
  assert(resolved, 'skill slash command should resolve');
  assertEqual(resolved.skillIds[0], 'builtin-frontend-design', 'skill id is pinned');
  assert(
    resolved.message.includes('Use frontend-design for this UI task.'),
    'default skill prompt should be expanded',
  );
  assert(resolved.message.includes('build a dense dashboard'), 'user task should be preserved');
});

test('resolves workflow command templates', () => {
  const options = buildSlashCommandOptions([], [
    {
      id: 'research_verify',
      label: 'Research + Verify',
      description: 'Evidence workflow.',
      promptTemplate: 'Run research.\n\nGoal:\n{{input}}',
    },
  ]);
  const resolved = resolveSlashCommandMessage('/workflow:research_verify model routing', options);
  assert(resolved, 'workflow slash command should resolve');
  assertEqual(resolved.skillIds.length, 0, 'workflow command does not pin skills');
  assert(resolved.message.includes('spawn_subagent_batch'), 'workflow prompt requires batch tool');
  assert(resolved.message.includes('workflow_template: research_verify'), 'workflow prompt includes template id');
  assert(resolved.message.includes('batch_goal:'), 'workflow prompt includes batch goal key');
  assert(resolved.message.includes('Run research.\n\nGoal:\nmodel routing'), 'workflow template is expanded');
});

test('resolves compact as a local command', () => {
  const options = buildSlashCommandOptions([], []);
  const resolved = resolveSlashCommandMessage('/compact', options);
  assert(resolved, 'compact should resolve');
  assertEqual(resolved.localAction, 'compact', 'compact is local action');
  assertEqual(resolved.message, '', 'compact has no message body');
});

test('resolves both pet dialects as local-only commands', () => {
  const options = buildSlashCommandOptions([], []);
  for (const input of ['/pets show', '/pet select nexa-cat']) {
    const resolved = resolveSlashCommandMessage(input, options);
    assert(resolved, `${input} should resolve`);
    assertEqual(resolved.localAction, 'companion', `${input} is handled locally`);
    assertEqual(resolved.skillIds.length, 0, `${input} never pins a model skill`);
  }
  assertEqual(
    resolveSlashCommandMessage('/pets show', options)?.message,
    'show',
    'pet action is passed to the native controller without slash syntax',
  );
});

test('resolves goal into a goal-oriented prompt', () => {
  const options = buildSlashCommandOptions([], []);
  const resolved = resolveSlashCommandMessage('/goal ship offline sync', options);
  assert(resolved, 'goal should resolve');
  assertEqual(resolved.skillIds.length, 0, 'goal does not pin skills');
  assertEqual(resolved.displayMessage, 'ship offline sync', 'goal display hides slash syntax');
  assertEqual(resolved.artifact.kind, 'goal', 'goal uses dedicated artifact kind');
  assertEqual(resolved.artifact.objective, 'ship offline sync', 'goal artifact records objective');
  assert(resolved.message.includes('success criteria'), 'goal prompt asks for success criteria');
  assert(resolved.message.includes('durable conversation goal'), 'goal prompt makes the objective persistent');
  assert(resolved.message.includes('update_goal'), 'goal prompt requires an explicit lifecycle transition');
  assert(resolved.message.includes('ship offline sync'), 'goal preserves user objective');
});

test('resolves goal clear into a terminal goal artifact', () => {
  const options = buildSlashCommandOptions([], []);
  const resolved = resolveSlashCommandMessage('/goal clear', options);
  assert(resolved, 'goal clear should resolve');
  assertEqual(resolved.artifact.kind, 'goal', 'goal clear keeps the dedicated artifact kind');
  assertEqual(resolved.artifact.status, 'cleared', 'goal clear closes the durable goal');
  assertEqual(resolved.message, 'Clear the active conversation goal.', 'goal clear avoids a new execution prompt');
});

test('keeps the latest goal active across assistant replies until replaced or completed', () => {
  const active = getActiveGoalContext([
    message('g1', 'user', 'ship offline sync', {
      kind: 'goal',
      objective: 'ship offline sync',
      status: 'active',
    }),
    message('a1', 'assistant', 'Initial plan complete.'),
    message('u2', 'user', 'continue implementation'),
  ]);

  assert(active, 'active goal should survive a completed assistant turn');
  assertEqual(active.objective, 'ship offline sync', 'active goal objective is preserved');
  assertEqual(active.sourceMessageId, 'g1', 'active goal points to the original goal message');

  const replaced = getActiveGoalContext([
    message('g1', 'user', 'ship offline sync', {
      kind: 'goal',
      objective: 'ship offline sync',
      status: 'active',
    }),
    message('g2', 'user', 'fix release publishing', {
      kind: 'goal',
      objective: 'fix release publishing',
      status: 'active',
    }),
  ]);

  assert(replaced, 'replacement goal should become active');
  assertEqual(replaced.objective, 'fix release publishing', 'latest goal wins');

  const completed = getActiveGoalContext([
    message('g1', 'user', 'ship offline sync', {
      kind: 'goal',
      objective: 'ship offline sync',
      status: 'active',
    }),
    message('g2', 'user', 'mark done', {
      kind: 'goal',
      objective: 'ship offline sync',
      status: 'complete',
    }),
  ]);

  assertEqual(completed, null, 'terminal goal artifact clears active context');
});

test('goal controls stay local and resume preserves the original goal across paged history', () => {
  const options = buildSlashCommandOptions([], []);
  const resolve = (text: string) => resolveSlashCommandMessage(text, options);
  assertEqual(resolve('/goal')?.goalAction, 'status', 'empty command must never create an objective');
  assertEqual(resolve('/goal pause')?.goalAction, 'pause', 'pause stays local');
  assertEqual(resolve('/goal clear')?.goalAction, 'clear', 'clear stays local');
  assertEqual(resolve('/goal resume 0')?.goalAction, 'usage', 'zero allowance is invalid');
  assertEqual(resolve('/goal resume 7')?.artifact.continuationLimit, 7, 'resume can renew an allowance');
  assertEqual(resolve('/goal --turns 2 修复同步')?.artifact.objective, '修复同步', 'preserve goal text');
  assertEqual(resolve('/goal edit revised objective')?.artifact.objective, 'revised objective', 'edited objective');
  assertEqual(resolve('please explain /goal pause'), null, 'prose must not change an objective');
  const goal = activeGoalFromSnapshot({
    id: 'g1', conversationId: 'thread', note: null, continuations: 2, continuationLimit: 7,
    objective: 'ship offline sync',
    status: 'paused',
    sourceMessageId: 'initial',
    createdAt: '2026-06-26T00:00:00.000Z',
  });
  assertEqual(goal?.status, 'paused', 'a paused goal stays paused');
  assertEqual(goal?.sourceMessageId, 'initial', 'status belongs to the correct turn');
});

test('does not expose question cards as a user slash command', () => {
  const options = buildSlashCommandOptions([], []);
  assertEqual(options.some((option) => option.name === 'ask'), false, 'ask is agent-only');
  assertEqual(resolveSlashCommandMessage('/ask clarify deployment', options), null, 'ask does not resolve');
});

test('resolves an activated command without keeping slash syntax in the input', () => {
  const options = buildSlashCommandOptions([skill()], []);
  const selected = options.find((option) => option.skillId === 'builtin-frontend-design');
  assert(selected, 'skill command should exist');

  const resolved = resolveSlashCommandSelection(selected, 'build a dense dashboard');

  assertEqual(resolved.skillIds[0], 'builtin-frontend-design', 'selected skill stays pinned');
  assert(resolved.message.includes('build a dense dashboard'), 'plain input is expanded through selection');
});

test('resolves plan as execution mode without prompt expansion', () => {
  const options = buildSlashCommandOptions([], []);
  const resolved = resolveSlashCommandMessage('/plan build the reporting dashboard', options);
  assert(resolved, 'plan should resolve');
  assertEqual(resolved.executionMode, 'plan', 'plan enters plan execution mode');
  assertEqual(resolved.message, 'build the reporting dashboard', 'plan preserves the user goal');
  assertEqual(resolved.skillIds.length, 0, 'plan does not pin skills');
  assertEqual(resolved.artifact.executionMode, 'plan', 'plan artifact records execution mode');
});

async function main(): Promise<void> {
  for (const { name, fn } of tests) {
    await fn();
    console.log(`ok - ${name}`);
  }
}

void main();
