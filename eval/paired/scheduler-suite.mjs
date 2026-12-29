import { suite as workflow } from './workflow-suite.mjs';

export async function suite(root) {
  const settings=await workflow(root,true);
  settings.adapter.push('eval/paired/workflow-suite.mjs');
  return settings;
}
