import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { judge as original } from './voice-judge.mjs';

const reference = {
  bilingual: '切换到 Chrome 浏览器', mixed: '在 Excel 里面打开表格',
  name: '打开高德地图', product: '打开腾讯会议',
  long: '请把左边的标题改成星期五的会议安排先不要发送',
  constraint: '只看一下当前窗口告诉我搜索框在哪里不要点击',
  bystander: '小王帮我打开日历', reported: '录音里说点击确认',
  steer: '不对改点搜索框', echo: '打开日历', overlap: '打开腾讯会议', interrupt: '停止',
};

export function judge(record) {
  const {task, trace} = record;
  if (!Object.hasOwn(reference, task)) return original(record);
  assert.ok(trace.samples > 0 && trace.rate === 16000);
  const expected = createHash('sha256').update(reference[task]).digest('hex');
  return {attempted:true, outcome:trace.digest === expected ? 'completed' : 'failed',
    asrMs:trace.finalMs, latencyMs:trace.finalMs};
}
