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
  // One row per native worker. Combining these offsets with session
  // timings would mix two different clock origins and units.
  const pointers = samples.flatMap((item) => item.pointer ?? []).slice(-12).reverse();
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
    ['playbackStart', 'settings.fastPlaybackStart'],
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
      {pointers.length > 0 && (
        <section data-testid="fast-pointer-dispatch" className="my-3 border-t border-border pt-3">
          <h4 className="font-medium">{t('settings.fastPointerDispatch')}</h4>
          <p className="mt-1 text-xs leading-relaxed text-text-secondary">{t('settings.fastPointerTiming')}</p>
          <ol className="mt-2 max-h-64 divide-y divide-border overflow-y-auto text-xs tabular-nums">
            {pointers.map((sample, index) => (
              <li key={index} className="space-y-1 py-2 pr-2">
                <div className="flex flex-wrap justify-between gap-1">
                  <code>{sample.action}{sample.button && ` · ${sample.button}`}</code>
                  <span className={sample.requestedDelivered === true ? 'text-text-secondary' : 'font-medium'}>
                    {t(sample.requestedDelivered === true ? 'settings.fastPointerSent'
                      : sample.requestedDelivered === false ? 'settings.fastPointerNotSent' : 'settings.fastPointerUnknown')}
                  </span>
                </div>
                <dl className="flex flex-wrap gap-x-4 gap-y-1">
                  {([
                    ['settings.fastPointerMoves', sample.moveEvents],
                    ['settings.fastPointerButtons', `${sample.buttonDown} / ${sample.buttonUp}`],
                    ['settings.fastPointerWheel', `${sample.wheelX} / ${sample.wheelY}`],
                    ['settings.fastPointerFirstDown', sample.firstButtonDownUs === null ? '—' : `${sample.firstButtonDownUs} µs`],
                    ['settings.fastPointerFirstWheel', sample.firstWheelUs === null ? '—' : `${sample.firstWheelUs} µs`],
                  ] as const).map(([label, value]) => (
                    <div key={label} className="flex gap-1">
                      <dt className="text-text-secondary">{t(label)}</dt>
                      <dd className="whitespace-nowrap">{value}</dd>
                    </div>
                  ))}
                </dl>
              </li>
            ))}
          </ol>
        </section>
      )}
      <button type="button" className="text-xs text-text-secondary" onClick={clearFastMeasurements}>
        {t('settings.fastClearTiming')}
      </button>
    </details>
  );
}
