import { NexaSelect } from '../../components/ui/overlay';
import { useTranslation } from '../../i18n';
import { useDesktopMonitors, useDesktopWindows } from '../../lib/screenCapture';
import type { LiveVideoSource } from './useLiveSession';

export function LiveVideoSourcePicker({ value, onChange, nativeScreenCapture = false, phoneScreen = false, disabled }: {
  value: LiveVideoSource;
  onChange: (source: LiveVideoSource) => void;
  nativeScreenCapture?: boolean;
  phoneScreen?: boolean;
  disabled?: boolean;
}) {
  const { t } = useTranslation();
  const monitors = useDesktopMonitors(nativeScreenCapture);
  const desktopWindows = useDesktopWindows(nativeScreenCapture);
  return <label className="block text-xs text-text-secondary"><span className="sr-only">{t('live.visualInput')}</span>
    <NexaSelect aria-label={t('live.visualInput')} disabled={disabled} value={value} onChange={event => onChange(event.target.value as LiveVideoSource)}
      className="w-full rounded-lg border border-border bg-surface-1 px-3 py-2 text-sm text-text-primary">
      <option value="none">{t('live.none')}</option><option value="camera">{t('live.camera')}</option>
      {phoneScreen && <option value="phone-screen">Android · {t('live.screen')}</option>}
      {monitors.map((monitor, index) => <option key={monitor.id} value={`monitor:${monitor.id}`}>{t('live.screen')} {index + 1} · {monitor.width} × {monitor.height}</option>)}
      {desktopWindows.windows.map(window => <option key={window.id} value={`window:${window.id}`}>{window.title} · {window.appName}</option>)}
      {(!nativeScreenCapture || desktopWindows.supported === false) && typeof navigator.mediaDevices?.getDisplayMedia === 'function' && <option value="screen">{t('chat.shareWindow')}</option>}
    </NexaSelect>
  </label>;
}
