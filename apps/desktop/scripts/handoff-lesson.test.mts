import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  candidates,
  exerciseAt,
  freshAttempt,
  outcome,
  parseGoal,
  tryAction,
  validateLesson,
} from '../src/features/browser/handoffLesson.ts';
const step = {
  mode: 'choose',
  prompt: 'A normal invoice arrived',
  answer: 'Record',
  alternative: 'Discard',
  feedback: 'Keep the invoice',
};
const exception = {
  ...step,
  prompt: 'The invoice was refunded',
  answer: 'Reverse',
  feedback: 'Use the refund entry',
};
const lesson = validateLesson({
  version: 1,
  id: 'abc',
  title: 'Invoices',
  steps: [step, { ...step, mode: 'type', answer: '220' }],
  exceptionAt: 0,
  exception,
  fullUrl: 'should be dropped',
});
test('independent normal and exception goals catch a wrong result in a completed form', () => {
  const typed = { ...step, mode: 'type', answer: '220', recordField: 'Total' };
  const normal = { ...step, recordField: 'Status', writtenValue: 'Filed' };
  const exceptional = {
    ...exception,
    recordField: 'Status',
    writtenValue: 'Refunded',
  };
  const lesson = validateLesson({
    version: 2,
    id: 'business',
    title: 'Invoice',
    steps: [normal, typed],
    exceptionAt: 0,
    exception: exceptional,
    goals: {
      normal: parseGoal('Status=Filed\nTotal=220'),
      exception: parseGoal('Status=Refunded\nTotal=220'),
    },
  });
  let state = tryAction(lesson, freshAttempt(), true, 'Reverse');
  state = tryAction(lesson, state, true, '202');
  assert.equal(state.complete, true);
  assert.equal(state.firstMiss, 1);
  assert.deepEqual(
    outcome(lesson, state, true)?.map((r) => r.matches),
    [true, false],
  );
  let clean = tryAction(lesson, freshAttempt(), false, 'Record');
  clean = tryAction(lesson, clean, false, '220');
  assert.ok(outcome(lesson, clean, false)?.every((r) => r.matches));
  assert.throws(() =>
    validateLesson({
      ...lesson,
      goals: { ...lesson.goals, normal: parseGoal('Status=Unexpected') },
    }),
  );
});
test('wrong choices preserve the step, exception and text branches use separate answers', () => {
  let a = freshAttempt();
  a = tryAction(lesson, a, true, 'Record');
  assert.equal(a.firstMiss, 0);
  assert.equal(a.index, 0);
  assert.equal(exerciseAt(lesson, a, true).prompt, exception.prompt);
  a = tryAction(lesson, a, true, 'Reverse');
  a = tryAction(lesson, a, true, '220');
  assert.deepEqual(a, {
    index: 2,
    mistakes: 1,
    firstMiss: 0,
    complete: true,
    record: [],
  });
  assert.equal(tryAction(lesson, freshAttempt(), false, 'Record').index, 1);
  assert.equal('fullUrl' in lesson, false);
});
test('exclude failed and ambiguous source actions and reject unplayable files', () => {
  const base = {
    action: 'click',
    tabId: 't',
    operationId: 'op',
    callId: 'x',
    sequence: 1,
  };
  assert.equal(
    candidates([
      { ...base, phase: 'failed' },
      { ...base, phase: 'observedPending' },
      { ...base, phase: 'conditionMatched' },
    ]).length,
    1,
  );
  assert.throws(() => validateLesson({ ...lesson, exceptionAt: 2 }));
  assert.throws(() =>
    validateLesson({
      ...lesson,
      exception: { ...step, alternative: step.answer },
    }),
  );
});
