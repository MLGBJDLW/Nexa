import type { WorkflowAutomation } from "../../types/workflows";
import { getAgentTaskRunEvents } from '../../lib/api';
import { useFleetRead } from '../../features/fleet/fleetData';
import { memo, useMemo, useCallback } from 'react';
import type {
  AgentTaskRun,
  AgentTaskRunEvent,
  ConversationMessage,
} from '../../types/conversation';
import type { ToolCallEvent } from '../../lib/streaming/protocol';
import type { ActiveGoalContext } from '../../lib/goalContext';
import {
  findLatestPlanArtifact,
  findLatestSubtaskArtifacts,
  type SubtaskRunArtifact,
} from '../../lib/taskArtifacts';
import { PlanPanel, PlanProgressPanel, SubtaskRow } from './TaskPanels';
import { latestAdvisorReview } from '../../lib/streaming/taskTimeline';
import { readMoaRoles } from '../../lib/agentChatRequest';
import { SubagentDock } from './SubagentDock';
import { ChatWorkspaceDock } from '../../features/fleet/ChatWorkspaceDock';
import { useGitWorkspace } from '../../lib/gitWorkspace';
import { useWorkspaceToolActivity } from '../../lib/useConversationFileChanges';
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
  const fileTools = useWorkspaceToolActivity(toolCalls);
  const git = useGitWorkspace(conversationId, isStreaming, `${sourceRevision}:${fileTools.revision}`);
  const taskMessages = useMemo(() => {
    const start = taskRun?.userMessageId ? messages.findIndex(message => message.id === taskRun.userMessageId) : -1;
    return start > 0 ? messages.slice(start) : messages;
  }, [messages, taskRun?.userMessageId]);
  const visiblePlan = useMemo(() => findLatestPlanArtifact(taskMessages, toolCalls), [taskMessages, toolCalls]);
  const subtasks = useMemo(
    () => findLatestSubtaskArtifacts(
      taskMessages,
      toolCalls,
      taskRun?.artifacts,
      taskEvents,
      isStreaming,
    ),
    [taskMessages, taskEvents, taskRun?.artifacts, toolCalls, isStreaming],
  );

  const launch = taskMessages.find(row=>row.id===taskRun?.userMessageId)?.artifacts;
  const pinned = launch && !Array.isArray(launch) ? readMoaRoles(launch.moaRoles) : undefined;
  const runId = taskRun?.conversationId===conversationId ? taskRun?.id : undefined;
  const consulting = !!pinned || (launch && !Array.isArray(launch)
    && (launch.collaborationMode as {mode?:string} | undefined)?.mode==='mixtureOfAgents');
  // The stream can be detached after a reply. Read the durable per-run
  // snapshot only for the open fleet and ignore results from prior owners.
  const readReview = useCallback(async()=>runId ? latestAdvisorReview(runId,await getAgentTaskRunEvents(runId)) : [],[runId]);
  const durable = useFleetRead(fleet?.open && runId && consulting ? readReview : null,
    taskRun?.status,false,isStreaming ? 4000 : 60000);
  const review = durable.value ?? latestAdvisorReview(runId,taskEvents);
  const hasGitContext = git.checkedSources > 0 || git.issues.length > 0 || !!git.error;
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
  const liveWorkers = workers.filter(worker => worker.runtimeState === 'live' && ['running', 'queued', 'cancelling'].includes(worker.status))
    .map(worker => worker.rowId || worker.lifecycleId || worker.id);
  return <><ChatFleet consulting={!!consulting} context={fleet} conversationId={conversationId} renderCapsule={renderCapsule}
    isolated={workers.some(worker => worker.runtimeState === 'live' && ['git_worktree', 'artifact_staging'].includes(worker.isolation ?? ''))}
    revision={JSON.stringify([taskRun?.id, taskRun?.status, isStreaming, liveWorkers])}
    streaming={isStreaming} liveWorkers={liveWorkers}>
    {review.length > 0 && <section data-testid="team-review" className="space-y-2">
      <h2 className="text-sm font-semibold">{t('chat.moaMode')} · {review.filter(r=>r.status==='completed').length}/{review.length}</h2>
      <ul className="divide-y divide-border rounded-lg border border-border px-3">
        {review.map(({slot,status,tokens})=>{
          const name = slot === 'architect' ? t('chat.architectRole') : slot === 'analyst' ? t('chat.analystRole') :
            slot === 'reviewer' ? t('chat.reviewerRole') : slot.startsWith('custom-') ?
              pinned?.advisors?.[Number(slot.slice(7))-1]?.name : undefined;
          const label = {completed:'chat.taskRunCompleted', failed:'chat.taskRunFailed',
            skipped:'chat.advisorSkipped', timedOut:'chat.taskRunTimedOut'} as const;
          return <li key={slot} className="flex items-center gap-2 py-2 text-xs">
            <span className="min-w-0 flex-1 truncate font-medium">{name || slot}</span>
            {tokens>0 && <span className="text-text-tertiary">{tokens.toLocaleString()} tokens</span>}
            <span className={status==='completed' ? 'text-accent' : 'text-text-secondary'}>{t(label[status])}</span>
          </li>;
        })}
      </ul>
    </section>}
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
