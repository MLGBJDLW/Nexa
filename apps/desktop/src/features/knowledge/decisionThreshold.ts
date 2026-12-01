export interface CostRange {
  fixedA: string;
  rateA: string;
  fixedB: string;
  rateB: string;
  low: string;
  high: string;
}

// Decimal fixed point keeps equal prices equal, including fractional tariffs and volumes.
const scale = 10000n;
function decimal(text: string): bigint | null {
  const value = text.trim();
  if (!/^\d{1,12}(?:[.,]\d{1,4})?$/.test(value)) return null;
  const [whole, fraction = ''] = value.replace(',', '.').split('.');
  return BigInt(whole) * scale + BigInt(fraction.padEnd(4, '0'));
}

function fractionString(n: bigint, d: bigint): string {
  if (n === 0n) return '0';
  if (d < 0n) {
    n = -n;
    d = -d;
  }
  const sign = n < 0n ? '-' : '';
  const magnitude = n < 0n ? -n : n;
  let a = magnitude,
    b = d;
  while (b) {
    const r = a % b;
    a = b;
    b = r;
  }
  const num = magnitude / a,
    den = d / a;
  // Print an exact decimal when possible. A repeating decimal remains a fraction.
  let factor = den;
  while (factor % 2n === 0n) factor /= 2n;
  while (factor % 5n === 0n) factor /= 5n;
  if (factor !== 1n) return sign + num + '/' + den;
  let remainder = num % den;
  let digits = '';
  while (remainder) {
    remainder *= 10n;
    digits += String(remainder / den);
    remainder %= den;
  }
  return sign + String(num / den) + (digits ? '.' + digits : '');
}

export function compareTariffs(input: CostRange) {
  const values = [input.fixedA, input.rateA, input.fixedB, input.rateB, input.low, input.high].map(
    decimal,
  );
  if (values.some((v) => v === null)) return null;
  const [fixedA, rateA, fixedB, rateB, low, high] = values as bigint[];
  if (high < low) return null;
  const base = fixedA - fixedB,
    rate = rateA - rateB;
  const difference = (volume: bigint) => base * scale + rate * volume;
  const left = difference(low),
    right = difference(high);
  const lowWinner = left < 0n ? 'A' : left > 0n ? 'B' : 'tie';
  const highWinner = right < 0n ? 'A' : right > 0n ? 'B' : 'tie';
  const changesWinner = left * right < 0n;
  return {
    lowWinner,
    highWinner,
    changesWinner,
    tieAtEdge: (left === 0n) !== (right === 0n),
    winner: changesWinner || (left === 0n && right === 0n) ? null : left < 0n || right < 0n ? 'A' : 'B',
    crossover: rate === 0n || base * rate > 0n ? null : fractionString(-base, rate),
  };
}
