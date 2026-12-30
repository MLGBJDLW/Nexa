// Reuse the same timeline fixture and mock IPC installed by chat-steering.
// Only fixed synthetic requests and ordinal IDs are ever exported.
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

export function registerWorkflowTrials(test: typeof import('../../apps/desktop/e2e/timeline-test').test) {
  const scheduling=process.env.NEXA_PAIRED_SCHEDULER==='1';
  for (let repeat=1;repeat<=4;repeat++) {
    for (const [task, prompt, follow] of [
      ['history-en','click History; scroll down; move to May','continue'],
      ['history-zh','点击历史；向下滚动；移动到五月','继续'],
    ] as const) {
      const order = ['baseline','candidate'];
      if ((repeat + Number(task === 'history-zh')) % 2 === 0) order.reverse();
      for (const arm of order) test('paired workflow trial '+task+' '+repeat+' '+arm, async ({page,browser},info) => {
        if(scheduling) {
          // Replace only the scheduler hook in this test page. Both arms
          // load the same current UI and use the same one-click grant.
          const source=readFileSync(resolve(process.cwd(),'src/features/computerUse/useFastWorkspace.ts'),'utf8');
          const hook=/^function useControlWorkflow\([\s\S]+?^\}/m;
          const original=source.match(hook)?.[0];
          // Change only the wakeup strategy. This also works in a squash
          // checkout without the historical, pre-rebase source commit.
          const poll=original?.replace(/^    const schedule=[\s\S]+?^    };/m,
            "    const schedule=()=>{if(live())run.timer=setTimeout(()=>{if(live())void drive(run,'poll');},500);};");
          if(!poll || poll===original || poll.includes('streamStore.subscribe')) throw new Error('Unrecognized scheduler.');
          const require=createRequire(resolve(process.cwd(),'package.json'));
          const baseline=require('esbuild').transformSync(poll,{loader:'ts'}).code;
          await page.route(/\/src\/features\/computerUse\/useFastWorkspace\.ts(\?|$)/,async route=>{
            const upstream=await route.fetch();
            const body=await upstream.text();
            if(!body.match(hook)?.[0].includes('streamStore.subscribe')) throw new Error('Event-driven scheduler not present.');
            const engine=arm==='baseline'?'poll-500':'terminal';
            const text=arm==='baseline'?body.replace(hook,()=>baseline):body;
            await route.fulfill({response:upstream,body:'window.__pairedEngine="'+engine+'";\n'+text});
          });
        }
        await page.addInitScript(() => localStorage.setItem('e2e-title-once','1'));
        await page.goto('/chat/conv-steering');
        await page.getByTestId('chat-input-textarea').waitFor();
        await page.evaluate(async () => {
          const w = window as any;
          w.isTauri = true;
          Object.defineProperty(navigator,'platform',{configurable:true,value:'Win32'});
          const path = '/e2e/fixtures/control-workflow-panel.tsx';
          const render = (await import(/* @vite-ignore */ path)).panelRenderer();
          const host = w.__TAURI_INTERNALS__, invoke = host.invoke;
          const log = w.__paired = {events:[] as any[],requests:0,done:0,view:null as any,post:null as any,zero:0};
          const record = (kind:string, details={}) => log.events.push({
            kind, atMs:Math.round((performance.now()-log.zero)*10)/10, ...details,
          });
          // Observe the actual panel interactions before the host sees them.
          document.addEventListener('click',event=>{
            const id = (event.target as Element).closest('[data-testid]')?.getAttribute('data-testid');
            if (id==='fast-task-opt-in' || id==='fast-task-confirm' || id==='fast-task-direct') record(id);
          },true);
          const convert = w.__toRunEventFixture;
          w.__toRunEventFixture = (name:string,payload:any) => {
            if (payload?.conversationId==='fast-control-test' && payload.type==='done') {
              record('terminal',{step:++log.done});
            }
            return convert(name,payload);
          };
          // The same synthetic grant and one-step host apply to both arms.
          // No model, native gesture or persistent workspace is invoked.
          const grant = 'test-grant';
          let scope:string | undefined;
          host.invoke = async (cmd:string,args:any,options:any) => {
            if (cmd==='sync_computer_use_panel_cmd') {
              if (args.actions) log.post=args.actions.onmessage;
              log.view=args.view;
              render(args.view,(action:any)=>{
                if (action.kind==='submit') record('submit',{message:action.text,approved:action.workflowApproved===true});
                return log.post(action);
              });
              return true;
            }
            if (cmd==='fit_computer_use_panel_cmd') return;
            if (cmd==='fast_control_workflow_cmd') {
              const c=args.command;
              const binding=JSON.stringify([c.owner,c.epoch,c.connectionId,c.model,c.workspace]);
              const valid=c.owner===log.view.owner && c.epoch===log.view.data.epoch &&
                c.workspace==='fast-control-test' && (!scope || binding===scope);
              record(c.action,{valid});
              if (c.action==='approve' && c.approved && !scope && valid) {
                scope=binding;
                return {id:grant,state:'queued',remaining:3,ticket:'step-1'};
              }
              if (c.id!==grant || !valid || !scope || c.action!=='poll') throw new Error('Invalid grant');
              if (log.done!==log.requests) return {id:grant,state:'running',remaining:3-log.done};
              return log.done===3 ? {id:grant,state:'done',remaining:0}
                : {id:grant,state:'ready',remaining:3-log.done,ticket:'step-'+(log.done+1)};
            }
            if (cmd==='agent_chat_cmd') {
              const r=args.request,a=r.userArtifacts;
              record('request',{message:r.message,ticket:a?.computerUseWorkflowTicket??null,
                scoped:r.conversationId==='fast-control-test' && a?.kind==='fastComputerUse' && a?.skipPersonalMemory===true});
              log.requests++;
            }
            if (cmd==='agent_steer_cmd') record('steer');
            return invoke(cmd,args,options);
          };
        });
        await page.getByTestId('open-computer-use-panel').click();
        const bar=page.getByTestId('computer-use-panel');
        const editor=bar.getByRole('textbox');
        if(scheduling) await editor.fill(prompt);
        await bar.locator('.cu-avatar').click({button:'right'});
        await bar.getByTestId('fast-task-tools').click();
        if(!scheduling) {
          if (await bar.getByTestId('fast-task-opt-in').isChecked()) throw new Error('Automatic continuation was enabled at startup.');
          await editor.fill(prompt);
        }
        if(scheduling) await bar.getByTestId('fast-task-direct').waitFor();
        await page.evaluate(()=>{ (window as any).__paired.zero=performance.now(); });
        if(scheduling) await bar.getByTestId('fast-task-direct').click();
        else {
          if (arm==='candidate') await bar.getByTestId('fast-task-opt-in').check();
          await editor.press('Enter');
          if (arm==='candidate') await bar.getByTestId('fast-task-confirm').click();
        }
        let timedOut=false;
        for(let step=1;step<=3;step++) {
          try {
            await page.waitForFunction(({n,manual})=>{
              const state=(window as any).__paired;
              return state.done>=n && ((!manual && n<3) || state.view?.data.busy===false);
            },{n:step,manual:!scheduling && arm==='baseline'},{timeout:5000});
          } catch { timedOut=true; break; }
          if (!scheduling && arm==='baseline' && step<3) {
            await editor.fill(follow);
            await editor.press('Enter');
          }
        }
        // Observe an extra polling interval to catch duplicate sends.
        await page.waitForTimeout(650);
        const trace=await page.evaluate(()=>{
          const state=(window as any).__paired;
          return {events:state.events,final:state.view?.data.workflow?.state??null,engine:(window as any).__pairedEngine};
        });
        writeFileSync(info.outputPath('observation.json'), JSON.stringify({
          task,repeat,arm,browser:browser.version(),timedOut,...trace,
        }));
      });
    }
  }
}
