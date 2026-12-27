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
const size = 160; // 20 ms
const coefficients = Float64Array.from({ length: size / 2 }, (_, i) => 2 * Math.cos(2 * Math.PI * i / size));
const hann = Float64Array.from({ length: size }, (_, i) => 0.5 - 0.5 * Math.cos(2 * Math.PI * i / size));
function voiced(frame: Float32Array, open: boolean) {
  let mean = 0;
  for (const x of frame) mean += x / size;
  let power = 0;
  for (let i = 0; i < size; i++) {
    frame[i] -= mean;
    power += frame[i] ** 2;
  }
  if (power < size * (open ? 70 : 100) ** 2) return false;
  let periodic = false;
  for (let lag = 18; lag <= 104 && !periodic; lag++) {
    let cross = 0, energy = 0;
    for (let i = lag; i < size; i++) {
      const a = frame[i], b = frame[i - lag];
      cross += a * b;
      energy += a * a + b * b;
    }
    periodic = 2 * cross > energy * (open ? 0.30 : 0.42);
  }
  if (!periodic) return false;
  for (let i = 0; i < size; i++) frame[i] *= hann[i];
  // Goertzel powers at 50 Hz spacing. A single tone occupies up to three
  // neighboring bins, even if its frequency falls between bin centers.
  let total = 0, low = 0, mid = 0, tone = 0, previous = 0, before = 0;
  for (let k = 1; k < coefficients.length; k++) {
    const c = coefficients[k];
    let a = 0, b = 0;
    for (let i = 0; i < size; i++) {
      const next = frame[i] + c * a - b;
      b = a;
      a = next;
    }
    const energy = a * a + b * b - c * a * b;
    total += energy;
    if (k >= 2 && k <= 9) low += energy;
    if (k >= 6 && k <= 66) mid += energy;
    tone = Math.max(tone, before + previous + energy);
    before = previous;
    previous = energy;
  }
  return tone < total * 0.93 && low >= total * 0.015 && mid >= total * 0.045;
}

type SpeechEdge = 'speech' | 'pause';

/** Count audio time, not callbacks or wall time. The worklet may batch
 * packets after a renderer stall or split them on a recording boundary. */
function speechEdges(emit: (edge: SpeechEdge) => void) {
  const frame = new Float32Array(size);
  let sum = 0, samples = 0, offset = 0, consecutive = 0, quiet = 0;
  let open = false;
  return (chunk: Uint8Array, rate: number) => {
    if (rate !== 16_000 && rate !== 24_000) return;
    const view = new DataView(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    let speech = false;
    for (let i = 0; i + 1 < view.byteLength; i += 2) {
      sum += view.getInt16(i, true);
      if (++samples < rate / 8000) continue;
      frame[offset++] = sum / samples;
      sum = samples = 0;
      if (offset < size) continue;
      offset = 0;
      if (voiced(frame, open)) {
        if (open || ++consecutive >= 3) {
          open = speech = true;
          quiet = 0;
        }
      } else {
        consecutive = 0;
        if (open) quiet += 20;
      }
    }
    if (speech) emit('speech');
    if (open && quiet >= 500) {
      open = false;
      emit('pause');
    }
  };
}

/** The fallback can return the same analyser snapshot indefinitely. It
 * drives the visual meter only. Only fresh PCM can arm or end a phrase. */
export function captureMeter(publish:(levels:number[])=>void, sample?:(edge:SpeechEdge)=>void) {
  const push=voiceMeter(publish);
  const detect = sample && speechEdges(sample);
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
