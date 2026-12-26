import type { useTranslation } from '../../i18n';

export type VoicePreview = {type:'calculation';value:string}
  | {type:'application'|'selection'|'pointing'|'search'|'edit'|'cleared'};
const hintKeys = {
  application:'settings.fastHintApplication', pointing:'settings.fastHintPointing',
  selection:'settings.fastHintSelection', search:'settings.fastHintSearch', edit:'settings.fastHintEdit',
} as const;

// The display boundary accepts only our small enum and bounded numeric
// values. Never render raw decoder output, markup or an action ticket here.
export function previewLabel(t:ReturnType<typeof useTranslation>['t'], hint?:VoicePreview){
  if (!hint || hint.type==='cleared')return;
  if(hint.type==='calculation') {
    if(typeof hint.value!=='string' || hint.value.length>16 || !/^-?\d{1,16}(?:[./]\d{1,12})?$/.test(hint.value)) return;
    return t('settings.fastHintCalculation',{value:hint.value});
  }
  return Object.prototype.hasOwnProperty.call(hintKeys,hint.type) ? t(hintKeys[hint.type]) : undefined;
}
