import { useDuplexCaptureOptions } from '../live/ChatDuplexControl';
import { Camera, ImagePlus, Paperclip, ChevronDown, ScanLine, Orbit, Network } from 'lucide-react';
import { useRef, type ReactNode } from 'react';
import { useTranslation } from '../../i18n';
import { remoteButton, remoteField } from './remoteUi';

export interface RemoteComposerSettings {
  executionMode: 'normal' | 'plan';
  powerMode: 'standard' | 'nexus';
  collaborationMode: 'direct' | 'mixtureOfAgents';
  toolApprovalMode?: 'ask' | 'allow_all' | 'deny_all';
}
export const defaultComposerSettings: RemoteComposerSettings = { executionMode:'normal', powerMode:'standard', collaborationMode:'direct' };

export function RemoteCollaborationOptions({settings, disabled, onSettings}: {
  settings: RemoteComposerSettings; disabled: boolean; onSettings: (settings: RemoteComposerSettings) => void;
}) {
  const { t } = useTranslation();
  return <>
    <label className="flex items-center gap-2 text-sm">
      <input type="checkbox" checked={settings.powerMode === 'nexus'} disabled={disabled}
        onChange={event => onSettings({...settings, powerMode:event.target.checked ? 'nexus' : 'standard'})} />
      <Orbit size={17} aria-hidden />Nexus
    </label>
    <label className="flex items-center gap-2 text-sm">
      <input type="checkbox" checked={settings.collaborationMode === 'mixtureOfAgents'} disabled={disabled}
        onChange={event => onSettings({...settings, collaborationMode:event.target.checked ? 'mixtureOfAgents' : 'direct'})} />
      <Network size={17} aria-hidden />{t('remote.collaboration')}
    </label>
  </>;
}

export function RemoteComposerOptions({ agentMode, onCaptureAction, onChoose, commands, settings, onSettings, disabled, extendedModes = true, imagesOnly = false, showExecutionMode = true }: {
  agentMode?: import('../live/liveTransport').StartLiveRequest['agentMode']; onCaptureAction?: () => void;
  onChoose: (files: File[]) => void; commands?: ReactNode;
  settings: RemoteComposerSettings; onSettings: (value: RemoteComposerSettings) => void;
  disabled: boolean;
  extendedModes?: boolean; imagesOnly?: boolean; showExecutionMode?: boolean;
}) {
  const { t } = useTranslation();

  const duplex = useDuplexCaptureOptions();
  const input = useRef<HTMLInputElement>(null);
  const imageInput = useRef<HTMLInputElement>(null);
  const cameraInput = useRef<HTMLInputElement>(null);
  function choose(field: HTMLInputElement) {
    const files = Array.from(field.files ?? []);
    field.value = '';
    if (!disabled && files.length) onChoose(files);
  }
  const button = showExecutionMode ? remoteButton : 'mobile-attachment-choice';
  return <div className="composer-options flex flex-wrap items-center gap-2">
    <input ref={input} type="file" accept={imagesOnly ? 'image/png,image/jpeg,image/webp,image/gif' : undefined} multiple className="hidden" aria-label={t('remote.addAttachments')} disabled={disabled} onChange={event => choose(event.currentTarget)} />
    <input ref={imageInput} type="file" accept="image/png,image/jpeg,image/webp,image/gif" multiple className="hidden" aria-label={t('chat.attachImage')} disabled={disabled} onChange={event => choose(event.currentTarget)} />
    <input ref={cameraInput} type="file" accept="image/*" capture="environment" className="hidden" aria-label={t('live.camera')} disabled={disabled} onChange={event => choose(event.currentTarget)} />
    <div className={showExecutionMode ? 'contents' : 'mobile-attachment-choices'}>
      <button type="button" className={button} disabled={disabled} onClick={() => imageInput.current?.click()}><ImagePlus size={18} />{t('chat.attachImage')}</button>
      <button type="button" className={button} disabled={disabled} onClick={() => cameraInput.current?.click()}><Camera size={18} />{t('live.camera')}</button>
      <button type="button" className={button} disabled={disabled} onClick={() => input.current?.click()}><Paperclip size={18} />{t('remote.addAttachments')}</button>
    </div>
    {showExecutionMode && <select className={`${remoteField} !w-auto min-w-24 flex-1`} aria-label={t('remote.executionMode')} disabled={disabled} value={settings.executionMode} onChange={event => onSettings({...settings, executionMode:event.target.value as RemoteComposerSettings['executionMode']})}>
      <option value="normal">{t('remote.modeNormal')}</option><option value="plan">{t('remote.modePlan')}</option>
    </select>}
    {commands}
    {duplex && <details className="remote-capture-options w-full">
      <summary className="cursor-pointer py-2 text-sm">{!showExecutionMode && <ScanLine size={17}/>}
        {t('chat.captureScreen')}{!showExecutionMode && <ChevronDown size={16}/>}</summary>
      {duplex(onCaptureAction, agentMode)}</details>}
    {extendedModes && <RemoteCollaborationOptions settings={settings} disabled={disabled} onSettings={onSettings}/>}
  </div>;
}
