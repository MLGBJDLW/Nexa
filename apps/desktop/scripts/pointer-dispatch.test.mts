import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fastMeasurements, fastPercentile, measureCommand, pointerDispatch } from '../src/features/computerUse/fastTiming.ts';

const moved = {
  action: 'move', button: null, moveEvents: 7, buttonDown: 0, buttonUp: 0,
  wheelX: 0, wheelY: 0, firstButtonDownUs: null, firstWheelUs: null, requestedDelivered: false,
};

test('hover motion does not create a click or a delivery from the tool status', () => {
  assert.deepEqual(pointerDispatch({ data: { pointerDispatch: moved } }), moved);
  assert.equal(pointerDispatch({ data: { evidence: { delivery: 'delivered', effectObserved: true } } }), undefined);
  const partial = { ...moved, action: 'click', button: 'right', buttonDown: 1,
    firstButtonDownUs: 0, requestedDelivered: null };
  assert.deepEqual(pointerDispatch({ pointerDispatch: { ...partial, title: 'private', x: 950 } }), partial);
  assert.equal(pointerDispatch({ pointerDispatch: { ...partial, moveEvents: -1 } }), undefined);
  assert.equal(pointerDispatch({ pointerDispatch: { ...partial, requestedDelivered: 'false' } }), undefined);
  assert.equal(pointerDispatch({ pointerDispatch: { ...partial, action: 'secret' } }), undefined);
});

test('native event counts and worker microseconds stay distinct from request times', () => {
  const timing = measureCommand('keyboard');
  const click = { ...moved, action: 'click', button: 'left', buttonDown: 2, buttonUp: 2,
    firstButtonDownUs: 76543, requestedDelivered: true };
  const wheel = { ...moved, action: 'scroll', wheelX: -2, wheelY: 3, firstWheelUs: 584, requestedDelivered: true };
  const send = (callId: string, artifacts: unknown) => timing.pointer({callId, toolName: 'computer_use', artifacts});
  send('private-a', { pointerDispatch: moved });
  send('private-a', { pointerDispatch: moved });
  send('private-b', { data: { pointerDispatch: click }, pointerDispatch: click });
  send('private-c', { pointerDispatch: wheel });
  timing.pointer({callId:'private-d',toolName:'computer_use',providerExecuted:true,artifacts:{pointerDispatch:wheel}});
  const snapshot = fastMeasurements();
  assert.deepEqual(snapshot.at(-1)?.pointer, [moved, click, wheel]);
  assert.equal(fastPercentile(snapshot,'delivery',0.5), null);
  assert.equal(fastPercentile(snapshot,'verification',0.5), null);
  assert.ok(!JSON.stringify(snapshot).includes('private'));
  send('private-a', { pointerDispatch: click });
  assert.deepEqual(snapshot.at(-1)?.pointer, [moved, click, wheel]);
  assert.deepEqual(fastMeasurements().at(-1)?.pointer, [click, click, wheel]);
  timing.count(3, 1, 'private-run');
  timing.count(3, 1, 'private-run');
  timing.count(1, 0, 'private-next');
  send('private-a', { pointerDispatch: wheel });
  const continued = fastMeasurements().at(-1);
  assert.deepEqual([continued?.tools, continued?.errors, continued?.pointer?.length], [4, 1, 4]);
  assert.ok(!JSON.stringify(continued).includes('private'));
});
