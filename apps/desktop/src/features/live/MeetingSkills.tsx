import { ClipboardCheck, Languages, ListTodo, MessageCircleQuestion } from 'lucide-react';
import { NexaSelect } from '../../components/ui/overlay';
import { useTranslation, type Locale } from '../../i18n';
import type { MeetingSkill } from './liveTransport';

const skills = [
  ['minutes', ClipboardCheck], ['translate', Languages], ['actions', ListTodo], ['questions', MessageCircleQuestion],
] as const;

export function meetingSkillInstructions(t: ReturnType<typeof useTranslation>['t'], skill: MeetingSkill, language: Locale) {
  const task = {
    minutes: 'live.draftMinutes', translate: 'live.draftTranslation',
    actions: 'live.draftActions', questions: 'live.draftQuestions',
  } as const;
  return t(task[skill]) + ' ' + t('live.draftEvidence', {language});
}

export function MeetingSkills({skill, language, onChange, disabled = false}: {
  skill: MeetingSkill; language: Locale; onChange: (skill: MeetingSkill, language: Locale) => void; disabled?: boolean;
}) {
  const { t, availableLocales } = useTranslation();
  return <fieldset disabled={disabled} className="min-w-0 space-y-3" data-testid="meeting-skills">
    <legend className="sr-only">{t('live.meeting')}</legend>
    <div className="grid min-w-0 grid-cols-2 gap-2">
      {skills.map(([id, Icon]) => <button key={id} type="button" aria-pressed={skill === id} onClick={() => {
        if (skill !== id) onChange(id, language);
      }} className={'flex min-h-11 min-w-0 items-center gap-2 rounded-xl border p-2.5 text-left text-xs font-medium leading-snug disabled:opacity-60 ' +
        (skill === id ? 'border-accent/50 bg-accent/10 text-accent' : 'border-border text-text-secondary hover:bg-surface-2')}>
        <Icon size={16} className="shrink-0"/><span className="break-words">{t(('live.' + id) as 'live.minutes' | 'live.translate' | 'live.actions' | 'live.questions')}</span>
      </button>)}
    </div>
    <label className="flex min-w-0 flex-wrap items-center justify-between gap-2 text-xs text-text-secondary">
      <span>{t('live.outputLanguage')}</span>
      <NexaSelect className="min-h-10 min-w-0 rounded-lg border border-border bg-surface-1 px-3 text-sm text-text-primary"
        disabled={disabled} value={language} onChange={event => onChange(skill, event.target.value as Locale)}>
        {availableLocales.map(l => <option key={l.code} value={l.code}>{l.name}</option>)}
      </NexaSelect>
    </label>
  </fieldset>;
}
