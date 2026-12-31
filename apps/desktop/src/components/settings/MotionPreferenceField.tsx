import { useTranslation } from '../../i18n';
import { updateDisplayPreferences, useDisplayPreferences, type MotionMode } from '../../lib/displayPreferences';
import { useReducedMotionPreference } from '../../lib/uiMotion';
import { useThemeDurationScale } from '../../lib/ThemeProvider';
import { NexaSelect } from '../ui/overlay';
import { SettingsRow, settingsSelectClass } from './SettingsRow';

export function MotionPreferenceField({ mobile = false }: { mobile?: boolean }) {
  const { t } = useTranslation();
  const preferences = useDisplayPreferences();
  const reduced = useReducedMotionPreference();
  const themeScale = useThemeDurationScale();
  const motionStatus = preferences.motionMode === 'system'
    ? reduced ? 'systemReduce' : themeScale === 0 ? 'themePaused' : 'systemFull'
    : reduced ? 'reduceActive' : 'fullActive';
  const Selector = mobile ? 'select' : NexaSelect;
  return (
    <div>
      <SettingsRow label={t('settings.displayMotion')} htmlFor="settings-motion-mode">
        <Selector id="settings-motion-mode" data-testid="motion-mode-select" aria-describedby="settings-motion-status"
          value={preferences.motionMode} onChange={event => updateDisplayPreferences({ motionMode: event.target.value as MotionMode })}
          className={settingsSelectClass}>
          {(['system', 'full', 'reduce'] as const).map(mode =>
            <option key={mode} value={mode}>{t(`settings.displayMotion.${mode}`)}</option>)}
        </Selector>
      </SettingsRow>
      <p id="settings-motion-status" data-testid="motion-mode-status" role="status" className="text-xs leading-relaxed text-text-secondary">
        {t(`settings.displayMotion.${motionStatus}`)}
      </p>
    </div>
  );
}
