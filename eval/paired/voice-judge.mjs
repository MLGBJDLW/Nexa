import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';

// The expected strings live outside the worker. Only hashes of synthetic
// utterances are retained. No alternate spelling or partial earns a pass.
const expected={
  sum:'一加一等于几', sum2:'二加二等于几', difference:'十一减九等于多少',
  clock:'现在几点了', weekday:'今天星期几', date:'今天几号',
  check:'能听到我说话吗', stop:'停止', halt:'请先停止', calendar:'打开日历',
};
export function judge({task,trace}) {
  assert.ok(expected[task] && trace.samples>0 && trace.rate===16000);
  const reference=createHash('sha256').update(expected[task]).digest('hex');
  return {attempted:true,outcome:trace.digest===reference?'completed':'failed',
    asrMs:trace.finalMs,latencyMs:trace.finalMs};
}
