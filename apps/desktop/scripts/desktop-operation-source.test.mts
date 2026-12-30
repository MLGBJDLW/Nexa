import assert from 'node:assert/strict';
import { test } from 'node:test';
import { allowsRealtime, controlSurface, panelErrorKey, type ComputerPreferences } from '../src/features/computerUse/panel.ts';
import { desktopDrawing, displayOverview, operationSource } from '../src/features/computerUse/operationSource.ts';
import { overlayEdit } from '../src/features/computerUse/replyAppearance.ts';

test('only a standalone clear-mark request removes drawings',()=>{
  for(const text of ['把屏幕上的高亮框去掉','清除高亮线','清除屏幕标注','Clear highlights']){
    assert.deepEqual(overlayEdit(text),{type:'clear',drawings:true});
  }
  assert.deepEqual(overlayEdit('清除回复气泡'),{type:'clear',drawings:false});
  assert.equal(overlayEdit('清除文档中的高亮线'),undefined);
  assert.equal(overlayEdit('输入“清除高亮框”'),undefined);
});

test('Fast drawing receipts recognize both current frames and redacted desktop targets', () => {
  const input={toolName:'computer_use',status:'done' as const};
  assert.equal(desktopDrawing({...input,arguments:'{"action":"annotate","editCount":2,"target":{"kind":"desktop"}}'}),'annotate');
  assert.equal(desktopDrawing({...input,toolName:'nexa_desktop',arguments:'{"action":"annotate","editCount":1}'}),'annotate');
  assert.equal(desktopDrawing({...input,arguments:'{"action":"highlight","frame":471}'}),'highlight');
  assert.equal(desktopDrawing({...input,arguments:'{"action":"highlight","targetKind":"browser"}'}),undefined);
  assert.equal(desktopDrawing({...input,arguments:'{"action":"click","frame":471}'}),undefined);
  assert.equal(desktopDrawing({...input,arguments:'{"action":'}),undefined);
});

test('the bar maps admitted web and file calls to categories without revealing arguments', () => {
  const input = {status:'running' as const, arguments:'{"text":"private","url":"private"}'};
  for (const toolName of ['web_search','web_fetch','fetch_url']) assert.equal(operationSource({...input,toolName}),'web');
  for (const toolName of ['read_file','read_files','list_dir','search_files','glob_files','code_intelligence']) {
    assert.equal(operationSource({...input,toolName}),'files');
  }
  assert.equal(operationSource({...input,toolName:'unknown/private'}),'tool');
  assert.equal(operationSource({...input,toolName:'web_search',status:'approvalPending'}),undefined);
  assert.equal(operationSource({...input,toolName:'read_file',isError:true}),undefined);
});

test('native controls require a completed host receipt and a failed call never signals success', () => {
  const input = {toolName:'computer_use',status:'running' as const,arguments:'{"action":"click","delivery":"background"}'};
  const artifacts = {data:{delivery:'background',route:'invoke_pattern'}};
  assert.equal(operationSource(input),'desktop');
  assert.equal(operationSource({...input,artifacts}),'desktop');
  assert.equal(operationSource({...input,artifacts,status:'done'}),'controls');
  assert.equal(operationSource({...input,artifacts,status:'error'}),undefined);
  assert.equal(operationSource({...input,arguments:'{"action":"activate_installed"}'}),'native');
  assert.equal(operationSource({...input,arguments:'{"action":"switch_app"}'}),'native');
  assert.equal(operationSource({...input,arguments:'{"action":"look"}'}),'desktop');
  assert.equal(operationSource({...input,arguments:'{"action":"click","targetKind":"browser"}'}),'tool');
});

test('screen and tools modes cannot authorize a realtime session or send project details', () => {
  const base:ComputerPreferences = {
    instructions:'',autoSend:true,
    realtime:{connectionId:'rt',protocol:'openAiRealtime',model:'rt-voice'},
  };
  assert.equal(controlSurface(base),undefined);
  assert.equal(allowsRealtime(base),true);
  const selected = {...base,surfaceProjectId:'project-1'};
  assert.deepEqual(controlSurface(selected),{mode:'auto',projectId:'project-1'});
  assert.deepEqual(controlSurface({...selected,surfaceMode:'screen'}),{mode:'screen'});
  assert.deepEqual(controlSurface({...selected,surfaceMode:'tools'}),{mode:'tools',projectId:'project-1'});
  assert.deepEqual(controlSurface({...base,surfaceMode:'tools'}),{mode:'tools'});
  assert.equal(allowsRealtime({...selected,surfaceMode:'tools'}),false);
  assert.equal(allowsRealtime({...selected,surfaceMode:'screen'}),false);
  assert.equal(allowsRealtime(selected),false);
  assert.equal(allowsRealtime({...selected,surfaceMode:'auto'}),false);
  assert.equal(allowsRealtime({...selected,surfaceMode:'auto',surfaceProjectId:'  '}),true);
  assert.equal(allowsRealtime({...selected,surfaceMode:'auto',surfaceProjectId:undefined}),true);
});

test('only the specific host route refusal asks for a direct control model', () => {
  const rejection = 'Nexa Mode requires a direct API model. Select a model for this action.';
  assert.equal(panelErrorKey(new Error(rejection)), 'settings.fastNeedsDirectModel');
  assert.equal(panelErrorKey(rejection, true), 'settings.fastNeedsDirectModel');
  assert.equal(panelErrorKey('ACP session closed'), 'settings.fastFailed');
  assert.equal(panelErrorKey('Unconfirmed delivery. ' + rejection), 'settings.fastCheckPrevious');
});

test('only bounded display indexes can reach the floating multi-display indicator', () => {
  const call = {toolName:'computer_use',status:'done' as const,arguments:'{}',
    artifacts:{data:{displayCount:2,pointerDisplay:0,peekDisplay:1,monitorId:'private',devicePath:'private',desktop:{x:-1920}}}};
  assert.deepEqual(displayOverview(call),{count:2,pointer:0,peek:1});
  assert.equal(displayOverview({...call,toolName:'web_search'}),undefined);
  assert.equal(displayOverview({...call,status:'running'}),undefined);
  assert.equal(displayOverview({...call,artifacts:{data:{displayCount:300}}}),undefined);
  assert.deepEqual(displayOverview({...call,artifacts:{data:{displayCount:2,peekDisplay:2,pointerDisplay:-1}}}),
    {count:2,pointer:undefined,peek:undefined});
});
