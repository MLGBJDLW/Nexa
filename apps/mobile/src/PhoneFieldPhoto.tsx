import { invoke } from '@tauri-apps/api/core';
import { useEffect, useRef, useState, type ComponentPropsWithoutRef } from 'react';
import { ImagePreview } from '../../desktop/src/components/ui/ImagePreview';
import { fieldPhotoCapture } from '../../desktop/src/features/remote/fieldNotePhotos';
import { NativeError, nativeErrorDetail } from '../../desktop/src/features/remote/nativeError';
import { useTranslation } from '../../desktop/src/i18n';

/** This renderer is supplied only to user messages in the phone's own chat. */
export function PhoneFieldPhoto({src, alt}: ComponentPropsWithoutRef<'img'>) {
  const photo = typeof src === 'string' && fieldPhotoCapture(src);
  // Previously submitted notes have the same hash-prefixed filename without Inbox/.
  if (!photo) return <span>{alt}</span>;
  return <CheckedPhoto key={photo.path} photo={photo} label={alt || photo.name}/>;
}

function CheckedPhoto({photo, label}: {photo: NonNullable<ReturnType<typeof fieldPhotoCapture>>; label: string}) {
  const {t} = useTranslation();
  const [data, setData] = useState('');
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  async function open() {
    setLoading(true); setError('');
    try {
      const url = await invoke<string>('mobile_files', {action:'data', relativePath:photo.path, expectedHash:photo.hash});
      const prefix = 'data:' + photo.mime + ';base64,';
      if (!url.startsWith(prefix) || url.length === prefix.length) throw new Error('Invalid image encoding');
      if (mounted.current) setData(url);
    } catch (cause) { if (mounted.current) setError(nativeErrorDetail(cause)); }
    finally { if (mounted.current) setLoading(false); }
  }
  if (data) return <ImagePreview src={data} alt={label} className="max-h-[200px] max-w-full object-contain"/>;
  return <span><button type="button" disabled={loading} className="text-accent underline" onClick={() => void open()}
    aria-label={t('preview.preview') + ' ' + label}>{label}</button>
    {error && <span role="alert"><NativeError detail={error}/></span>}</span>;
}
