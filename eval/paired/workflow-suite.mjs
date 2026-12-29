import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { mkdtempSync, readFileSync, readdirSync } from 'node:fs';
import { tmpdir, release } from 'node:os';
import { resolve } from 'node:path';

export async function suite(root,scheduler=false) {
  const desktop=resolve(root,'apps/desktop');
  const require=createRequire(resolve(desktop,'package.json'));
  const channel=process.env.NEXA_PLAYWRIGHT_CHANNEL==='msedge' ? 'msedge' : 'chromium';
  const browser=await require('playwright').chromium.launch({channel:channel==='msedge'?channel:undefined});
  const version=browser.version();
  await browser.close();
  const tasks=['history-en','history-zh'];
  const repeats=4;
  // Only the shared beforeEach installs the mock IPC. Unrelated steering
  // scenarios in the same spec never run in this experiment.
  const host=readFileSync(resolve(desktop,'e2e/chat-steering.spec.ts'),'utf8').replaceAll('\r\n','\n')
    .match(/^test\.beforeEach\([\s\S]+?^\}\);/m)?.[0];
  assert.ok(host?.includes('agent_chat_cmd') && host.includes('create_fast_workspace_cmd'));
  return {
    domain:'desktop', tasks, repeats, model:'none',
    environment:[process.platform,process.arch,release(),channel,version,process.version].join('-'),
    arms:scheduler ? ['direct-poll-500ms','direct-terminal-wakeup'] : ['manual-continue','approved-follow-up'],
    budget:'3-requests-5000ms-per-step-650ms-tail',
    sources:['ComputerUseController.tsx','ComputerUsePanel.tsx','useFastWorkspace.ts','panel.ts']
      .map(f=>'apps/desktop/src/features/computerUse/'+f),
    adapter:['eval/paired/workflow.mts',{contents:host},
      'apps/desktop/e2e/fixtures/control-workflow-panel.tsx','apps/desktop/e2e/timeline-test.ts',
      'apps/desktop/e2e/run-event-fixture.ts','apps/desktop/package-lock.json'],
    collect:async()=>{
      const output=mkdtempSync(resolve(tmpdir(),'nexa-paired-workflow-'));
      execFileSync(process.execPath,[require.resolve('@playwright/test/cli'),'test','e2e/chat-steering.spec.ts',
        '--workers=1','--retries=0','--grep','paired workflow trial','--output',output],{
          cwd:desktop, stdio:'inherit',env:{...process.env,NEXA_PAIRED_WORKFLOW:'1',NEXA_PAIRED_SCHEDULER:scheduler?'1':'0'},
        });
      const samples=readdirSync(output,{recursive:true}).filter(path=>path.endsWith('observation.json'))
        .map(path=>JSON.parse(readFileSync(resolve(output,path),'utf8')));
      const results=[];
      for(let repeat=1;repeat<=repeats;repeat++) for(const task of tasks) {
        const order=['baseline','candidate'];
        if((repeat+tasks.indexOf(task))%2===0) order.reverse();
        for(const arm of order) {
          const row=samples.find(s=>s.arm===arm && s.repeat===repeat && s.task===task);
          assert.equal(row?.browser,version);
          results.push({arm,repeat,task,trace:{events:row.events,final:row.final,timedOut:row.timedOut,
            ...(scheduler ? {engine:row.engine}: {})}});
        }
      }
      assert.equal(results.length,samples.length);
      return results;
    },
  };
}
