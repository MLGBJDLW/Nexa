import type { WorkflowAutomation } from "../../types/workflows";
import { memo, useMemo } from 'react';
import type {
  AgentTaskRun,
  AgentTaskRunEvent,
  ConversationMessage,
} from '../../types/conversation';
import type { ToolCallEvent } from '../../lib/streaming/protocol';
import type { ActiveGoalContext } from '../../lib/goalContext';
import {
  extractPlanArtifact,
  findLatestPlanArtifact,
  findLatestSubtaskArtifacts,
  type SubtaskRunArtifact,
} from '../../lib/taskArtifacts';
import { PlanPanel, PlanProgressPanel, SubtaskRow } from './TaskPanels';
import { SubagentDock } from './SubagentDock';
import { ChatWorkspaceDock } from '../../features/fleet/ChatWorkspaceDock';
import { useGitWorkspace } from '../../lib/gitWorkspace';
import { ChatFleet, type ChatFleetContext } from '../../features/fleet/ChatFleet';
import { GitWorkspaceDetails } from './GitWorkspaceDetails';
import { ConversationSchedules } from './ConversationSchedules';
import { useTranslation } from '../../i18n';

interface TaskBoardProps {
  workerWorkspace?: { task: SubtaskRunArtifact; onClose: () => void; onStatus: (id:string,status:string) => void; drafts: Map<string,string> };
  fleet?: ChatFleetContext;
  schedules?: readonly WorkflowAutomation[];
  onSchedulesRefresh?: () => void;
  conversationId?: string | null;
  isStreaming?: boolean;
  sourceRevision?: string;
  messages: ConversationMessage[];
  toolCalls: ToolCallEvent[];
  taskRun?: AgentTaskRun | null;
  taskEvents?: AgentTaskRunEvent[];
  goal?: ActiveGoalContext | null;
  onOpenSubagent?: (subtask: SubtaskRunArtifact) => void;
  subagentStatuses?: Record<string, string>;
}

