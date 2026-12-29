import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {release} from 'node:os';
import {resolve} from 'node:path';

export async function suite(root) {
  assert.equal(process.platform,'win32');
  const binary=resolve(process.env.NEXA_POINTER_BINARY);
  const version=createHash('sha256').update(readFileSync(binary)).digest('hex');
  const tasks=Array.from({length:12},(_,i)=>'cell-'+i);
  return {
    domain:'desktop',tasks,repeats:2,model:'none',budget:'1-click-80ms-settle',
    environment:['win32',release(),process.arch].join('-'),
    arms:['observe-again','post-action-frame'],
    sources:[{contents:version},'crates/core/tests/windows_nexa_desktop/pointer_flow.rs'],
    adapter:['scripts/test-nexa-pointer.ps1'],
    collect:async()=>{
      const output=execFileSync('pwsh',['-NoProfile','-File','scripts/test-nexa-pointer.ps1',
        '-Grid','-TestBinary',binary],{cwd:root,encoding:'utf8',timeout:210000});
      const hits=output.split(/\r?\n/).filter(s=>s.startsWith('GRID '));
      assert.equal(hits.length,49);
      return hits.slice(1).map((line,i)=>{
        const [round,cell,reactionUs,extraMs]=line.slice(5).split(' ').map(Number);
        assert.equal(round,i+1);
        const arm=extraMs>0?'baseline':'candidate';
        return {arm,task:tasks[cell],repeat:1+Math.floor(i/24),trace:{round,cell,reactionUs,extraMs}};
      });
    },
  };
}
