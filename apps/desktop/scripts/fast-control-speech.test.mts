import { test } from 'node:test';
import assert from 'node:assert/strict';
import { captureMeter } from '../src/features/computerUse/voiceMeter.ts';
import { isControlNoise, isControlStop, isPanelNoise, isPanelStop } from '../src/features/computerUse/controlSpeech.ts';

// PCM generated in memory only. Exercise both negotiated microphone rates.
function pcm(rate:number, ms:number, sample:(t:number)=>number = () => 0) {
  const data = new Int16Array(rate * ms / 1000);
  for (let i=0; i<data.length; i++) data[i] = sample(i/rate);
  return new Uint8Array(data.buffer);
}
const tau = 2 * Math.PI;
const voiced = (t:number) => {
  const phase = tau * (176*t + .35*Math.sin(2*tau*t));
  return 1700 * (Math.sin(phase) + .57*Math.sin(2*phase) + .65*Math.sin(4*phase) + .2*Math.sin(9*phase));
};
const motor = (hz:number, amplitude:number) => (t:number) => {
  const p = tau*hz*t;
  return amplitude * (Math.sin(p) + .53*Math.sin(2*p) + .54*Math.sin(3*p) + .23*Math.sin(4*p));
};

for (const rate of [16_000, 24_000]) {
  test('motor harmonics cannot open or hold dictation across a soft word or short stop at '+rate, () => {
    for (const hz of [110,125,165,180,200,220,330,400,425]) for (const amplitude of [180,600,1000,1200,1600,4500]) {
      const hum = motor(hz,amplitude);
      for (const short of [false,true]) {
        const edges:string[] = [];
        const detector = captureMeter(()=>{}, edge => edges.push(edge), ()=>short);
        const label = rate + ' Hz, motor ' + hz + ', amplitude=' + amplitude + ', short=' + short;
        detector.pcm(pcm(rate,1325,hum),rate);
        detector.pcm(pcm(rate,125),rate);
        assert.deepEqual(edges,[],label);
        detector.pcm(short ? pcm(rate,40,voiced) : pcm(rate,90,t=>voiced(t)/7),rate);
        assert.deepEqual(edges,['speech'],label);
        // A still-running motor must let the recognizer finalize. Keep
        // delivering it after release to check that it cannot reopen.
        detector.pcm(pcm(rate,short ? 240 : 540,hum),rate);
        assert.equal(edges.at(-1),'pause',label);
        const after = edges.length;
        detector.pcm(pcm(rate,1000,hum),rate);
        assert.equal(edges.length,after,label);
      }
    }
  });
  test('ordinary words separated by a short hesitation stay together and a long pause ends once at '+rate, () => {
    const edges:string[] = [];
    const detector = captureMeter(()=>{}, edge=>edges.push(edge));
    detector.pcm(pcm(rate,90,voiced),rate);
    detector.pcm(pcm(rate,340,motor(165,600)),rate);
    detector.pcm(pcm(rate,100,t=>voiced(t)/7),rate);
    assert.equal(edges.filter(edge=>edge==='speech').length >= 2,true);
    assert.ok(!edges.includes('pause'));
    detector.pcm(pcm(rate,650,motor(165,600)),rate);
    detector.pcm(pcm(rate,350),rate);
    assert.equal(edges.filter(edge=>edge==='pause').length,1);
    detector.pcm(pcm(rate,40,voiced),rate);
    assert.equal(edges.at(-1),'speech');
  });
  test('ambient sounds and transients never advance dictation at ' + rate, () => {
    let seed = 13, low = 0;
    const random = () => ((seed=(Math.imul(seed,1664525)+1013904223)>>>0)/0x80000000 - 1);
    const samples:Record<string,(t:number)=>number> = {
      silence: () => 0,
      dc: () => 3600,
      fan: () => 900 * random(),
      rumble: () => low = .985*low + random()*800,
      keys: t => (t%0.085 < .002 ? 17000 : 0) + random()*1100,
      bell: t => 6600*Math.sin(tau*523.25*t),
      chime: t => 5600*Math.exp(-6*t)*(Math.sin(tau*329*t)+Math.sin(tau*659*t)),
      clinks: t => 12000*Math.exp(-21*(t%.16))*(Math.sin(tau*1197*t)+.65*Math.sin(tau*2309*t)),
    };
    for (const [kind,sample] of Object.entries(samples)) {
      const edges:string[] = [];
      const detector = captureMeter(()=>{}, edge => edges.push(edge));
      detector.pcm(pcm(rate,1200,sample),rate);
      detector.pcm(pcm(rate,520),rate);
      assert.deepEqual(edges,[],kind);
    }
  });
  test('brief speech survives split packets and only a stop candidate shortens the quiet interval at '+rate, () => {
    for (const short of [false,true]) {
      const edges:string[] = [];
      const detector = captureMeter(()=>{}, edge=>edges.push(edge), ()=>short);
      const first=pcm(rate,40,voiced);
      detector.pcm(first.subarray(0,262),rate);
      detector.pcm(first.subarray(262),rate);
      assert.deepEqual(edges,['speech']);
      const quiet = short ? 200 : 500;
      detector.pcm(pcm(rate,quiet-10),rate);
      assert.deepEqual(edges,['speech']);
      detector.pcm(pcm(rate,10),rate);
      detector.pcm(pcm(rate,650),rate);
      assert.deepEqual(edges,['speech','pause']);
      detector.pcm(pcm(rate,90,t=>voiced(t)+950*Math.sin(tau*1318*t)),rate);
      assert.deepEqual(edges,['speech','pause','speech']);
    }
  });
}

