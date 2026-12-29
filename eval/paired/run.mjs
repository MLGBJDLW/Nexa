// Freeze a comparison before collection. Re-evaluate the saved observations
// without starting a browser or trusting a cached outcome.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const dir=dirname(fileURLToPath(import.meta.url));
const root=resolve(dir,'../..');
const [name,action,destination]=process.argv.slice(2);
assert.ok(['workflow','scheduler','screen','voice','voice-stress','grid'].includes(name) && ['freeze','run','verify'].includes(action) &&
  destination, 'Usage: node eval/paired/run.mjs workflow|scheduler|screen|voice|voice-stress|grid freeze|run|verify DIRECTORY');
const out=resolve(destination);
const planPath=resolve(out,'plan.json');
const rowsPath=resolve(out,'runs.jsonl');
const reportPath=resolve(out,'report.json');
const read=path=>readFileSync(path,'utf8').replaceAll('\r\n','\n');
const write=(file,text)=>writeFileSync(file,text+'\n',{flag:'wx'});
const hash=files=>{
  const h=createHash('sha256');
  for(const file of files) h.update(typeof file==='string'?read(resolve(root,file)):file.contents).update('\0');
  return h.digest('hex');
};
const measure=(...args)=>execFileSync(process.env.PYTHON||'python',[
  resolve(root,'scripts/measure-nexa-mode.py'),...args,
],{encoding:'utf8'}).trim().replaceAll('\r\n','\n');
const judgePath='eval/paired/'+name+'-judge.mjs';
const {judge}=await import('./'+name+'-judge.mjs');
const rubric=name+'-'+hash([judgePath,'scripts/measure-nexa-mode.py',
  ...(name==='voice-stress'?['eval/paired/voice-judge.mjs']:[]),
  ...(name==='scheduler'?['eval/paired/workflow-judge.mjs']:[])]);
const loadPlan=async()=>{
  const {suite}=await import('./'+name+'-suite.mjs');
  const {sources,adapter,environment,model,budget,arms,tasks,repeats,domain,collect}=await suite(root);
  const version=hash(sources);
  const plan={schema:1,comparison:['workflow','scheduler'].includes(name)?'orchestration':'systems',repeats,
    arms:Object.fromEntries(['baseline','candidate'].map((key,i)=>[key,{project:'Nexa',version,configuration:arms[i]}])),
    controls:{model,budget,environment,rubric,adapter:name+'-'+hash([...adapter,'eval/paired/'+name+'-suite.mjs','eval/paired/run.mjs'])},
    tasks:tasks.map(id=>({id,domain,split:'public'}))};
  return {plan,collect};
};
if(action==='freeze') {
  mkdirSync(out,{recursive:true});
  const {plan}=await loadPlan();
  write(planPath,JSON.stringify(plan,null,2));
  console.log('Frozen plan',measure('--plan-id',planPath));
} else {
  const plan=JSON.parse(read(planPath)), planId=measure('--plan-id',planPath);
  assert.equal(plan.controls.rubric,rubric,'Use the preregistered scoring implementation.');
  const grade=({arm,task,repeat,trace})=>({
    planId,arm,identity:plan.arms[arm],controls:plan.controls,task,repeat,
    ...judge({arm,task,repeat,trace}),trace,
  });
  if(action==='run') {
    assert.ok(!existsSync(rowsPath) && !existsSync(reportPath),'Choose a fresh output directory.');
    const before=await loadPlan();
    assert.deepEqual(plan,before.plan,'Source or environment changed after registration.');
    const traces=await before.collect();
    assert.deepEqual(plan,(await loadPlan()).plan,'Source or environment changed during collection.');
    write(rowsPath,traces.map(t=>JSON.stringify(grade(t))).join('\n'));
    write(reportPath,measure('--paired',planPath,rowsPath));
  }
  const rows=read(rowsPath).trim().split('\n').map(text=>JSON.parse(text));
  for(const row of rows) assert.deepEqual(row,grade(row));
  const report=JSON.parse(measure('--paired',planPath,rowsPath));
  assert.deepEqual(JSON.parse(read(reportPath)),report,'Saved report does not match re-scoring.');
  assert.equal(report.all.pairCoverage.value,1,'Incomplete registration coverage');
  console.log('Verified',planId,report.all.pairCoverage);
  for(const field of ['completed','manualContinuations','grantInteractions','agentRequests','latencyMs','mediaBytes','asrMs']){
    const delta=report.all.pairedDelta[field];
    if(delta) console.log(field,delta.mean,delta.sampleVariance,delta.repeatVariance);
  }
}
