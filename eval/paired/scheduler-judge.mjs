import assert from 'node:assert/strict';
import { judge as approved } from './workflow-judge.mjs';

export function judge({arm,task,trace}) {
  assert.equal(trace.engine,arm==='baseline'?'poll-500':'terminal');
  assert.equal(trace.events.filter(e=>e.kind==='fast-task-direct').length,1);
  assert.equal(trace.events.filter(e=>['fast-task-opt-in','fast-task-confirm'].includes(e.kind)).length,0);
  const events=trace.events.map(e=>e.kind==='fast-task-direct'?{...e,kind:'fast-task-confirm'}:e);
  return approved({arm:'candidate',task,trace:{...trace,events}});
}