test('only whole sound captions and exact stop instructions affect hands-free commands', () => {
  for (const phrase of ['[keyboard typing]','(fan noise)','【键盘声】','[noise]','[clicking]','咳嗽声','嗯嗯']) {
    assert.equal(isPanelNoise(phrase),true,phrase);
    assert.equal(isPanelStop(phrase),false,phrase);
  }
  for (const phrase of ['打开键盘声音设置','turn off fan noise','click the microphone','[noise] 先看第二页']) {
    assert.equal(isPanelNoise(phrase),false,phrase);
  }
  for (const phrase of ['停','先别点','停止一下','Stop.','please stop']) {
    assert.equal(isPanelStop(phrase,true),false,phrase);
    assert.equal(isPanelStop(phrase),true,phrase);
  }
  for (const phrase of ['Nexa，停止！','小助手，停一下','Hey Nexa, stop now!']) {
    assert.equal(isPanelStop(phrase,true),true,phrase);
  }
  for (const phrase of ['你先别点击，改看右边','不要停','Stop when ready','Nexa, stop after the next step']) {
    assert.equal(isPanelStop(phrase),false,phrase);
  }
});

test('explicit sound captions preserve the panel stop and interim address rules', () => {
  for (const phrase of ['[noise] Stop!', '[noise] [noise] Stop!', '（敲键盘声）停', '［background noise］，请先停止', '<风扇声> stop now']) {
    assert.equal(isPanelStop(phrase), true, phrase);
    assert.equal(isPanelStop(phrase, true), false, phrase);
  }
  for (const phrase of ['【键盘声】Nexa，停止', '[noise] Hey Nexa, Stop!', '（咳嗽声）小助手，停一下']) {
    assert.equal(isPanelStop(phrase), true, phrase);
    assert.equal(isPanelStop(phrase, true), true, phrase);
  }
  for (const phrase of [
    '[noise] 不要停', '[noise] Nexa，先不要停', '[noise] Stop when ready',
    '输入 [noise] Stop!', '[noise] 请写下停止', '我说的是【键盘声】Nexa，停止',
    '[unknown] Stop!', '[inaudible] stop', '[noise] [unknown] Stop!', '[(noise)] stop',
    '[noise）Stop!', '【键盘声】', 'noise stop',
  ]) {
    assert.equal(isPanelStop(phrase), false, phrase);
    assert.equal(isPanelStop(phrase, true), false, phrase);
  }
});

test('known sound captions cannot hide a pause, takeover or multilingual command', () => {
  for (const phrase of ['[noise] [keyboard typing]', '【風扇聲】（咳嗽声）', '*chime* 【键盘声】[music]']) {
    assert.equal(isControlNoise(phrase),true,phrase);
    assert.equal(isPanelNoise(phrase),true,phrase);
  }
  for (const phrase of ['[noise] [keyboard typing] 不对，改成周五', '[noise] click Notes', '输入 [noise] Stop!',
    '暂停音乐', 'Pause the video', 'Para abrir el documento', '資料を開く', 'Öffne die Datei',
    '다음 페이지를 열어', '[noise] [unknown]', '[noise][typing', '[noise）', '[(noise)]']) {
    assert.equal(isControlNoise(phrase),false,phrase);
    assert.equal(isPanelNoise(phrase),false,phrase);
    assert.equal(isControlStop(phrase),false,phrase);
  }
  for (const stop of ['暂停', '暫停', 'pause', '我自己來', '让我接管', 'let me take over', 'ストップ',
    '멈춰', 'стоп', 'arrête', 'para', 'pare', 'stopp']) {
    const words = '[noise] (typing) '+stop+' [chime]';
    assert.equal(isControlStop(words),true,words);
    assert.equal(isPanelStop(words),true,words);
    assert.equal(isControlStop(words,true),false,words);
    assert.equal(isControlStop(words,false,false),false,words);
    assert.equal(isPanelNoise(words),false,words);
  }
  assert.ok(isControlStop('[typing] [noise] Nexa, stop!',true));
  assert.ok(isControlStop('[noise] Nexa, [typing] stop [chime]',true));
  assert.equal(isControlStop(''),false);
  assert.equal(isControlNoise(''),true);
});
