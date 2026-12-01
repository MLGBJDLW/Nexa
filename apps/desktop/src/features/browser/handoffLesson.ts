import type { BrowserActionEntry } from './actionProjection';
export type Exercise = {
  prompt: string;
  answer: string;
  alternative: string;
  feedback: string;
  mode: 'choose' | 'type';
};
export type Lesson = {
  version: 1;
  id: string;
  title: string;
  steps: Exercise[];
  exceptionAt: number;
  exception: Exercise;
};
export type Attempt = {
  index: number;
  mistakes: number;
  firstMiss: number | null;
  complete: boolean;
};
export const freshAttempt = (): Attempt => ({
  index: 0,
  mistakes: 0,
  firstMiss: null,
  complete: false,
});
export function candidates(entries: BrowserActionEntry[]) {
  return entries.filter((e) =>
    ['verified', 'conditionMatched', 'observedChanged'].includes(e.phase),
  );
}
export function exerciseAt(
  lesson: Lesson,
  attempt: Attempt,
  exception: boolean,
) {
  return exception && attempt.index === lesson.exceptionAt
    ? lesson.exception
    : lesson.steps[attempt.index];
}
export function tryAction(
  lesson: Lesson,
  state: Attempt,
  exception: boolean,
  value: string,
): Attempt {
  if (state.complete) return state;
  const right =
    exerciseAt(lesson, state, exception).answer.trim() === value.trim();
  if (!right)
    return {
      ...state,
      mistakes: state.mistakes + 1,
      firstMiss: state.firstMiss ?? state.index,
    };
  return {
    ...state,
    index: state.index + 1,
    complete: state.index + 1 === lesson.steps.length,
  };
}
export function validateLesson(raw: unknown): Lesson {
  function object(v: unknown): Record<string, unknown> {
    if (!v || typeof v !== 'object' || Array.isArray(v))
      throw Error('Invalid practice file');
    return v as Record<string, unknown>;
  }
  function value(v: unknown, max = 400) {
    if (typeof v !== 'string' || !v.trim() || v.length > max)
      throw Error('Invalid practice text');
    return v.trim();
  }
  function exercise(v: unknown): Exercise {
    const e = object(v),
      mode = e.mode;
    if (mode !== 'choose' && mode !== 'type')
      throw Error('Invalid exercise mode');
    const answer = value(e.answer),
      alternative = mode === 'choose' ? value(e.alternative) : '';
    if (answer === alternative) throw Error('Choices must be different');
    return {
      prompt: value(e.prompt),
      answer,
      alternative,
      feedback: value(e.feedback),
      mode,
    };
  }
  const v = object(raw);
  if (
    v.version !== 1 ||
    !Array.isArray(v.steps) ||
    !v.steps.length ||
    v.steps.length > 24 ||
    typeof v.exceptionAt !== 'number' ||
    !Number.isInteger(v.exceptionAt) ||
    v.exceptionAt < 0 ||
    v.exceptionAt >= v.steps.length
  )
    throw Error('Invalid practice steps');
  return {
    version: 1,
    id: value(v.id, 96),
    title: value(v.title, 100),
    steps: v.steps.map(exercise),
    exceptionAt: v.exceptionAt,
    exception: exercise(v.exception),
  };
}
