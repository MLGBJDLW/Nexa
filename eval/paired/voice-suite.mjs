import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { execFileSync, spawn } from 'node:child_process';
import { copyFileSync, mkdtempDisposableSync, readFileSync, writeFileSync } from 'node:fs';
import { once } from 'node:events';
import { tmpdir, release } from 'node:os';
import { resolve } from 'node:path';
import { createInterface } from 'node:readline';

const hash=value=>createHash('sha256').update(value).digest('hex');
const headers=(epoch,count)=>{
  const bytes=Buffer.alloc(8);
  bytes.writeUInt32LE(epoch);
  bytes.writeUInt32LE(count,4);
  return bytes;
};
export async function suite(root,stress) {
  const lib=process.env.NEXA_SHERPA, assets=process.env.NEXA_VOICE_DIR;
  assert.ok(lib && assets,'Set NEXA_SHERPA and NEXA_VOICE_DIR as described in README.md');
  const source='apps/desktop/scripts/fast-voice/recognizer.c';
  const worker=readFileSync(resolve(root,source),'utf8');
  const baseline=stress ? worker : worker.replace('等于几\\n等于多少\\n星期几\\n','');
  const candidate=stress ? stress.transform(worker) : worker;
  assert.notEqual(baseline,candidate);
  const models=['encoder.onnx','decoder.onnx','joiner.onnx','tokens.txt'];
  const runtime=['sherpa-onnx-c-api.dll','onnxruntime.dll'];
  const digest=hash([...models,...runtime].map(file=>hash(readFileSync(resolve(assets,file)))).join('-'));
  const compiler=execFileSync('gcc',['-dumpfullversion'],{encoding:'utf8',windowsHide:true}).trim();
  const tasks=['sum','sum2','difference','clock','weekday','date','check','stop','halt','calendar'];
  if(stress) tasks.push(...stress.tasks);
  const repeats=4;
  return {
    domain:'voice',tasks,repeats,model:'local-zipformer-'+digest,
    environment:[process.platform,process.arch,release(),process.version,'gcc',compiler].join('-'),
    arms:stress?.arms??['existing-hints','add-three-question-hints'],budget:'pcm16-mono-16000-unpaced-40ms',
    sources:[source],adapter:['eval/paired/speech.ps1',...(stress?['eval/paired/voice-suite.mjs']:[])],
    collect:async()=>{
      using temp=mkdtempDisposableSync(resolve(tmpdir(),'nexa-paired-voice-'));
      const out=temp.path;
      for(const file of runtime) copyFileSync(resolve(assets,file),resolve(out,file));
      for(const arm of ['baseline','candidate']) {
        const c=resolve(out,arm+'.c');
        writeFileSync(c,arm==='baseline'?baseline:candidate);
        execFileSync('gcc',['-O2','-Wall','-I',resolve(lib,'include'),c,
          resolve(lib,'lib/sherpa-onnx-c-api.lib'),'-o',resolve(out,arm+'.exe')],{windowsHide:true});
      }
      // Exactly the same PCM bytes go to both systems in all repetitions.
      const fixtures=JSON.parse(execFileSync('pwsh.exe',['-NoProfile','-File',resolve(root,'eval/paired/speech.ps1'),...(stress?['-Stress']:[])],
        {encoding:'utf8',windowsHide:true,maxBuffer:4*1024*1024}));
      stress?.mix(fixtures);
      const rows=[];
      for(let repeat=1;repeat<=repeats;repeat++) {
        const order=['baseline','candidate'];
        if(repeat%2===0) order.reverse();
        for(const arm of order) {
          const child=spawn(resolve(out,arm+'.exe'),['16000'],{cwd:assets,windowsHide:true,timeout:30000});
          const closed=once(child,'close');
          const lines=createInterface({input:child.stdout})[Symbol.asyncIterator]();
          try {
            assert.equal((await lines.next()).value,'ready\tfinal-v1');
            for(const [i,task] of tasks.entries()) {
              const pcm=Buffer.from(fixtures[task],'base64');
              assert.equal(pcm.length%2,0);
              const packets=[];
              for(let at=0;at<pcm.length;at+=1280){
                const chunk=pcm.subarray(at,at+1280);
                packets.push(headers(i+1,chunk.length/2),chunk);
              }
              const input=Buffer.concat([...packets,headers(i+1,0)]);
              const start=performance.now();
              child.stdin.write(input);
              for(;;) {
                const {value,done}=await lines.next();
                assert.equal(done,false);
                const fields=value.split('\t');
                assert.equal(Number(fields[0]),i+1);
                if(fields.length===2) continue;
                assert.equal(fields[1],'final');
                const finalMs=Math.round((performance.now()-start)*1000)/1000;
                rows.push({arm,task,repeat,trace:{rate:16000,samples:pcm.length/2,
                  inputHash:hash(pcm),digest:hash(fields[2]),finalMs}});
                break;
              }
            }
          } finally {child.stdin.end();child.kill();await closed;}
        }
      }
      return rows;
    },
  };
}
