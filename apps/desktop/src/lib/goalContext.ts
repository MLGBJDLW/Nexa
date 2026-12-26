import type { ConversationMessage } from "../types/conversation";
import type { ToolCallEvent } from "./streaming/protocol";

export type GoalLifecycleStatus =
  | "active"
  | "blocked"
  | "paused"
  | "complete"
  | "cleared";

export interface ActiveGoalContext {
  id?: string;
  continuations?: number;
  continuationLimit?: number | null;
  objective: string;
  status: Extract<GoalLifecycleStatus, "active" | "blocked" | "paused">;
  sourceMessageId: string;
  createdAt: string;
}

export interface GoalSnapshot {
  id: string;
  conversationId: string;
  objective: string;
  status: Exclude<GoalLifecycleStatus, "cleared">;
  createdAt: string;
  sourceMessageId: string | null;
  continuations: number;
  continuationLimit: number | null;
  note: string | null;
}

export type GoalControl = "status" | "pause" | "clear";

export const goalStatusKeys = {
  active: "chat.goalStatusActive",
  blocked: "chat.goalStatusBlocked",
  paused: "chat.goalStatusPaused",
  complete: "chat.goalStatusComplete",
} as const;

export function goalSummary(goal: GoalSnapshot | null, t: (key: import("../i18n/types").TranslationKey) => string) {
  if (!goal) return t("chat.slashCommand.goal.description");
  const count = goal.continuationLimit ? `${goal.continuations}/${goal.continuationLimit}` : goal.continuations;
  return [
    `${t(goalStatusKeys[goal.status])} · ${t("chat.goalContinuations")} ${count}`,
    goal.objective,
    goal.note,
  ].filter(Boolean).join("\n");
}

export function activeGoalFromSnapshot(goal: GoalSnapshot | null): ActiveGoalContext | null {
  if (!goal || goal.status === "complete") return null;
  return { ...goal, status: goal.status, sourceMessageId: goal.sourceMessageId ?? "" };
}

const GOAL_ARTIFACT_KINDS = new Set(["goal", "agentGoal"]);
const TERMINAL_GOAL_STATUSES = new Set(["complete", "completed", "clear", "cleared", "cancelled", "canceled"]);

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? value as Record<string, unknown>
    : null;
}

function artifactObjective(artifacts: Record<string, unknown>, fallback: string): string {
  const objective = artifacts.objective;
  if (typeof objective === "string" && objective.trim().length > 0) {
    return objective.trim();
  }
  return fallback.trim();
}

function artifactStatus(artifacts: Record<string, unknown>): GoalLifecycleStatus {
  const raw = artifacts.status;
  if (typeof raw !== "string") return "active";
  const normalized = raw.trim().toLowerCase();
  if (normalized === "paused") return "paused";
  if (normalized === "blocked") return "blocked";
  if (TERMINAL_GOAL_STATUSES.has(normalized)) {
    return normalized === "cleared" || normalized === "clear" ? "cleared" : "complete";
  }
  return "active";
}

function findGoalArtifact(value: unknown, depth = 0): Record<string, unknown> | null {
  if (depth > 5) return null;
  const record = asRecord(value);
  if (record) {
    const kind = typeof record.kind === "string" ? record.kind : null;
    if (kind && GOAL_ARTIFACT_KINDS.has(kind)) return record;
    for (const key of ["artifacts", "goal", "data", "toolOutput"]) {
      if (!(key in record)) continue;
      const nested = findGoalArtifact(record[key], depth + 1);
      if (nested) return nested;
    }
  }
  if (Array.isArray(value)) {
    for (let index = value.length - 1; index >= 0; index -= 1) {
      const nested = findGoalArtifact(value[index], depth + 1);
      if (nested) return nested;
    }
  }
  return null;
}

export function getActiveGoalContext(
  messages: ConversationMessage[],
  toolCalls: ToolCallEvent[] = [],
): ActiveGoalContext | null {
  let current: ActiveGoalContext | null = null;
  const applyArtifact = (
    value: unknown,
    fallbackObjective: string,
    sourceMessageId: string,
    createdAt: string,
  ) => {
    const artifacts = findGoalArtifact(value);
    if (!artifacts) return;
    if (artifacts.status === "resume") {
      if (current) current = { ...current, status: "active" };
      return;
    }
    const status = artifactStatus(artifacts);
    if (status === "complete" || status === "cleared") {
      current = null;
      return;
    }
    const objective = artifactObjective(artifacts, fallbackObjective);
    if (!objective) return;
    current = { objective, status, sourceMessageId: typeof artifacts.sourceMessageId === "string" ? artifacts.sourceMessageId : sourceMessageId, createdAt };
  };

  for (const message of messages) {
    applyArtifact(message.artifacts, message.content, message.id, message.createdAt);
  }
  for (const call of toolCalls) {
    applyArtifact(call.artifacts, "", call.callId, "");
  }
  return current;
}
