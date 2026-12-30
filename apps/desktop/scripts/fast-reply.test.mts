import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compactControlReply, finalMobileControlReply, firstControlSentence, visibleControlReply } from '../src/features/computerUse/fastReply.ts';
import type { AgentRunEvent } from '../src/types/conversation.ts';

test('mobile display and speech reject missing or blank final bindings without reading unrelated history', async () => {
  const noRead = async () => { throw new Error('No final id can authorize history lookup'); };
  for (const id of [undefined, null, '', '  ', '\n']) {
    const run = {id:'r', status:'completed', finalMessageId:id};
    const done = {runId:'r', kind:'done', payload:{message:{id,content:'Unverified draft'}}} as AgentRunEvent;
    assert.equal(await finalMobileControlReply(run,[done],noRead),'');
  }
  for (const status of ['running','cancelled','failed','paused','awaiting_user_input']) {
    const run = {id:'r',status,finalMessageId:'m'};
    const done = {runId:'r',kind:'done',payload:{message:{id:'m',content:'Unverified draft'}}} as AgentRunEvent;
    assert.equal(await finalMobileControlReply(run,[done],noRead),'');
  }
});

test('mobile reply accepts only the completed run and the exact terminal assistant message', async () => {
  const run = {id:'r',status:'completed',finalMessageId:'m'};
  const done = {runId:'r',kind:'done',payload:{message:{id:'m',content:'[REPLY] Confirmed.'}}} as AgentRunEvent;
  assert.equal(await finalMobileControlReply(run,[done],async () => {throw Error('unexpected history RPC');}), 'Confirmed.');
  const silent = {...done,payload:{message:{id:'m',content:'[WAIT]'}}};
  assert.equal(await finalMobileControlReply(run,[silent],async () => {throw Error('unexpected history RPC');}), '');
  const history = async () => ({messages:[
    {id:'previous',role:'assistant',content:'Previous answer'},
    {id:'m',role:'assistant',content:'Canonical answer'},
  ]});
  for (const event of [
    {...done,runId:'another'},
    {...done,status:'cancelled'},
    {...done,kind:'status',payload:{code:'control_task_continuation',content:'control_task_continuation'}},
    {...done,kind:'outputDelta',payload:{channel:'thinking',delta:'Working draft'}},
    {...done,payload:{message:{id:'different',content:'Unverified draft'}}},
    {...done,payload:{message:{id:'m',role:'user',content:'Not an answer'}}},
    {...done,payload:{message:{id:'m',content:'Cut off'},messageTruncated:true}},
  ]) assert.equal(await finalMobileControlReply(run,[event as AgentRunEvent],history),'Canonical answer');
  for (const item of [
    {role:'assistant',content:'Missing ID'},
    {id:'m',role:'user',content:'User text'},
    {id:'m',role:'assistant',content:'Working',intermediate:true},
    {id:'m',role:'assistant',content:'Incomplete',totalChars:100},
    {id:'m',role:'assistant',content:'Preview',toolCalls:[{}]},
    {id:'previous',role:'assistant',content:'Earlier'},
  ]) assert.equal(await finalMobileControlReply(run,[],async()=>({messages:[item]})),'');
});

test('completed mobile replies read every Unicode page before filtering private markup', async () => {
  const run = {id:'r',status:'completed',finalMessageId:'m'};
  const done = {runId:'r',kind:'done',payload:{messageTruncated:true,message:{id:'m',content:'Cut'}}} as AgentRunEvent;
  const head = '📌'.repeat(7994) + '<think';
  const rest = ['>private text</think>\n','Verified.'];
  const totalChars = Array.from(head + rest.join('')).length;
  const history = async () => ({messages:[{role:'assistant',id:'m',content:head,totalChars}]});
  const offsets: number[] = [];
  const answer = await finalMobileControlReply(run,[done],history,async (id,offset) => {
    assert.equal(id,'m');
    offsets.push(offset);
    return {content:rest[offsets.length-1],offset,totalChars};
  });
  assert.deepEqual(offsets,[8000,8000+rest[0].length]);
  assert.equal(answer,visibleControlReply(head + rest.join('')));
  assert.ok(answer.endsWith('Verified.') && !answer.includes('private text'));
});

test('mobile replies fail closed on missing, stale, oversized or interrupted pages', async () => {
  const run = {id:'r',status:'completed',finalMessageId:'m'};
  const history = async () => ({messages:[{role:'assistant',id:'m',content:'a',totalChars:2}]});
  for (const page of [undefined,{offset:0,totalChars:2,content:'b'},{offset:1,totalChars:3,content:'b'},
    {offset:1,totalChars:2,content:'bc'},{offset:1,totalChars:2,content:''}]) {
    assert.equal(await finalMobileControlReply(run,[],history,async () => page),'');
  }
  const draft = async () => ({messages:[{role:'assistant',id:'m',content:'a',totalChars:2,intermediate:true}]});
  assert.equal(await finalMobileControlReply(run,[],draft,async () => {throw Error('must not read draft');}),'');
});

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

test('a lookup result survives navigation chatter and a separate annotation status', () => {
  const reply = '已打开控制台。已找到套餐页面。剩余额度为 12,345.67 万 Token。已框出对应位置。';
  assert.equal(compactControlReply(reply), '剩余额度为 12,345.67 万 Token。已框出对应位置。');
  assert.equal(compactControlReply('Opened the page. Found the billing tab. 0 credits remaining. Could not highlight it.'),
    '0 credits remaining. Could not highlight it.');
  assert.equal(compactControlReply('切到第 2 个标签页。查看了套餐。可用余额为 0 元。无法画框。'),
    '可用余额为 0 元。无法画框。');
  assert.equal(compactControlReply('已定位。已打开。剩余 24.5%。要继续吗？'), '剩余 24.5%。要继续吗？');
  assert.equal(visibleControlReply(reply), reply);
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
