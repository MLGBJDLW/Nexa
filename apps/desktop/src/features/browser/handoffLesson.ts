import type { BrowserActionEntry } from './actionProjection';
export type Exercise = {
  prompt: string;
  answer: string;
  alternative: string;
  feedback: string;
  mode: 'choose' | 'type';
  recordField?: string;
  writtenValue?: string;
};
export type RecordField = { field: string; value: string };
export type Lesson = {
  version: 1 | 2;
  id: string;
  title: string;
  steps: Exercise[];
  exceptionAt: number;
  exception: Exercise;
  goals?: { normal: RecordField[]; exception: RecordField[] };
};
export type Attempt = {
  index: number;
  mistakes: number;
  firstMiss: number | null;
  complete: boolean;
  record: RecordField[];
};
export const freshAttempt = (): Attempt => ({
  index: 0,
  mistakes: 0,
  firstMiss: null,
  complete: false,
  record: [],
});

export function parseGoal(text: string): RecordField[] {
  return text
    .split(/\r?\n/)
    .filter((line) => line.trim())
    .map((line) => {
      const divider = line.indexOf('=');
      if (divider < 1) throw Error('Use field=value');
      return {
        field: line.slice(0, divider).trim(),
        value: line.slice(divider + 1).trim(),
      };
    });
}
export function outcome(lesson: Lesson, state: Attempt, exception: boolean) {
  const target = lesson.goals?.[exception ? 'exception' : 'normal'];
  if (!target) return null;
  const actual = new Map(state.record.map((pair) => [pair.field, pair.value]));
  const expected = new Map(target.map((pair) => [pair.field, pair.value]));
  return [...new Set([...actual.keys(), ...expected.keys()])].map((field) => ({
    field,
    actual: actual.get(field),
    expected: expected.get(field),
    matches: actual.get(field) === expected.get(field),
  }));
}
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
  const ex = exerciseAt(lesson, state, exception);
  const right = ex.answer.trim() === value.trim();
  // Editable business fields may advance with a wrong nonempty value; the
  // final record comparison must be able to catch a procedurally complete run.
  const commitsValue =
    lesson.version === 2 &&
    ex.mode === 'type' &&
    !!value.trim() &&
    !!ex.recordField;
  if (!right && !commitsValue)
    return {
      ...state,
      mistakes: state.mistakes + 1,
      firstMiss: state.firstMiss ?? state.index,
    };
  const record = ex.recordField
    ? [
        ...state.record.filter((item) => item.field !== ex.recordField),
        {
          field: ex.recordField,
          value: ex.mode === 'type' ? value.trim() : ex.writtenValue!,
        },
      ]
    : state.record;
  return {
    ...state,
    record,
    mistakes: state.mistakes + (right ? 0 : 1),
    firstMiss: right ? state.firstMiss : (state.firstMiss ?? state.index),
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
    const writes: Partial<Exercise> = {};
    if (v2 && e.recordField) {
      writes.recordField = value(e.recordField, 100);
      if (mode === 'choose') writes.writtenValue = value(e.writtenValue);
    }
    return {
      ...writes,
      prompt: value(e.prompt),
      answer,
      alternative,
      feedback: value(e.feedback),
      mode,
    };
  }
  const v = object(raw);
  const v2 = v.version === 2;
  if (
    (v.version !== 1 && !v2) ||
    !Array.isArray(v.steps) ||
    !v.steps.length ||
    v.steps.length > 24 ||
    typeof v.exceptionAt !== 'number' ||
    !Number.isInteger(v.exceptionAt) ||
    v.exceptionAt < 0 ||
    v.exceptionAt >= v.steps.length
  )
    throw Error('Invalid practice steps');
  const lesson: Lesson = {
    version: v2 ? 2 : 1,
    id: value(v.id, 96),
    title: value(v.title, 100),
    steps: v.steps.map(exercise),
    exceptionAt: v.exceptionAt,
    exception: exercise(v.exception),
  };
  if (v2) {
    const goals = object(v.goals);
    function target(raw: unknown, steps: Exercise[]): RecordField[] {
      if (!Array.isArray(raw) || !raw.length || raw.length > 24)
        throw Error('Missing business record');
      const result = raw.map((item) => {
        const row = object(item);
        return { field: value(row.field, 100), value: value(row.value) };
      });
      const reachable = new Map(
        steps
          .filter((s) => s.recordField)
          .map((s) => [
            s.recordField!,
            s.mode === 'type' ? s.answer : s.writtenValue!,
          ]),
      );
      if (
        new Set(result.map((r) => r.field)).size !== result.length ||
        result.length !== reachable.size ||
        result.some((r) => reachable.get(r.field) !== r.value)
      )
        throw Error('Successful steps must produce the target record');
      return result;
    }
    lesson.goals = {
      normal: target(goals.normal, lesson.steps),
      exception: target(
        goals.exception,
        lesson.steps.map((s, i) =>
          i === lesson.exceptionAt ? lesson.exception : s,
        ),
      ),
    };
  }
  return lesson;
}
