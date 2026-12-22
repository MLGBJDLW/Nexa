import { LiveAudioQueue } from '../src/features/live/liveAudioQueue';
import { LivePlayback } from '../src/features/live/livePlayback';
import { DuplexDelegations } from '../src/features/live/duplexDelegations';
import { TerminalPcmDelivery } from '../src/features/voice/terminalPcmDelivery';
import { applyLiveEvent, type LiveSnapshot } from '../src/features/live/liveTransport';

function check(value: unknown, message: string): asserts value { if (!value) throw new Error(message); }
async function run() {
  const starts: number[] = [];
  const output = {
    state: 'running', currentTime: 0, destination: {},
    createAnalyser: () => ({ connect() {}, disconnect() {} }),
    createBuffer: (_channels: number, length: number) => ({ length, getChannelData: () => new Float32Array(length) }),
    createBufferSource: () => ({ connect() {}, disconnect() {}, stop() {}, start: (time: number) => starts.push(time) }),
  };
  const playback = new LivePlayback(output as unknown as AudioContext, () => {});
  const chunk = btoa('\0'.repeat(960)); // 20 ms of mono PCM16 at 24 kHz
  for (const arrival of [0, 0.035, 0.043, 0.066]) {
    output.currentTime = arrival;
    playback.play('live-audio-0', 0, chunk);
  }
  check(starts.every((time, index) => index === 0 || Math.abs(time - starts[index - 1] - 0.02) < 0.000001),
    `network jitter inserted a gap in GPT-Live PCM playback: ${starts.join(', ')}`);
  playback.interrupt(false);
  playback.play('live-audio-0', 0, chunk);
  check(starts.length === 5, 'paired reconnect must play fresh PCM from the same continuous provider item');
  for (const continuous of [true, false]) {
    const nodes: { buffer: AudioBuffer; onended(): void }[] = [];
    const speaking: boolean[] = [];
    const device = { ...output, currentTime: 0, createBufferSource() {
      const node = { buffer: null! as AudioBuffer, onended() {}, connect() {}, disconnect() {}, stop() {}, start() { nodes.push(node); } };
      return node;
    } };
    const voice = new LivePlayback(device as unknown as AudioContext, active => speaking.push(active), continuous);
    for (let i = 0; i < 3_000; i++) {
      check(!voice.play('long', 0, chunk), 'a burst of speech was truncated after ' + i * 20 + ' ms');
    }
    let samples = 0;
    while (nodes.length) {
      check(nodes.length < 64, 'only a short window should occupy Web Audio nodes');
      const node = nodes.shift()!;
      samples += node.buffer.length;
      device.currentTime = 0.06 + samples / 24_000;
      node.onended();
    }
    check(samples === 60 * 24_000 && speaking.join() === 'true,false', 'the whole minute must drain once without flicker');
    voice.play('a', 0, btoa('\0'.repeat(96_000)));
    voice.play('b', 1, chunk);
    device.currentTime += .1851;
    const positions = voice.interrupt();
    check(positions.length === 2 && positions[0].audioEndMs === 125 && positions[1].audioEndMs === 0,
      'barge-in must include buffered items without counting unheard samples');
  }
  const pending = [{ id: 'call1', prompt: 'Start the background job' }];
  const calls: string[] = [];
  const results: string[] = [];
  const delivery = new DuplexDelegations(async prompt => {
    calls.push(prompt);
    return 'Job started';
  }, async (id, result) => {
    results.push(id + ' ' + result);
    if (results.length === 1) throw new Error('Connection reset');
  }, () => true, error => { throw error; });
  delivery.reconcile(pending, false);
  delivery.reconcile(pending, true);
  delivery.reconcile(pending, true);
  await new Promise(resolve => setTimeout(resolve, 0));
  delivery.reconcile(pending, true);
  await new Promise(resolve => setTimeout(resolve, 0));
  delivery.reconcile(pending, true);
  check(calls.length === 1 && results.length === 2 && results[0] === results[1], 'lost acknowledgement retries the same result without rerunning chat tools');
  let finish!: (reply: string) => void;
  let aborted = false;
  const followups: string[] = [];
  const cancelled = new DuplexDelegations((prompt, signal) => new Promise(resolve => {
    if (prompt === 'Change the job') { resolve('Changed'); return; }
    finish = resolve;
    signal.addEventListener('abort', () => { aborted = true; });
  }), async (id, result) => { followups.push(id + ' ' + result); }, () => false, error => { throw error; });
  cancelled.reconcile(pending, true);
  cancelled.reconcile([...pending, { id: 'call2', prompt: 'Change the job' }], true);
  await new Promise(resolve => setTimeout(resolve, 0));
  check(followups.join() === 'call2 Changed', 'a second voice request can steer work in progress');
  cancelled.reconcile([], true);
  finish('old reply');
  await new Promise(resolve => setTimeout(resolve, 0));
  check(aborted && followups.length === 1, 'Gemini cancellation drops the outstanding voice response');
  const sent: Uint8Array[] = []; let unblock!: () => void; let failures = 0;
  const gate = new Promise<void>(resolve => { unblock = resolve; });
  const queue = new LiveAudioQueue(4, async chunk => { sent.push(chunk); await gate; }, () => { failures++; });
  check(queue.append(new Uint8Array([1, 2])), 'first worklet chunk accepted');
  check(queue.append(new Uint8Array([3, 4])), 'second chunk completes one packet');
  check(sent.length === 1 && sent[0].join(',') === '1,2,3,4', 'worklet data stays ordered and is grouped');
  for (let i = 0; i < 8; i++) check(queue.append(new Uint8Array([0,0,0,0])), 'bounded backlog accepts eight packets');
  check(!queue.append(new Uint8Array([0,0,0,0])), 'a stalled sink closes on overflow');
  unblock(); await Promise.resolve(); await Promise.resolve();
  check(sent.length === 1 && failures === 1, 'overflow discards backlog and reports once');
  check(!queue.append(new Uint8Array([0,0])), 'closed capture cannot resume after the sink recovers');
  const pipelined: number[] = [];
  const acknowledgements: Array<() => void> = [];
  const network = new LiveAudioQueue(2, chunk => {
    pipelined.push(chunk[0]);
    return new Promise<void>(resolve => acknowledgements.push(resolve));
  }, () => { throw new Error('healthy remote acknowledgements must not overflow'); }, 4);
  for (let i = 0; i < 6; i++) network.append(new Uint8Array([i, i]));
  check(pipelined.join(',') === '0,1,2,3', 'network window sends ordered PCM without waiting for one RTT per packet');
  acknowledgements[2](); await new Promise(resolve => setTimeout(resolve, 0));
  check(pipelined.join(',') === '0,1,2,3,4', 'an acknowledgement releases exactly one bounded slot');
  network.pause(); acknowledgements[0](); await new Promise(resolve => setTimeout(resolve, 0));
  network.resume(); network.append(new Uint8Array([7, 7]));
  check(pipelined.join(',') === '0,1,2,3,4,7', 'route changes discard queued stale PCM without reordering new audio');
  network.close(); acknowledgements.forEach(ack => ack());
  let reconnects = 0;
  const recoveryPackets: number[] = [];
  let releaseStall!: () => void;
  const stalledNetwork = new LiveAudioQueue(2, async bytes => { recoveryPackets.push(bytes[0]); await new Promise<void>(resolve => { releaseStall = resolve; }); },
    () => { throw new Error('network congestion must reconnect instead of terminating Live'); }, 1, () => { reconnects++; });
  for (let i = 0; i < 10; i++) check(stalledNetwork.append(new Uint8Array([i,i])), 'overloaded remote capture remains resumable');
  check(reconnects === 1, 'a full remote queue enters the reconnect protocol exactly once');
  releaseStall(); await new Promise(resolve => setTimeout(resolve, 0));
  stalledNetwork.resume(); stalledNetwork.append(new Uint8Array([42,42]));
  check(recoveryPackets.join(',') === '0,42', 'reconnection discards old audio and resumes with fresh PCM');
  releaseStall(); stalledNetwork.close();
  const tail: number[][] = [];
  const finalPacket = new LiveAudioQueue(4, async bytes => { tail.push([...bytes]); }, () => { throw new Error('tail delivery failed'); });
  finalPacket.append(new Uint8Array([1, 2]));
  await finalPacket.finish();
  check(tail.length === 1 && tail[0].join(',') === '1,2', 'dictation finalization delivers short terminal PCM before asking the provider to finish');
  check(!finalPacket.append(new Uint8Array([3,4])), 'finished audio cannot accept later capture samples');
  const resumedPackets: number[] = [];
  const resumable = new LiveAudioQueue(2, async chunk => { resumedPackets.push(chunk[0]); }, () => { throw new Error('pause must not become a terminal capture failure'); });
  const recorder = new TerminalPcmDelivery(chunk => resumable.append(chunk));
  recorder.deliver(new Uint8Array([1, 1])); resumable.pause();
  check(recorder.deliver(new Uint8Array([2, 2])) === 'accepted', 'in-flight worklet samples during pause do not terminate the recorder');
  resumable.resume(); recorder.deliver(new Uint8Array([3, 3])); await Promise.resolve(); await Promise.resolve();
  check(resumedPackets.join(',') === '1,3', 'resume discards paused samples and continues ordered capture');
  const snapshot: LiveSnapshot = { id:'s',mode:'incremental',model:'qwen-vl',phase:'listening',sampleRate:16000,startedAt:'',sequence:3,entries:[],error:null,metrics:{framesReceived:0,framesSubmitted:0,framesReplaced:0,audioMs:0,lastResponseMs:null,omittedEntries:0} };
  check(applyLiveEvent(snapshot,{sessionId:'old',sequence:10,type:'state',phase:'error',error:'old'}) === snapshot,'late events from another session do not replace the current session');
  check(applyLiveEvent(snapshot,{sessionId:'s',sequence:2,type:'state',phase:'error',error:'old'}) === snapshot,'out-of-order events are ignored');
  let updated = snapshot;
  for(let i=0;i<170;i++) updated=applyLiveEvent(updated,{sessionId:'s',sequence:4+i,type:'entry',entry:{id:String(i),text:'event',role:'assistant',atMs:i,complete:false}});
  check(updated.entries.length === 160 && updated.entries[0].id === '10','long sessions retain a bounded reading view');
  console.log('ok - Live backpressure, cancellation, session identity, and bounded records');
}
void run().catch(error => { console.error(error); throw error; });
