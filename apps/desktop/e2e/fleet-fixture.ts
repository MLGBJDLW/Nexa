import type { Page } from '@playwright/test';

export async function publishFleetCandidates(page: Page, conversationId: string) {
  await page.evaluate(id => {
    const native = (window as any).__TAURI_INTERNALS__;
    const invoke = native.invoke;
    const rows = ['First version', 'Second version'].map((label, index) => ({
      conversationId: id, id: 'candidate-' + index, label, status: 'ready',
      mode: index === 0 ? 'git_worktree' : 'artifact_staging', summary: 'brief.md | 2 ++\n1 file changed',
    }));
    const decisions: unknown[] = [];
    Object.assign(window, { __fleetDecisions: decisions });
    native.invoke = async (cmd: string, args: Record<string, unknown>) => {
      if (cmd === 'list_worker_candidates_cmd') return rows.filter(row => (!args.conversationId || row.conversationId === args.conversationId) && row.status === 'ready');
      if (cmd === 'read_worker_candidate_diff_cmd') return { text: '@@ -1 +1 @@\n-old title\n+Board brief', truncated: false };
      if (cmd === 'decide_worker_candidate_cmd') {
        const row = rows.find(row => row.id === args.id && row.conversationId === args.conversationId);
        if (!row) throw new Error('Unknown candidate');
        row.status = args.accept ? 'accepted' : 'discarded';
        decisions.push(args);
        return row;
      }
      return invoke(cmd, args);
    };
    window.dispatchEvent(new Event('nexa:workspace-changed'));
  }, conversationId);
}
