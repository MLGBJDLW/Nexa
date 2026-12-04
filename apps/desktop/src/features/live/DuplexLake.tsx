import { useEffect, useRef } from 'react';
import './duplexLake.css';

export function DuplexLake({ microphone, output }: { microphone: AnalyserNode | null; output: AnalyserNode | null }) {
  const water = useRef<HTMLDivElement>(null);
  const meters = useRef({ microphone, output });
  meters.current = { microphone, output };
  useEffect(() => {
    const surface = water.current!;
    const reduced = matchMedia('(prefers-reduced-motion: reduce)');
    const samples = new Uint8Array(256);
    const level = (meter: AnalyserNode | null) => {
      if (!meter) return 0;
      meter.getByteTimeDomainData(samples);
      let sum = 0;
      for (const sample of samples) sum += ((sample - 128) / 128) ** 2;
      return Math.min(1, Math.sqrt(sum / samples.length) * 4);
    };
    const rings = [...surface.querySelectorAll<HTMLElement>('.duplex-ring')];
    let frame = 0, lastSample = 0, nextRipple = 0, index = 0;
    const draw = (now: number) => {
      if (document.hidden || reduced.matches) return;
      if (now - lastSample >= 80) {
        lastSample = now;
        const energy = Math.max(level(meters.current.microphone), level(meters.current.output));
        if (now >= nextRipple || (energy > 0.22 && now + energy * 950 >= nextRipple)) {
          const ring = rings[index % rings.length];
          const amplitude = index++ === 0 ? 1 : energy;
          const radius = 0.8 + amplitude * 0.7;
          ring.getAnimations().forEach(animation => animation.cancel());
          ring.animate([
            { transform:'scale(.035)', opacity:0 },
            { transform:'scale(.16)', opacity:0.33 + amplitude * 0.6, offset:0.12 },
            { transform:'scale(' + radius + ')', opacity:0 },
          ], { duration:3100, easing:'cubic-bezier(.18,.5,.45,1)' });
          nextRipple = now + 1600 - energy * 540;
        }
      }
      frame = requestAnimationFrame(draw);
    };
    const refresh = () => {
      cancelAnimationFrame(frame);
      rings.forEach(ring => ring.getAnimations().forEach(animation => animation.cancel()));
      nextRipple = performance.now() + (index ? 0 : 630);
      if (!document.hidden && !reduced.matches) frame = requestAnimationFrame(draw);
    };
    reduced.addEventListener('change', refresh); document.addEventListener('visibilitychange', refresh);
    refresh();
    return () => {
      cancelAnimationFrame(frame); reduced.removeEventListener('change', refresh);
      document.removeEventListener('visibilitychange', refresh);
    };
  }, []);
  return <div ref={water} className="duplex-water" aria-hidden="true">
    <div className="duplex-rings">{Array.from({length:7}, (_, i) => <i key={i} className="duplex-ring"/>)}</div>
    <div className="duplex-drop-path"><i className="duplex-drop"/></div>
  </div>;
}
