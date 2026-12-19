import { useMemo, useState } from 'react';
import { listWorkflowAutomations } from './api';
import { useForegroundRead } from './useForegroundRead';
import type { WorkflowAutomation } from '../types/workflows';

/** One projection for the entire chat surface, never a poll per sidebar row. */
export function useConversationSchedules(revision: string) {
  const [tasks, setTasks] = useState<WorkflowAutomation[]>([]);
  const refresh = useForegroundRead(listWorkflowAutomations, values => {
    if (!Array.isArray(values)) return;
    const next = values.filter(task => task.triggerKind === 'schedule');
    setTasks(current => !current.length && !next.length ? current : next);
  }, { event: 'nexa:schedules-changed', pollMs: 60_000, revision });
  const byConversation = useMemo(() => {
    const grouped = new Map<string, WorkflowAutomation[]>();
    for (const task of tasks) {
      const id = task.conversationId ?? task.scheduleConfig.executionPolicy.conversationId;
      if (!id) continue;
      const group = grouped.get(id) ?? [];
      group.push(task);
      grouped.set(id, group);
    }
    for (const group of grouped.values()) group.sort((a, b) => Number(b.enabled) - Number(a.enabled)
      || (a.nextRunAt ?? '').localeCompare(b.nextRunAt ?? '') || a.name.localeCompare(b.name));
    return grouped;
  }, [tasks]);
  return { byConversation, refresh };
}
