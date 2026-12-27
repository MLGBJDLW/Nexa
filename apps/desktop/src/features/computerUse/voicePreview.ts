import type { useTranslation } from '../../i18n';

export type VoicePreview = {type:'calculation';value:string}
  | {type:'application'|'selection'|'pointing'|'search'|'edit'|'cleared'};
// Show useful calculation previews only. Intent classifications are
// internal signals, not text to flash on the bar as the caller speaks.
export function previewLabel(t:ReturnType<typeof useTranslation>['t'], hint?:VoicePreview){
  if (hint?.type !== 'calculation') return;
  if(typeof hint.value!=='string' || hint.value.length>16 || !/^-?\d{1,16}(?:[./]\d{1,12})?$/.test(hint.value)) return;
  return t('settings.fastHintCalculation',{value:hint.value});
}
