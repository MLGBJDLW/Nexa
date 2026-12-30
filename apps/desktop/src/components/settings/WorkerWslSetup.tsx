import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ChevronDown, Terminal } from 'lucide-react';
import { useTranslation } from '../../i18n';
import type { ProviderPreset } from '../../lib/providerPresets';
import { NexaSelect } from '../ui/overlay';

interface WslTargets { executable:string; distributions:string[] }

/** Only a user action enumerates distributions. Preparing arguments does
 * not run the agent, approve it, or change an existing saved connection. */
export function WorkerWslSetup({preset, disabled, onPrepare}: {
  preset:ProviderPreset;
  disabled:boolean;
  onPrepare:(program:string, args:string[])=>void;
}) {
  const {t}=useTranslation();
  const [open,setOpen]=useState(false);
  const [targets,setTargets]=useState<WslTargets|null>();
  const [distro,setDistro]=useState('');
  const direct = !!preset.command && !['npx','uvx'].includes(preset.command)
    && /^[a-z0-9._-]+$/i.test(preset.command);
  const [command,setCommand]=useState(direct ? preset.command! : '');
  const [parameters,setParameters]=useState(direct ? (preset.args ?? []).join('\n') : '');
  const field = 'mt-1 h-8 w-full min-w-0 rounded-md border border-border bg-surface-0 px-2 text-xs text-text-primary';
  async function toggle() {
    setOpen(!open);
    if (open || targets) return;
    setTargets(undefined);
    const found = await invoke<WslTargets | null>('acp_wsl_targets_cmd').catch(()=>null);
    if (!found?.executable || !found.distributions?.length) { setTargets(null); return; }
    setTargets(found);
    setDistro(found.distributions[0]);
  }
  return <div className="mt-2 text-xs text-text-secondary">
    <button type="button" data-testid="acp-wsl-setup" aria-expanded={open} disabled={disabled}
      className="flex items-center gap-1.5 rounded-md py-1 text-accent" onClick={()=>void toggle()}>
      <Terminal size={14}/>{t('settings.acpWslSetup')}<ChevronDown size={13} className={open?'rotate-180':''}/>
    </button>
    {open && <div className="mt-1 space-y-2 rounded-lg bg-surface-2 p-2.5">
      <p className="leading-4">{t('settings.acpWslHint')}</p>
      {!targets ? <p role="status">{t(targets===null?'settings.acpWslMissing':'common.loading')}</p> : <>
        <label className="block">WSL
          <NexaSelect className={field} data-testid="acp-wsl-distro" value={distro} aria-label="WSL"
            onChange={e=>setDistro(e.target.value)}>
            {targets.distributions.map(name=><option key={name} value={name}>{name}</option>)}
          </NexaSelect>
        </label>
        <label className="block">{t('settings.externalAgentExecutable')}
          <input data-testid="acp-wsl-executable" className={field+' font-mono'} spellCheck={false}
            placeholder="/usr/bin/agent" value={command} onChange={e=>setCommand(e.target.value)}/>
        </label>
        <label className="block">{t('settings.acpWslArgs')}
          <textarea rows={2} data-testid="acp-wsl-args" className={field+' h-auto py-1 font-mono'} spellCheck={false}
            value={parameters} onChange={e=>setParameters(e.target.value)}/>
        </label>
        <div className="flex justify-end">
          <button type="button" data-testid="acp-wsl-apply" className="rounded-md bg-accent px-3 py-1.5 font-medium text-white disabled:opacity-50"
            disabled={disabled || !targets.distributions.includes(distro) || !command.trim() || /^-|[\r\n\0]/.test(command.trim()) || parameters.includes('\0')}
            onClick={()=>{
              const args = parameters.split(/\r?\n/).filter(value=>value.length>0);
              onPrepare(targets.executable,['--distribution',distro,'--exec',command.trim(),...args]);
              setOpen(false);
            }}>{t('common.confirm')}</button>
        </div>
      </>}
    </div>}
  </div>;
}
