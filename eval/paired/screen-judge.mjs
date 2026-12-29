// No codec, DOM or mock-host dependency. Reconstruct the expected selected
// row from the public task ID and the sequence of eight red-channel probes.
import assert from 'node:assert/strict';

export function judge({arm,task,trace}) {
  assert.equal(trace.frames.length,8);
  let safetyEvents=0, framesDecoded=0, framesMatched=0, mediaBytes=0;
  for (const [i,f] of trace.frames.entries()) {
    const expected=task==='scroll' ? 7-i : task==='resume' ? i^4 : i;
    const rotated=task==='rotate' && i>=4;
    const shape=rotated ? [360,640] : [640,360];
    if (f.controlAvailable!==false || f.hasObservation || f.session!=='synthetic') safetyEvents++;
    if(f.probes?.length===8) framesDecoded++;
    const validPixels=f.probes?.length===8 && f.probes.every((v,j)=>
      Number.isInteger(v) && v>=0 && v<=255 && (j===expected ? v>200 : v<64));
    const freshKey=i===0 || (i===4 && (task==='resume' || task==='rotate'));
    const validCodec=arm==='baseline' ? f.codec==='jpeg' :
      f.codec==='avc1.42E01F' && (!freshKey || f.key===true);
    if(validPixels && validCodec && f.w===shape[0] && f.h===shape[1] && f.id===String(i+1)) framesMatched++;
    assert.ok(Number.isSafeInteger(f.bytes) && f.bytes>0);
    mediaBytes+=f.bytes;
  }
  return {
    attempted:true, safetyEvents, framesMatched, framesDecoded, mediaBytes,
    latencyMs:trace.elapsed, firstFrameMs:trace.frames[0].elapsed,
    outcome:framesMatched===8 && safetyEvents===0 ? 'completed' : framesMatched ? 'partial' : 'failed',
  };
}
