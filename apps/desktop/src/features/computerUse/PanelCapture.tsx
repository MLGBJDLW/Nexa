import { useLayoutEffect, useRef, useState } from 'react';
import { Globe2, Loader2 } from 'lucide-react';
import { ScreenCaptureSources } from '../../components/chat/ScreenCaptureButton';
import { useVisionDecision, VisionTurnSelector } from '../../components/chat/VisionTurnSelector';
import { Modal } from '../../components/ui/Modal';
import { useTranslation } from '../../i18n';
import { captureScreenSnapshot, useDesktopMonitors, useDesktopWindows } from '../../lib/screenCapture';
import type { VisionTurnOverride } from '../../types/conversation';
import { useDuplexCaptureOptions } from '../live/ChatDuplexControl';
import type { PanelScreenshot } from './panel';

/** Only the main window holds pixels, including during review. Closing the
 * picker cancels a late native read or stops a pending display-media track. */
export function PanelCapture({agentId, plan, initial, onDone, dictating}: {
  agentId: string;
  dictating: boolean;
  plan: boolean;
  initial?: PanelScreenshot;
  onDone: (result?: PanelScreenshot | 'live' | 'browser') => void;
}) {
  const {t} = useTranslation();
  const [preview, setPreview] = useState(initial ? `data:${initial.image.mediaType};base64,${initial.image.base64Data}` : '');
  const [vision, setVision] = useState<VisionTurnOverride | null>(initial?.vision ?? null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const ask = useVisionDecision(agentId);
  const operation = useRef<AbortController | null>(null);
  const duplex = useDuplexCaptureOptions();
  const monitors = useDesktopMonitors(!preview);
  const windows = useDesktopWindows(!preview);
  useLayoutEffect(() => () => operation.current?.abort(), []);

  const capture = async (monitorId?: string, windowId?: string) => {
    if (operation.current) return;
    const controller = new AbortController();
    operation.current = controller;
    setPending(true); setError('');
    try {
      const image = await captureScreenSnapshot(controller.signal, monitorId, windowId);
      if (controller.signal.aborted) return;
      if (!image.startsWith('data:image/jpeg;base64,') || !image.split(',',2)[1]) throw new Error(t('chat.pasteImageFailed'));
      setPreview(image);
      setVision(null);
    } catch (cause) {
      if (!controller.signal.aborted && !(cause instanceof DOMException && cause.name === 'NotAllowedError')) {
        setError(String(cause));
      }
    } finally {
      if (!controller.signal.aborted) { operation.current = null; setPending(false); }
    }
  };
  return <Modal open title={t('settings.computerUseCapture')} onClose={() => onDone()}>
    {pending ? <div role="status" className="flex items-center gap-2 p-3"><Loader2 className="animate-spin" size={18}/>{t('common.loading')}</div>
      : preview ? <div className="space-y-3" data-testid="computer-use-preview">
        <img className="mx-auto max-h-[45dvh] max-w-full rounded-lg object-contain" alt={t('live.preview')} src={preview}/>
        <VisionTurnSelector ask={ask} value={vision} onChange={setVision}/>
        <p className="px-3 text-xs leading-5 text-text-secondary">{t('settings.computerUseScreenshotHint')}</p>
        <div className="flex flex-wrap justify-end gap-2 text-sm">
          <button className="rounded-lg px-3 py-2 hover:bg-surface-2" onClick={() => setPreview('')}>{t('chat.captureScreen')}</button>
          <button className="rounded-lg bg-accent px-3 py-2 text-white disabled:opacity-50" disabled={ask && !vision}
            onClick={() => onDone({id:crypto.randomUUID(), agentId, vision, image:{
              originalName:`screenshot-${Date.now()}.jpg`, mediaType:'image/jpeg', base64Data:preview.slice(preview.indexOf(',') + 1),
            }})}>{t('chat.attachImage')}</button>
        </div>
      </div> : <>
        <ScreenCaptureSources monitors={monitors} desktopWindows={windows} capture={capture}/>
        <button type="button" onClick={() => onDone('browser')}
          className="flex w-full items-center gap-2 rounded-lg p-2 text-left text-sm hover:bg-surface-2">
          <Globe2 size={16}/>{t('browser.title')}
        </button>
        {error && <p role="alert" className="break-words px-2 text-sm text-danger">{error}</p>}
        {duplex?.(() => onDone('live'), {executionMode:plan ? 'plan' : 'normal'},dictating)}
      </>}
  </Modal>;
}
