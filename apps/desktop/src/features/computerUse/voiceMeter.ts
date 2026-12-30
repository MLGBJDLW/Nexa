/** Normalize the actual PCM, before any echo mask or transport queue. The
 * small window receives amplitudes only. Quiet speech needs more resolution
 * than the byte-valued Web Audio analyser provides on some devices. */
export function pcmRms(chunk:Uint8Array):number {
  const view=new DataView(chunk.buffer,chunk.byteOffset,chunk.byteLength);
  const count=Math.floor(view.byteLength/2);
  let energy=0;
  for(let i=0;i<count;i++){
    const value=view.getInt16(i*2,true)/32768;
    energy+=value*value;
  }
  return Math.sqrt(energy/Math.max(1,count));
}

export function voiceMeter(publish:(levels:number[])=>void) {
  const history=Array<number>(18).fill(0);
  let level=0;
  let last=-Infinity;
  let peak=0;
  return (rms:number,now=performance.now())=>{
    peak=Math.max(peak,rms);
    if(now-last<34)return;
    last=now;
    const next=Math.max(0,Math.min(1,(20*Math.log10(Math.max(peak,1e-6))+61)/43));
    peak=0;
    level=next>level ? level*.14+next*.86 : level*.61+next*.39;
    const tail=history.pop();
    history.unshift(Math.round(level*100)/100);
    if(!tail && !history.some(Boolean))return;
    publish(Array.from({length:35},(_,i)=>{
      const distance=Math.abs(i-17);
      return history[distance]*(1-.67*distance/17)*(i%2 ? .91 : 1);
    }));
  };
}

// Match the live speech gate's 8 kHz analysis rate. Check periodicity and
// spread across harmonics, since a bell can be both loud and periodic.
const hop = 80; // 10 ms at 8 kHz
const size = 2 * hop;
const strongRms = 1300; // PCM16. Only clear speech can bypass the weak-signal test.
const coefficients = Float64Array.from({ length: size / 2 }, (_, i) => 2 * Math.cos(2 * Math.PI * i / size));
const hann = Float64Array.from({ length: size }, (_, i) => 0.5 - 0.5 * Math.cos(2 * Math.PI * i / size));
function correlation(frame:Float32Array, lag:number) {
  let cross = 0, energy = 0;
  for (let i = lag; i < frame.length; i++) {
    const a = frame[i], b = frame[i - lag];
    cross += a * b;
    energy += a * a + b * b;
  }
  return 2 * cross / Math.max(1, energy);
}

// Match live_analysis/speech_gate.rs on the dictation path. Pre-emphasis
// is local to detection. The original PCM still goes to the recognizer.
function speechScore(frame:Float32Array, difference:Float32Array, bins:Float64Array, open:boolean) {
  if (!open) {
    for (let i=0; i<difference.length; i++) difference[i] = frame[i+1] - .86 * frame[i];
  }
  const minimum = open ? .30 : .42;
  let periodicity = 0, period = 0;
  for (let lag = 18; lag <= 104; lag++) {
    const value = correlation(frame, lag);
    if (value < minimum || value <= periodicity || (!open && correlation(difference,lag) < .39)) continue;
    periodicity = value;
    period = lag;
    if (open || value >= .60) break;
  }
  if (periodicity < minimum) return 0;
  for (let i = 0; i < size; i++) frame[i] *= hann[i];
  let total = 0, low = 0, mid = 0;
  for (let k = 1; k < coefficients.length; k++) {
    const c = coefficients[k];
    let a = 0, b = 0;
    for (let i = 0; i < size; i++) {
      const next = frame[i] + c * a - b;
      b = a;
      a = next;
    }
    const energy = bins[k] = Math.max(0, a * a + b * b - c * a * b);
    total += energy;
    if (k >= 2 && k <= 9) low += energy;
    if (k >= 6 && k <= 66) mid += energy;
  }
  if (low < total * .015 || mid < total * .045) return 0;
  // A harmonic chime can sound periodic too. Check the two strongest
  // non-overlapping peaks and the energy outside both of them.
  let peak = 0, first = 0, second = 0;
  for (let i=0; i+2<bins.length; i++) {
    const power = bins[i] + bins[i+1] + bins[i+2];
    if (power >= first) { first=power; peak=i; }
  }
  for (let i=0; i+2<bins.length; i++) {
    if (Math.abs(peak-i) >= 3) second=Math.max(second, bins[i]+bins[i+1]+bins[i+2]);
  }
  if (first >= total*.93 || first + second >= total*.974 || second < (total-first)*.18) return 0;
  for (let k=1; k<bins.length; k++) bins[k] /= total;
  return { points: periodicity >= .60 && low >= total*.05 ? 2 : 1, period };
}

function spectrumChanged(reference:Float64Array, bins:Float64Array) {
  let change = 0;
  for (let k=10; k<bins.length; k++) change += Math.abs(reference[k] - bins[k]);
  return change >= .028;
}

