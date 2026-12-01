import assert from 'node:assert/strict';
import test from 'node:test';
import { compareTariffs } from '../src/features/knowledge/decisionThreshold.ts';

test('pricing changes are exact throughout the proposed usage interval', () => {
  const cases = [
    ['1000', '2', '300', '4', '300', '400', 'flip', '350'],
    ['1000', '2', '300', '4', '400', '500', 'A', '350'],
    ['1000', '2', '300', '4', '300', '349', 'B', '350'],
    ['1000', '2', '300', '4', '350', '500', 'A-edge', '350'],
    ['1000', '2', '300', '4', '300', '350', 'B-edge', '350'],
    ['1000', '2', '300', '4', '350', '350', 'tie', '350'],
    ['0', '2', '0', '4', '0', '50', 'A-edge', '0'],
    ['0', '2', '0', '4', '1', '50', 'A', '0'],
    ['0', '0', '0', '0', '0', '0', 'tie', null],
    ['0', '0', '0', '0', '0', '100', 'tie', null],
    ['100', '0', '110', '0', '0', '100', 'A', null],
    ['110', '0', '100', '0', '0', '100', 'B', null],
    ['11', '5', '10', '2', '0', '100', 'B', null],
    ['10', '2', '11', '5', '0', '100', 'A', null],
    ['0', '3', '1', '0', '0', '1', 'flip', '1/3'],
    ['0,3', '0', '0', '0,1', '2', '4', 'flip', '3'],
    ['0.0001', '0', '0', '1', '0', '0.0001', 'B-edge', '0.0001'],
    ['999999999999', '1', '999999999998', '2', '0', '2', 'flip', '1'],
    ['0', '1', '10', '0', '1', '1', 'A', '10'],
    ['10', '0', '0', '1', '11', '11', 'A', '10'],
  ] as const;
  for (const [fixedA, rateA, fixedB, rateB, low, high, outcome, crossover] of cases) {
    const result = compareTariffs({ fixedA, rateA, fixedB, rateB, low, high });
    assert.ok(result);
    const actual = result.changesWinner
      ? 'flip'
      : result.winner
        ? result.winner + (result.tieAtEdge ? '-edge' : '')
        : 'tie';
    assert.deepEqual([actual, result.crossover], [outcome, crossover]);
  }
});

test('malformed, reversed and oversized ranges cannot initiate a search', () => {
  const valid = { fixedA: '1', rateA: '1', fixedB: '2', rateB: '2', low: '0', high: '12' };
  for (const invalid of ['', '-1', '1e9', 'NaN', '1.00001', '1234567890123']) {
    assert.equal(compareTariffs({ ...valid, low: invalid }), null);
  }
  assert.equal(compareTariffs({ ...valid, low: '13' }), null);
});
