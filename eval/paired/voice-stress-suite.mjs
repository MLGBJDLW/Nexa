import { suite as voiceSuite } from './voice-suite.mjs';

// A deterministic synthetic challenge. Mix only fixed SAPI phrases and keep
// all audio in memory. No microphone or application receives the results.
function overlay(primary, secondary, delayMs, gain) {
  const source = Buffer.from(primary, 'base64');
  const background = Buffer.from(secondary, 'base64');
  const offset = delayMs * 16 * 2;
  const mixed = Buffer.alloc(Math.max(source.length, offset + background.length));
  for (let i = 0; i < mixed.length; i += 2) {
    const direct = i < source.length ? source.readInt16LE(i) : 0;
    const j = i - offset;
    const noise = j >= 0 && j < background.length ? background.readInt16LE(j) : 0;
    mixed.writeInt16LE(Math.round((direct + noise * gain) / (1 + gain)), i);
  }
  return mixed.toString('base64');
}

export function suite(root) {
  return voiceSuite(root, {
    arms: ['500ms-right-context', '300ms-right-context'],
    transform: worker => worker.replace('tail, rate / 2', 'tail, rate * 3 / 10'),
    tasks: ['bilingual', 'mixed', 'name', 'product', 'long', 'constraint',
      'bystander', 'reported', 'steer', 'echo', 'overlap', 'interrupt'],
    mix(fixtures) {
      fixtures.echo = overlay(fixtures.calendar, fixtures.calendar, 160, 0.35);
      fixtures.overlap = overlay(fixtures.product, fixtures.bystander, 80, 0.40);
      fixtures.interrupt = overlay(fixtures.stop, fixtures.calendar, 0, 0.30);
    },
  });
}