export const TaskBoard = memo(function TaskBoard({
  fleet,
  schedules = [],
  onSchedulesRefresh,
  conversationId,
  isStreaming = false,
  sourceRevision = '',
  messages,
  toolCalls,
  taskRun,
  taskEvents = [],
  goal = null,
  onOpenSubagent,
  workerWorkspace,
  subagentStatuses,
}: TaskBoardProps) {
  const { t } = useTranslation();
  const git = useGitWorkspace(conversationId, isStreaming, `${sourceRevision}:${messages.length}:${toolCalls.filter(call => call.status !== 'running').length}`);
  const plan = useMemo(
    () => findLatestUpdatePlanArtifact(messages, toolCalls)
      ?? findLatestPlanArtifact(messages, toolCalls, taskRun?.plan),
    [messages, taskRun?.plan, toolCalls],
  );
  const subtasks = useMemo(
    () => findLatestSubtaskArtifacts(
      taskRun?.userMessageId && messages.some(message => message.id === taskRun.userMessageId)
        ? messages.slice(messages.findIndex(message => message.id === taskRun.userMessageId))
        : messages,
      toolCalls,
      taskRun?.artifacts,
      taskEvents,
      isStreaming,
    ),
    [messages, taskEvents, taskRun?.artifacts, taskRun?.userMessageId, toolCalls, isStreaming],
  );

  const hasGitContext = git.checkedSources > 0 || git.issues.length > 0 || !!git.error;
  const visiblePlan = plan?.routeKind === 'DirectResponse' ? null : plan;
  const workers = subtasks.map((task): SubtaskRunArtifact => {
    const live = subagentStatuses?.[task.rowId || task.lifecycleId || task.id];
    if (!live) return task;
    const active = ['queued', 'running', 'cancelling'].includes(live);
    return { ...task, status: live === 'cancelling' ? 'running' : live === 'orphaned' ? 'failed' : live, runtimeState: active ? 'live' : 'terminal' };
  });
  const renderCapsule = (openFleet?: () => void, expanded?: boolean) => (visiblePlan || goal || workers.length > 0 || hasGitContext || schedules.length > 0) ? (
    <div
      data-testid="task-board"
      className="pointer-events-none absolute right-3 top-14 z-20 w-[min(22rem,calc(100%-1.5rem))] md:right-4"
    >
      <PlanProgressPanel openFleet={openFleet} fleetExpanded={expanded} schedules={schedules} onSchedulesRefresh={onSchedulesRefresh} key={conversationId} plan={visiblePlan} goal={goal} subtasks={workers} git={git} conversationId={conversationId} onOpenSubagent={onOpenSubagent} />
    </div>
  ) : null;
  if (!fleet || !conversationId) return renderCapsule();
  return <><ChatFleet context={fleet} conversationId={conversationId} renderCapsule={renderCapsule}
    isolated={workers.some(worker => worker.runtimeState === 'live' && ['git_worktree', 'artifact_staging'].includes(worker.isolation ?? ''))}
    revision={[taskRun?.updatedAt, messages.length, toolCalls.filter(call => call.status !== 'running').length].join(':')}
    streaming={isStreaming} liveWorkers={workers.filter(worker => worker.runtimeState === 'live' && ['running', 'queued', 'cancelling'].includes(worker.status))
      .map(worker => worker.rowId || worker.lifecycleId || worker.id)}>
    {workers.length > 0 && <section className="space-y-2"><h2 className="text-sm font-semibold">{t('chat.subtasksLabel')}</h2>
      <ul className="space-y-3">{workers.map(worker => <SubtaskRow key={worker.id} subtask={worker} onOpen={onOpenSubagent}/>)}</ul></section>}
    {goal && <p className="break-words text-sm font-semibold">{goal.objective}</p>}
    {visiblePlan && <PlanPanel plan={visiblePlan} compact/>}
    {schedules.length > 0 && <ConversationSchedules tasks={schedules} onRefresh={onSchedulesRefresh}/>}
    {hasGitContext && <GitWorkspaceDetails conversationId={conversationId} {...git} onRefresh={git.refresh}/>}
  </ChatFleet>
    {fleet.host && workerWorkspace && <ChatWorkspaceDock host={fleet.host} title={t('chat.subagentWorkspace')} onClose={workerWorkspace.onClose} focusOnOpen={false} worker>
      <SubagentDock key={workerWorkspace.task.rowId || workerWorkspace.task.id} conversationId={conversationId} subtask={workerWorkspace.task}
        workers={workers} onSelect={onOpenSubagent} onClose={workerWorkspace.onClose} onStatus={workerWorkspace.onStatus} drafts={workerWorkspace.drafts}/>
    </ChatWorkspaceDock>}
  </>;
});

function isUpdatePlanTool(toolName: string | null | undefined) {
  return toolName?.trim().toLowerCase() === 'update_plan';
}

function findLatestUpdatePlanArtifact(
  messages: ConversationMessage[],
  toolCalls: ToolCallEvent[],
) {
  for (let i = toolCalls.length - 1; i >= 0; i -= 1) {
    const call = toolCalls[i];
    if (!isUpdatePlanTool(call.toolName)) continue;
    const artifact = extractPlanArtifact(call.artifacts);
    if (artifact) return artifact;
  }

  const updatePlanCallIds = new Set<string>();
  for (const message of messages) {
    for (const call of message.toolCalls) {
      if (isUpdatePlanTool(call.name)) {
        updatePlanCallIds.add(call.id);
      }
    }
  }

  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const message = messages[i];
    const hasUpdatePlanCall =
      message.toolCalls.some(call => isUpdatePlanTool(call.name))
      || (message.toolCallId ? updatePlanCallIds.has(message.toolCallId) : false);

    if (!hasUpdatePlanCall) continue;
    const artifact = extractPlanArtifact(message.artifacts);
    if (artifact) return artifact;
  }

  return null;
}
