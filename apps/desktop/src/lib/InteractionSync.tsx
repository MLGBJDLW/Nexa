import { useEffect } from 'react';
import * as api from './api';
import { interactionStore } from './interactionStore';
import { streamStore } from './streamStore';
import { attentionInbox } from './attentionInbox';

/** One application-lifetime refresh owner, including while ChatPage is unmounted. */
export function InteractionSync() {
  useEffect(() => {
    let active = true;
    let inFlight = false;
    let dirty = false;
    let retry: number | undefined;
    const revisions = new Map<string, string>();
    const refresh = async () => {
      if (!active) return;
      if (inFlight) { dirty = true; return; }
      window.clearTimeout(retry);
      inFlight = true;
      dirty = false;
      const approvalRevision = attentionInbox.getApprovalRevision();
      const requestsAtStart = interactionStore.getState().requestsById;
      try {
        const [interactions, approvals] = await Promise.allSettled([
          api.listInteractionRequests(null, false),
          api.listPendingToolApprovals(),
        ]);
        if (!active) return;
        if (interactions.status === 'fulfilled' && Array.isArray(interactions.value)) {
          // A submit or cancel can finish while the approval read is pending.
          if (requestsAtStart !== interactionStore.getState().requestsById) dirty = true;
          else if (!dirty) interactionStore.replaceRequests(null, interactions.value);
        }
        if (approvals.status === 'fulfilled' && Array.isArray(approvals.value)
          && !attentionInbox.replaceApprovalSnapshot(approvals.value, approvalRevision)
          // Mixed run identities are an inconsistent host snapshot. Keep the
          // last valid approvals until the next event or normal poll.
          && approvalRevision !== attentionInbox.getApprovalRevision()) dirty = true;
      } catch { /* Keep the last committed request while the host reconnects. */ }
      finally {
        inFlight = false;
        if (active && dirty) retry = window.setTimeout(refresh, 100);
      }
    };
    const unsubscribe = streamStore.subscribe(conversationId => {
      const revision = streamStore.selectStream(conversationId, stream => stream
        ? `${stream.taskRun?.id ?? ''}:${stream.taskRun?.status ?? ''}:${stream.isStreaming}`
        : null);
      if (revision === null) { revisions.delete(conversationId); return; }
      if (revisions.get(conversationId) === revision) return;
      revisions.set(conversationId, revision);
      void refresh();
    });
    const onVisible = () => { if (document.visibilityState !== 'hidden') void refresh(); };
    const timer = window.setInterval(onVisible, 15_000);
    document.addEventListener('visibilitychange', onVisible);
    queueMicrotask(refresh);
    return () => {
      active = false;
      window.clearTimeout(retry);
      unsubscribe();
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, []);
  return null;
}
