import { NativeError, nativeErrorDetail } from '../../desktop/src/features/remote/nativeError';
import { useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { File, Share2, Trash2, Upload } from 'lucide-react';
import { useTranslation } from '../../desktop/src/i18n';
import { MobileDialog } from '../../desktop/src/features/remote/MobileChatShell';

import { LocalClient } from './localClient';
import { RemotePreviewProvider } from '../../desktop/src/features/remote/RemotePreviewProvider';
import { useFilePreview } from '../../desktop/src/features/preview/filePreviewContext';
function displayPath(path: string) {
  return path.replace(/^Inbox\/[0-9a-f]{64}-/, 'Inbox/');
}

interface Entry { path: string; size: number; modifiedMs: number | null }

export function PhoneFiles() {
  const client = useMemo(() => new LocalClient(), []);
  return <RemotePreviewProvider client={client}><FileList/></RemotePreviewProvider>;
}

function FileList() {
  const {openFilePreview} = useFilePreview();
  const { t } = useTranslation();
  const [files, setFiles] = useState<Entry[] | null>(null);
  const [target, setTarget] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    let active = true;
    void invoke<Entry[]>('mobile_files', { action: 'entries' }).then(paths => {
      if (active) setFiles(paths);
    }).catch(cause => { if (active) setError(nativeErrorDetail(cause)); });
    return () => { active = false; };
  }, []);

  const run = async (action: 'share' | 'delete' | 'import', path?: string) => {
    setBusy(true);
    setError('');
    try {
      await invoke('mobile_files', { action, relativePath: path });
      if (action === 'import') setFiles(await invoke<Entry[]>('mobile_files', {action:'entries'}));
      if (action === 'delete') {
        setFiles(current => current?.filter(file => file.path !== path) ?? null);
        setTarget(null);
      }
    } catch (cause) {
      setError(nativeErrorDetail(cause));
    } finally {
      setBusy(false);
    }
  };

  const closeConfirmation = () => {
    if (!busy) { setTarget(null); setError(''); }
  };

  return <>
    <button type="button" className="mobile-drawer-new" disabled={busy} onClick={() => void run('import')}><Upload size={17}/>{t('remote.importDocument')}</button>
    {!target && error && <div className="mobile-error" role="alert"><NativeError detail={error}/></div>}
    {!error && !files && <p role="status">{t('common.loading')}</p>}
    {files?.length === 0 && <p role="status">{t('sources.emptyFolder')}</p>}
    <div className="mobile-file-list">{files?.map(({path,size,modifiedMs}) =>
      <div className="mobile-file-row" key={path}>
        <button disabled={busy} onClick={() => openFilePreview(path)}>
          <File size={18}/><span title={path}>{displayPath(path)}<small className="block">{size.toLocaleString()} B{modifiedMs != null && ' · '+new Date(modifiedMs).toLocaleString()}</small></span>
        </button>
        <button className="mobile-icon-button" disabled={busy} aria-label={t('remote.shareDocument')+' '+displayPath(path)} onClick={() => void run('share',path)}><Share2 size={17}/></button>
        <button className="mobile-file-delete" disabled={busy} aria-label={`${t('common.delete')}: ${displayPath(path)}`}
          onClick={() => { setError(''); setTarget(path); }}><Trash2 size={18}/></button>
      </div>
    )}</div>
    <MobileDialog open={target !== null} title={t('common.delete')} onClose={closeConfirmation}>
      <p>{target && displayPath(target)}</p>
      <p className="mobile-section-hint">{t('remote.deletePhoneFileHint')}</p>
      {error && <div className="mobile-error" role="alert"><NativeError detail={error}/></div>}
      <div className="mobile-confirm-actions">
        <button disabled={busy} onClick={closeConfirmation}>{t('common.cancel')}</button>
        <button className="mobile-primary" disabled={busy || !target} onClick={() => { if (target) void run('delete', target); }}>{t('common.delete')}</button>
      </div>
    </MobileDialog>
  </>;
}
