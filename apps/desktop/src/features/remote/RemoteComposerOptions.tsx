import { useDuplexCaptureOptions } from '../live/ChatDuplexControl';
import { Camera, ImagePlus, Paperclip, X } from 'lucide-react';
import { useRef, useState } from 'react';
import { useTranslation } from '../../i18n';
import { getAllowedAttachmentMediaType, remoteAttachmentsFit } from '../../lib/chatAttachments';
import { DraftAttachment } from '../../lib/draftAttachments';
import { DraftImage } from '../../components/chat/DraftImage';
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
  return <><label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={settings.powerMode === 'nexus'} disabled={disabled} onChange={event => onSettings({...settings, powerMode:event.target.checked ? 'nexus' : 'standard'})} />Nexus</label>
    <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={settings.collaborationMode === 'mixtureOfAgents'} disabled={disabled} onChange={event => onSettings({...settings, collaborationMode:event.target.checked ? 'mixtureOfAgents' : 'direct'})} />{t('remote.collaboration')}</label></>;
}

export function RemoteComposerOptions({ agentMode, onCaptureAction, attachments, onAttachments, settings, onSettings, disabled, extendedModes = true, imagesOnly = false, showExecutionMode = true }: {
  agentMode?: import('../live/liveTransport').StartLiveRequest['agentMode']; onCaptureAction?: () => void;
  attachments: DraftAttachment[]; onAttachments: (items: DraftAttachment[]) => void;
  settings: RemoteComposerSettings; onSettings: (value: RemoteComposerSettings) => void;
  disabled: boolean;
  extendedModes?: boolean; imagesOnly?: boolean; showExecutionMode?: boolean;
}) {
  const { t } = useTranslation();
  const [error, setError] = useState('');
  const duplex = useDuplexCaptureOptions();
  const input = useRef<HTMLInputElement>(null);
  const imageInput = useRef<HTMLInputElement>(null);
  const cameraInput = useRef<HTMLInputElement>(null);
  function add(files: File[]) {
    if (disabled || !files.length) return;
    setError('');
    try {
      if (!remoteAttachmentsFit(attachments, files.map(file => file.size))) throw new Error(t('remote.attachmentLimit'));
      const types = files.map(file => {
        const mediaType = getAllowedAttachmentMediaType(file.type, file.name);
        if (!mediaType || (imagesOnly && !mediaType.startsWith('image/'))) throw new Error(t('remote.attachmentUnsupported', { name:file.name }));
        return mediaType;
      });
      const next = files.map((file, i) => new DraftAttachment(file, file.name, types[i]));
      onAttachments([...attachments, ...next]);
    } catch (error) { setError(error instanceof Error ? error.message : String(error)); }
    finally {
      for (const ref of [input, imageInput, cameraInput]) if (ref.current) ref.current.value = '';
    }
  }
  return <div className="composer-options flex flex-wrap items-center gap-2" onDragOver={event => event.preventDefault()} onDrop={event => { event.preventDefault(); add(Array.from(event.dataTransfer.files)); }}>
    <input ref={input} type="file" accept={imagesOnly ? 'image/png,image/jpeg,image/webp,image/gif' : undefined} multiple className="hidden" aria-label={t('remote.addAttachments')} disabled={disabled} onChange={event => add(Array.from(event.target.files ?? []))} />
    <input ref={imageInput} type="file" accept="image/png,image/jpeg,image/webp,image/gif" multiple className="hidden" aria-label={t('chat.attachImage')} disabled={disabled} onChange={event => add(Array.from(event.target.files ?? []))} />
    <input ref={cameraInput} type="file" accept="image/*" capture="environment" className="hidden" aria-label={t('live.camera')} disabled={disabled} onChange={event => add(Array.from(event.target.files ?? []))} />
    <button type="button" className={remoteButton} disabled={disabled} onClick={() => imageInput.current?.click()}><ImagePlus size={16} />{t('chat.attachImage')}</button>
    <button type="button" className={remoteButton} disabled={disabled} onClick={() => cameraInput.current?.click()}><Camera size={16} />{t('live.camera')}</button>
    <button type="button" className={remoteButton} disabled={disabled} onClick={() => input.current?.click()}><Paperclip size={16} />{t('remote.addAttachments')}</button>
    {showExecutionMode && <select className={`${remoteField} !w-auto min-w-24 flex-1`} aria-label={t('remote.executionMode')} disabled={disabled} value={settings.executionMode} onChange={event => onSettings({...settings, executionMode:event.target.value as RemoteComposerSettings['executionMode']})}>
      <option value="normal">{t('remote.modeNormal')}</option><option value="plan">{t('remote.modePlan')}</option>
    </select>}
    {extendedModes && <RemoteCollaborationOptions settings={settings} disabled={disabled} onSettings={onSettings}/>}
    {duplex && <details className="w-full"><summary className="cursor-pointer py-2 text-sm">{t('chat.captureScreen')}</summary>
      {duplex(onCaptureAction, agentMode)}</details>}
    {attachments.length > 0 && <div className="flex w-full flex-wrap gap-2">{attachments.map((item, index) => <span key={index} className="flex max-w-full items-center gap-2 rounded-lg border border-border p-2 text-xs">
      {item.mediaType.startsWith('image/') && <DraftImage attachment={item} alt="" className="h-12 w-12 rounded object-cover" />}
      <span className="truncate">{item.originalName}</span><button type="button" disabled={disabled} aria-label={t('chat.removeAttachment')} onClick={() => onAttachments(attachments.filter((_, i) => i !== index))}><X size={16} /></button>
    </span>)}</div>}
    {error && <p role="alert" className="w-full text-xs text-danger">{error}</p>}
  </div>;
}
