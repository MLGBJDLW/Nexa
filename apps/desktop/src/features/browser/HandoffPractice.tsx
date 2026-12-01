import { NexaSelect } from '../../components/ui/overlay/NexaSelect';
import { OverlayProvider } from '../../components/ui/overlay/OverlayProvider';
import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation, type TranslationKey } from '../../i18n';
import type { BrowserActionEntry } from './actionProjection';
import {
  candidates,
  exerciseAt,
  freshAttempt,
  outcome,
  parseGoal,
  tryAction,
  validateLesson,
  type Exercise,
  type Lesson,
} from './handoffLesson';

const library = 'nexa.browser.practice.v1';
const blank = (mode: Exercise['mode'] = 'choose'): Exercise => ({
  prompt: '',
  answer: '',
  alternative: '',
  feedback: '',
  mode,
});
function readLibrary(): Lesson[] {
  const raw: unknown = JSON.parse(localStorage.getItem(library) || '[]');
  if (!Array.isArray(raw)) throw Error('Invalid practice library');
  return raw.map(validateLesson);
}

export function HandoffPractice({
  entries,
  labels,
}: {
  entries: BrowserActionEntry[];
  labels: Record<string, TranslationKey>;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        className="browser-action-chip shrink-0"
        onClick={() => setOpen(true)}
      >
        {t('fieldDesk.practice')}
      </button>
      {open && (
        <PracticeEditor
          entries={candidates(entries)}
          labels={labels}
          close={() => setOpen(false)}
        />
      )}
    </>
  );
}
function PracticeEditor({
  entries,
  labels,
  close,
}: {
  entries: BrowserActionEntry[];
  labels: Record<string, TranslationKey>;
  close: () => void;
}) {
  const { t } = useTranslation(),
    dialog = useRef<HTMLDialogElement>(null);
  const [available] = useState(() => entries.slice());
  const [selected, setSelected] = useState<Record<string, Exercise>>({});
  const [title, setTitle] = useState(''),
    [at, setAt] = useState(0),
    [branch, setBranch] = useState(blank);
  const [lessons, setLessons] = useState<Lesson[]>([]),
    [lesson, setLesson] = useState<Lesson>();
  const [scenario, setScenario] = useState(false),
    [attempt, setAttempt] = useState(freshAttempt),
    [input, setInput] = useState('');
  const [feedback, setFeedback] = useState(''),
    [error, setError] = useState(''),
    [sessionSeed, setSeed] = useState(0);
  const [author, setAuthor] = useState(false);
  const [normalGoal, setNormalGoal] = useState(''),
    [exceptionGoal, setExceptionGoal] = useState('');
  const result =
    lesson && attempt.complete ? outcome(lesson, attempt, scenario) : null;
  const picked = available.filter((e) => selected[e.operationId]);
  useEffect(() => {
    dialog.current?.showModal();
    try {
      setLessons(readLibrary());
    } catch (e) {
      setError(String(e));
    }
  }, []);
  function save(l: Lesson) {
    const existing = readLibrary(),
      revised = [l, ...existing.filter((item) => item.id !== l.id)];
    localStorage.setItem(library, JSON.stringify(revised));
    setLessons(revised);
  }
  function start(l: Lesson, ex: boolean) {
    setLesson(l);
    setAuthor(false);
    setScenario(ex);
    setAttempt(freshAttempt());
    setInput('');
    setFeedback('');
    setSeed(crypto.getRandomValues(new Uint8Array(1))[0]);
  }
  function perform(v: string) {
    if (!lesson) return;
    const next = tryAction(lesson, attempt, scenario, v);
    setFeedback(
      next.index === attempt.index
        ? exerciseAt(lesson, attempt, scenario).feedback
        : '',
    );
    setAttempt(next);
    setInput('');
  }
  const current =
    lesson && !attempt.complete
      ? exerciseAt(lesson, attempt, scenario)
      : undefined;
  function edit(ex: Exercise, set: (e: Exercise) => void) {
    return (
      <div className="grid gap-1">
        {(
          [
            'prompt',
            'answer',
            ...(ex.mode === 'choose' ? (['alternative'] as const) : []),
            'feedback',
            'recordField',
            ...(ex.mode === 'choose' ? (['writtenValue'] as const) : []),
          ] as const
        ).map((k) => (
          <label className="grid" key={k}>
            {t(`fieldDesk.${k}`)}
            <input
              maxLength={400}
              value={ex[k] ?? ''}
              onChange={(event) => set({ ...ex, [k]: event.target.value })}
            />
          </label>
        ))}
      </div>
    );
  }
  return (
    <dialog
      ref={dialog}
      onCancel={close}
      className="m-auto max-h-[86vh] w-[min(42rem,92vw)] overflow-y-auto rounded-xl border border-border bg-surface-1 p-5 text-sm text-text-primary shadow-xl backdrop:bg-black/50"
    >
      <OverlayProvider local>
        <div className="mb-3 flex justify-between">
          <h2>{t('fieldDesk.practice')}</h2>
          <button onClick={close}>{t('common.close')}</button>
        </div>
        <div className="grid gap-3 [&_input]:rounded [&_input]:border [&_input]:border-border [&_input]:bg-surface-2 [&_input]:p-1 [&_button]:rounded [&_button]:border [&_button]:border-border [&_button]:px-2 [&_button]:py-1">
          <div className="flex flex-wrap gap-2">
            <button
              disabled={!available.length}
              onClick={() => {
                setAuthor(true);
                setLesson(undefined);
                setError('');
              }}
            >
              {t('fieldDesk.fromSteps')} ({available.length})
            </button>
            <label>
              {t('fieldDesk.importLesson')}{' '}
              <input
                type="file"
                accept=".json"
                className="max-w-48"
                onChange={async (e) => {
                  const f = e.target.files?.[0];
                  if (!f) return;
                  try {
                    if (f.size > 128 * 1024)
                      throw Error(t('remote.attachmentLimit'));
                    const l = validateLesson(JSON.parse(await f.text()));
                    l.id = crypto.randomUUID();
                    save(l);
                    start(l, false);
                    setError('');
                  } catch (cause) {
                    setError(String(cause));
                  }
                }}
              />
            </label>
          </div>
          {!author &&
            !lesson &&
            lessons.map((l) => (
              <button key={l.id} onClick={() => start(l, false)}>
                {l.title} ({l.steps.length})
              </button>
            ))}
          {!author && !lesson && !lessons.length && !available.length && (
            <p>{t('fieldDesk.noSteps')}</p>
          )}
          {author && (
            <>
              <p>{t('fieldDesk.redact')}</p>
              <label>
                {t('fieldDesk.title')}{' '}
                <input
                  value={title}
                  maxLength={100}
                  onChange={(e) => setTitle(e.target.value)}
                />
              </label>
              {available.map((entry, i) => (
                <div
                  key={entry.operationId}
                  className="border-b border-border py-2"
                >
                  <label className="flex gap-2">
                    <input
                      type="checkbox"
                      checked={Boolean(selected[entry.operationId])}
                      onChange={(e) => {
                        const next = { ...selected };
                        if (e.target.checked)
                          next[entry.operationId] = blank(
                            entry.action === 'type' ? 'type' : 'choose',
                          );
                        else delete next[entry.operationId];
                        setSelected(next);
                        setAt(0);
                      }}
                    />
                    {i + 1}.{' '}
                    {labels[entry.action]
                      ? t(labels[entry.action])
                      : entry.action}
                    {entry.controlLabel && <> · {entry.controlLabel}</>} ·{' '}
                    {t(
                      entry.phase === 'conditionMatched'
                        ? 'browser.conditionMatched'
                        : 'browser.actionObservedChange',
                    )}
                  </label>
                  {selected[entry.operationId] &&
                    edit(selected[entry.operationId], (e) =>
                      setSelected({ ...selected, [entry.operationId]: e }),
                    )}
                </div>
              ))}
              {picked.length > 0 && (
                <>
                  <label>
                    {t('fieldDesk.exception')}{' '}
                    <NexaSelect
                      className="bg-surface-2"
                      value={at}
                      onChange={(e) => setAt(Number(e.target.value))}
                    >
                      {picked.map((entry, i) => (
                        <option key={entry.operationId} value={i}>
                          {i + 1}. {selected[entry.operationId].prompt}
                        </option>
                      ))}
                    </NexaSelect>
                  </label>
                  {edit(branch, setBranch)}
                  <label>
                    {t('fieldDesk.normalGoal')}
                    <textarea
                      rows={2}
                      value={normalGoal}
                      onChange={(e) => setNormalGoal(e.target.value)}
                    />
                  </label>
                  <label>
                    {t('fieldDesk.exceptionGoal')}
                    <textarea
                      rows={2}
                      value={exceptionGoal}
                      onChange={(e) => setExceptionGoal(e.target.value)}
                    />
                  </label>
                </>
              )}
              <button
                onClick={() => {
                  try {
                    const l = validateLesson({
                      version: 2,
                      id: crypto.randomUUID(),
                      title,
                      steps: picked.map((e) => selected[e.operationId]),
                      exceptionAt: at,
                      exception: branch,
                      goals: {
                        normal: parseGoal(normalGoal),
                        exception: parseGoal(exceptionGoal),
                      },
                    });
                    save(l);
                    setError('');
                    start(l, false);
                  } catch {
                    setError(t('fieldDesk.completeSteps'));
                  }
                }}
              >
                {t('common.save')}
              </button>
            </>
          )}
          {lesson && (
            <>
              <h3>{lesson.title}</h3>
              <div className="flex flex-wrap gap-2">
                <button onClick={() => start(lesson, false)}>
                  {t('fieldDesk.normal')}
                </button>
                <button onClick={() => start(lesson, true)}>
                  {t('fieldDesk.exceptionCase')}
                </button>
                <button
                  onClick={async () => {
                    try {
                      await invoke('save_handoff_lesson_cmd', {
                        content: JSON.stringify(lesson),
                      });
                    } catch (e) {
                      setError(String(e));
                    }
                  }}
                >
                  {t('fieldDesk.exportLesson')}
                </button>
                <button
                  onClick={() => {
                    setLesson(undefined);
                    setFeedback('');
                  }}
                >
                  {t('fieldDesk.library')}
                </button>
              </div>
              {attempt.complete ? (
                <>
                  <p role="status">
                    {t('fieldDesk.result', {
                      total: lesson.steps.length,
                      mistakes: attempt.mistakes,
                    })}
                    {attempt.firstMiss !== null && (
                      <>
                        {' '}
                        ·{' '}
                        {t('fieldDesk.firstMiss', {
                          step: attempt.firstMiss + 1,
                        })}
                      </>
                    )}
                  </p>
                  {result && (
                    <section>
                      <h4>
                        {t(
                          result.every((row) => row.matches)
                            ? 'fieldDesk.goalMet'
                            : 'fieldDesk.goalMissed',
                        )}
                      </h4>
                      <table>
                        <thead>
                          <tr>
                            <th>{t('fieldDesk.recordField')}</th>
                            <th>{t('fieldDesk.actual')}</th>
                            <th>{t('fieldDesk.target')}</th>
                          </tr>
                        </thead>
                        <tbody>
                          {result.map((row) => (
                            <tr key={row.field}>
                              <th>{row.field}</th>
                              <td>{row.actual ?? '—'}</td>
                              <td>
                                {row.expected ?? '—'} {row.matches ? '✓' : '×'}
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </section>
                  )}
                </>
              ) : (
                current && (
                  <section className="grid gap-2 rounded border border-border p-3">
                    <p>
                      {t(
                        scenario
                          ? 'fieldDesk.exceptionCase'
                          : 'fieldDesk.normal',
                      )}{' '}
                      · {attempt.index + 1}/{lesson.steps.length}
                    </p>
                    <h4>{current.prompt}</h4>
                    {current.mode === 'type' ? (
                      <form
                        onSubmit={(e) => {
                          e.preventDefault();
                          perform(input);
                        }}
                      >
                        <input
                          aria-label={t('fieldDesk.answer')}
                          value={input}
                          onChange={(e) => setInput(e.target.value)}
                        />
                        <button>{t('common.confirm')}</button>
                      </form>
                    ) : (
                      <div className="flex gap-2">
                        {((sessionSeed + attempt.index) % 2
                          ? [current.alternative, current.answer]
                          : [current.answer, current.alternative]
                        ).map((s) => (
                          <button key={s} onClick={() => perform(s)}>
                            {s}
                          </button>
                        ))}
                      </div>
                    )}
                    {feedback && <p role="status">{feedback}</p>}
                  </section>
                )
              )}
            </>
          )}
          {error && <p role="alert">{error}</p>}
        </div>
      </OverlayProvider>
    </dialog>
  );
}
