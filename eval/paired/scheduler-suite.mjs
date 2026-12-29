import { suite as workflow } from './workflow-suite.mjs';
import { execFileSync } from 'node:child_process';

export async function suite(root) {
  const settings=await workflow(root,true);
  const original=execFileSync('git',['show','75ae84c0e:apps/desktop/src/features/computerUse/useFastWorkspace.ts'],
    {cwd:root,encoding:'utf8'}).replaceAll('\r\n','\n');
  settings.adapter.push('eval/paired/workflow-suite.mjs',{contents:original});
  return settings;
}
