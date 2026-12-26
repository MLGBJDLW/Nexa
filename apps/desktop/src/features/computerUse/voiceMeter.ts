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

/** PCM callbacks still run when the originating window is in the background.
 * The analyser fallback is useful during device startup and on stalled input. */
export function captureMeter(publish:(levels:number[])=>void, sample?:(rms:number)=>void) {
  const push=voiceMeter(publish);
  let lastPcm=-Infinity;
  function observe(rms:number){push(rms);sample?.(rms);}
  return {
    pcm(chunk:Uint8Array) {
      lastPcm=performance.now();
      observe(pcmRms(chunk));
    },
    fallback(analyser:AnalyserNode) {
      const samples=new Uint8Array(analyser.fftSize);
      const timer=window.setInterval(()=>{
        if(performance.now()-lastPcm<85)return;
        analyser.getByteTimeDomainData(samples);
        let energy=0;
        for(const byte of samples) energy+=(byte-128)**2;
        observe(Math.sqrt(energy/samples.length)/128);
      },45);
      return ()=>window.clearInterval(timer);
    },
  };
}
