import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compactControlReply, firstControlSentence, visibleControlReply } from '../src/features/computerUse/fastReply.ts';

test('plans and tool payloads never become captions or voice previews', () => {
  const plan = '<proposed_plan>\n# 计划\n' + '检查桌面。'.repeat(110) + '</proposed_plan>';
  for (const raw of [plan, '<proposed_pla', '<proposed_plan>不完整的计划', '<think>去检查', '<tool_use name="click">private',
    'Tool use: computer_use\n{"action":"click","x":10}', '正在核查结果…', 'to=functions.computer_use']) {
    assert.equal(visibleControlReply(raw), '');
    assert.equal(compactControlReply(raw), '');
    assert.equal(firstControlSentence(raw), undefined);
  }
  assert.equal(compactControlReply(plan+'\n无法打开 Chrome，请先确认浏览器权限。'), '无法打开 Chrome，请先确认浏览器权限。');
  assert.equal(compactControlReply('已打开。<tool_call>{"text":"private"}</tool_call> 还需要登录。'), '已打开。 还需要登录。');
  assert.equal(compactControlReply('Tool use is a feature of this model.'),'Tool use is a feature of this model.');
});

test('multiline and unfinished records hide nested private fields but keep the result', () => {
  const record = JSON.stringify({type:'tool_use', input:{text:'quoted } { and "nested"',count:2}},null,2);
  assert.equal(compactControlReply(record+'\nThe draft has not been sent.'), 'The draft has not been sent.');
  assert.equal(compactControlReply('请确认收件人。\n'+record.slice(0,-5)), '请确认收件人。');
  assert.equal(compactControlReply('Calendar is in the top row. Click its title to open it.'), 'Calendar is in the top row. Click its title to open it.');
});

test('short captions keep late blockers and long answers remain available in full', () => {
  const raw = '资料已经整理。'+'这里是一般说明。'.repeat(40)+'无法确认是否发送，请核对。';
  assert.equal(visibleControlReply(raw),raw);
  assert.equal(compactControlReply(raw),'资料已经整理。无法确认是否发送，请核对。');
  assert.equal(compactControlReply('时间是 15:30。地点在二楼。还有什么需要我查？'),'时间是 15:30。还有什么需要我查？');
  assert.ok(Array.from(compactControlReply('很长'.repeat(130))).length <= 80);
  assert.ok(compactControlReply('long answer '.repeat(60)).length <= 160);
});

test('delivery failures outrank generic questions and survive long clauses', () => {
  assert.equal(compactControlReply('草稿已写好。还需要修改吗？尚未发送。'),'草稿已写好。尚未发送。');
  assert.equal(compactControlReply('信息已填好。是否继续？未提交。'),'信息已填好。未提交。');
  assert.equal(compactControlReply('草稿已整理。需要确认吗？请确认收件人。发送失败。'),'草稿已整理。发送失败。');
  assert.equal(compactControlReply('Draft ready. Anything else? The message has not been sent.'),'Draft ready. The message has not been sent.');
  assert.equal(compactControlReply('草稿'.repeat(60)+'，还没有提交。'),'还没有提交。');
});

test('streaming controls and appended tool markers are omitted from the mobile answer', () => {
  for (const text of ['[WAI', '[WAIT] waiting', '[REP', 'Tool us', 'assistant to=', '<reasoning>reading</reasoning>', '工具结果：内部记录']) {
    assert.equal(visibleControlReply(text), '');
  }
  assert.equal(visibleControlReply('[REPLY] 已打开。Tool use: computer_use'), '已打开。');
  assert.equal(visibleControlReply('Opened. assistant to=functions.computer_use'), 'Opened.');
  assert.equal(visibleControlReply('已打开。工具调用：click'), '已打开。');
  assert.equal(visibleControlReply('The tool use is optional.'), 'The tool use is optional.');
});