type SpeechEdge = 'speech' | 'pause';

/** Count audio time, not callbacks or wall time. The worklet may batch
 * packets after a renderer stall or split them on a recording boundary. */
function speechEdges(emit: (edge: SpeechEdge) => void, stopCandidate?:()=>boolean) {
  const window = new Float32Array(size);
  const frame = new Float32Array(size);
  const difference = new Float32Array(size-1);
  const bins = new Float64Array(size/2);
  const reference = new Float64Array(bins.length);
  let sum = 0, samples = 0, offset = 0, score = 0, quiet = 0;
  let noise = 0, peak = 0;
  let windows = 0, changing = false, strongWindows = 0;
  let open = false;
  const resetEvidence = () => {
    peak = score = windows = 0;
    changing = false;
    strongWindows = 0;
  };
  return (chunk: Uint8Array, rate: number) => {
    if (rate !== 16_000 && rate !== 24_000) return;
    const view = new DataView(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    let speech = false;
    for (let i = 0; i + 1 < view.byteLength; i += 2) {
      sum += view.getInt16(i, true);
      if (++samples < rate / 8000) continue;
      window[offset++] = sum / samples;
      sum = samples = 0;
      if (offset < size) continue;
      let mean = 0, power = 0, tail = 0, tailSum = 0;
      for (const sample of window) mean += sample / size;
      for (let j=0; j<size; j++) {
        frame[j] = window[j] - mean;
        const sq = frame[j] ** 2;
        power += sq;
        if (j >= hop) { tail += sq; tailSum += frame[j]; }
      }
      window.copyWithin(0,hop);
      offset=hop;
      // A vowel in the previous half must not turn a silent tail into a
      // voiced frame just because the mean of the whole window changed.
      const rms = Math.sqrt(power / size);
      const recent = Math.sqrt(Math.max(0, tail / hop - (tailSum / hop) ** 2));
      const threshold = Math.max(92,Math.min(680,2.3*noise)) * (open ? .72 : 1);
      const evidence = rms >= threshold && recent >= threshold && (open || recent >= peak*.40)
        ? speechScore(frame,difference,bins,open) : 0;
      if (!evidence) {
        if (!open && rms < threshold) noise += .09 * (rms - noise);
        resetEvidence();
        if (open) quiet += 10;
        continue;
      }
      // Match the native gate. A loud motor with only a few harmonics
      // must show spectral change too. Include a two-bin leakage margin
      // above the fourth harmonic before allowing the 40 ms path.
      let upper = 0;
      if (recent >= strongRms) {
        for (let k = Math.ceil(4 * size / evidence.period) + 2; k < bins.length; k++) upper += bins[k];
      }
      const strong = upper >= .003;
      if (strong && strongWindows === 0 && windows >= 2) resetEvidence();
      // One mixed window at a phase discontinuity cannot preload a tone.
      strongWindows = strong ? Math.min(2,strongWindows+1) : 0;
      peak = Math.max(peak,recent);
      windows = Math.min(4,windows+1);
      score = Math.min(5,score+evidence.points);
      if (windows === 2) reference.set(bins);
      if (strongWindows < (open ? 1 : 2)) {
        const changed = windows > 2 && spectrumChanged(reference,bins);
        const repeated = changing && changed;
        changing = changed;
        // Stationary harmonics must not extend a phrase indefinitely.
        if (windows < 4 || !repeated || score < 5) {
          if (open) quiet += 10;
          continue;
        }
      }
      if (!open && score < 5) continue;
      open=speech=true;
      quiet=0;
      resetEvidence();
    }
    if (speech) emit('speech');
    // A complete short stop hypothesis can request a faster final transcript.
    // Only the final words or an addressed stop can control the task.
    if (open && quiet >= (stopCandidate?.() ? 200 : 500)) {
      open = false;
      resetEvidence();
      emit('pause');
    }
  };
}

/** The fallback can return the same analyser snapshot indefinitely. It
 * drives the visual meter only. Only fresh PCM can arm or end a phrase. */
export function captureMeter(publish:(levels:number[])=>void, sample?:(edge:SpeechEdge)=>void, stopCandidate?:()=>boolean) {
  const push=voiceMeter(publish);
  const detect = sample && speechEdges(sample, stopCandidate);
  let lastPcm=-Infinity;
  return {
    pcm(chunk:Uint8Array, rate?:number) {
      lastPcm=performance.now();
      push(pcmRms(chunk));
      if (rate) detect?.(chunk, rate);
    },
    fallback(analyser:AnalyserNode) {
      const samples=new Uint8Array(analyser.fftSize);
      const timer=window.setInterval(()=>{
        if(performance.now()-lastPcm<85)return;
        analyser.getByteTimeDomainData(samples);
        let energy=0;
        for(const byte of samples) energy+=(byte-128)**2;
        push(Math.sqrt(energy/samples.length)/128);
      },45);
      return ()=>window.clearInterval(timer);
    },
  };
}
