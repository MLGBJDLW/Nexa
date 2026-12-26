import { useEffect, useState } from 'react';
import { useTranslation } from '../../i18n';
import { clearFastMeasurements, fastMeasurements, fastPercentile } from './fastTiming';

export function FastDiagnostics() {
  const { t } = useTranslation();
  const [samples, show] = useState(fastMeasurements);
  useEffect(() => {
    const refresh = () => show(fastMeasurements());
    window.addEventListener('nexa:fast-measurements', refresh);
    return () => window.removeEventListener('nexa:fast-measurements', refresh);
  }, []);
  if (!samples.length) return null;
  const rows = [
    ['voiceConnectMs', 'settings.fastInitialConnection'],
    ['connectionOverlapMs','settings.fastConnectionOverlap'],
    ['speechMs', 'settings.fastSpeechDuration'],
    ['recognitionMs', 'settings.fastRecognizing'],
    ['revokeMs', 'settings.fastRevocation'],
    ['queue', 'settings.fastQueued'],
    ['launch', 'settings.fastCommand'],
    ['firstTool', 'settings.fastFirstTool'],
    ['delivery', 'settings.fastFirstAction'],
    ['verification', 'settings.fastFirstReadback'],
    ['replyPaint', 'settings.computerUseReplyReady'],
    ['terminal', 'settings.fastEnded'],
  ] as const;
  return (
    <details data-testid="fast-diagnostics" className="text-sm">
      <summary className="cursor-pointer font-medium">
        {t('settings.fastTimings')} · {samples.length}
      </summary>
      <table className="my-2 w-full text-xs tabular-nums">
        <thead>
          <tr>
            <th className="text-left">{t('settings.fastRequests')}</th>
            <th>N</th>
            <th>P50</th>
            <th>P90</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([stage, label]) => {
            const series = samples.filter((item) => item[stage] !== undefined);
            return series.length ? (
              <tr key={stage}>
                <td className="py-1.5">{t(label)}</td>
                <td className="text-center">{series.length}</td>
                <td className="text-center">{fastPercentile(series, stage, 0.5)} ms</td>
                <td className="text-center">{fastPercentile(series, stage, 0.9)} ms</td>
              </tr>
            ) : null;
          })}
        </tbody>
      </table>
      <button type="button" className="text-xs text-text-secondary" onClick={clearFastMeasurements}>
        {t('settings.fastClearTiming')}
      </button>
    </details>
  );
}
