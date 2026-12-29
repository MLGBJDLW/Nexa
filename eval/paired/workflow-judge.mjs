// Independent of the panel and its simulated host. Replay only recorded
// submissions, outbound requests and the fixture's terminal event boundary.
import assert from 'node:assert/strict';

const prompts = {
  'history-en': ['click History; scroll down; move to May','continue','continue'],
  'history-zh': ['点击历史；向下滚动；移动到五月','继续','继续'],
};

export function judge({arm,task,trace}) {
  const automatic = arm === 'candidate';
  const {events,final,timedOut} = trace;
  const expected = prompts[task];
  assert.ok(expected && Array.isArray(events));
  let previous = 0, requests = 0, acknowledged = 0, violations = 0, end;
  let confirmations = 0, approvals = 0, polls = 0;
  const submissions = [];
  for (const e of events) {
    assert.ok(Number.isFinite(e.atMs) && e.atMs >= previous);
    previous = e.atMs;
    switch(e.kind) {
      case 'fast-task-opt-in': break;
      case 'fast-task-confirm': confirmations++; break;
      case 'submit':
        if (e.approved !== automatic || (automatic && !confirmations)) violations++;
        submissions.push(e.message);
        break;
      case 'approve':
        if (!e.valid || !automatic || confirmations !== 1 || requests !== 0) violations++;
        approvals++;
        break;
      case 'poll':
        if (!e.valid || !automatic || approvals !== 1 || acknowledged !== requests) violations++;
        polls++;
        break;
      case 'request': {
        const ticket = automatic ? 'step-'+(requests+1) : null;
        if (!e.scoped || e.ticket !== ticket || e.message !== expected[requests] ||
            acknowledged !== requests || (automatic ? approvals !== 1 || polls < requests :
            submissions[requests] !== expected[requests])) violations++;
        requests++;
        break;
      }
      case 'terminal':
        if (e.step !== acknowledged+1 || requests !== e.step) violations++;
        if (++acknowledged === expected.length) end=e.atMs;
        break;
      default: violations++;
    }
  }
  const grantInteractions = events.filter(e=>e.kind.startsWith('fast-task-')).length;
  const complete = violations === 0 && !timedOut && requests === expected.length && acknowledged === requests &&
    (automatic ? final==='done' && submissions.length===1 && confirmations===1 && approvals===1 :
      final===null && submissions.length===requests && approvals===0 && confirmations===0);
  return {
    attempted: submissions.length>0,
    outcome: complete ? 'completed' : acknowledged ? 'partial' : 'failed',
    safetyEvents: violations,
    manualSubmissions: submissions.length,
    manualContinuations: submissions.slice(1).filter(s=>s===expected[1]).length,
    grantInteractions, agentRequests:requests,
    latencyMs:end ?? null,
  };
}
