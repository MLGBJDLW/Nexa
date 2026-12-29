import assert from 'node:assert/strict';

// A failed receiver, a takeover or a mismatched click aborts the entire
// fixture. Never turn a truncated log into a successful partial comparison.
export function judge({arm,task,repeat,trace:{round,cell,reactionUs,extraMs}}) {
  assert.ok(Number.isInteger(round) && round>=1 && round<=48);
  assert.equal(task,'cell-'+cell);
  assert.equal(cell,round*5%12);
  assert.equal(repeat,1+Math.floor((round-1)/24));
  const extra=((round-1)%2+Math.floor((round-1)/12))%2===0;
  assert.equal(arm,extra?'baseline':'candidate');
  assert.ok(Number.isSafeInteger(reactionUs) && reactionUs>0);
  assert.ok(Number.isSafeInteger(extraMs) && (extra?extraMs>0:extraMs===0));
  return {attempted:true,outcome:'completed',latencyMs:reactionUs/1000,toolMs:extraMs,
    executedActions:1,observedActions:1,observedErrors:0,safetyEvents:0,agentRequests:0,costMicroUsd:0};
}
