import { useEffect, useRef } from 'react';
import { createLakeSurface } from './lakeSurface';
import { lakeThemeReader } from './lakePalette';
import './duplexLake.css';

export function DuplexLake({ microphone, output }: { microphone: AnalyserNode | null; output: AnalyserNode | null }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const meters = useRef({ microphone, output });
  meters.current = { microphone, output };
  useEffect(() => {
    const canvasNode = canvas.current!;
    const readTheme = lakeThemeReader(canvasNode);
    let theme = readTheme();
    const surface = createLakeSurface(canvasNode, theme);
    if (!surface) return;
    const reduced = matchMedia('(prefers-reduced-motion: reduce)');
    const samples = new Uint8Array(256);
    const level = (meter: AnalyserNode | null) => {
      if (!meter) return 0;
      meter.getByteTimeDomainData(samples);
      let sum = 0;
      for (const sample of samples) sum += ((sample - 128) / 128) ** 2;
      return Math.min(1, Math.max(0, Math.sqrt(sum / samples.length) - .008) * 5);
    };
    let frame = 0, last: number | null = null, elapsed = 0, interval = 1000 / 30;
    const animate = (now: number) => {
      if (last === null || now - last >= interval - 1) {
        const delta = last === null ? 0 : Math.min(.15, (now - last) / 1000);
        elapsed += delta;
        const mic = level(meters.current.microphone), playback = level(meters.current.output);
        surface.draw(elapsed, mic, playback, false);
        interval = elapsed < 2 || Math.max(mic, playback) > .07 ? 1000 / 30 : 1000 / 20;
        last = now;
      }
      frame = requestAnimationFrame(animate);
    };
    const refresh = () => {
      cancelAnimationFrame(frame);
      last = null;
      if (document.hidden) return;
      if (reduced.matches) {
        elapsed = Math.max(elapsed, 1.34);
        surface.draw(elapsed, 0, 0, true);
      } else frame = requestAnimationFrame(animate);
    };
    const resize = () => {
      const { width, height } = canvasNode.getBoundingClientRect();
      surface.resize(width, height);
      refresh();
    };
    const observer = new ResizeObserver(resize);
    observer.observe(canvasNode);
    const syncTheme = () => {
      const next = readTheme();
      if (theme === next) return;
      theme = next;
      surface.setTheme(next, reduced.matches || document.hidden);
      if (reduced.matches) refresh();
    };
    const appearance = new MutationObserver(syncTheme);
    const attributes = {attributes:true, attributeFilter:['class','style','data-theme-mode','data-themed','data-custom-theme']};
    appearance.observe(document.documentElement, attributes);
    const phone = canvasNode.closest('.mobile-app');
    if (phone) appearance.observe(phone, attributes);
    const scheme = matchMedia('(prefers-color-scheme: dark)');
    scheme.addEventListener('change', syncTheme);
    reduced.addEventListener('change', refresh);
    document.addEventListener('visibilitychange', refresh);
    resize();
    return () => {
      cancelAnimationFrame(frame); observer.disconnect(); appearance.disconnect();
      scheme.removeEventListener('change', syncTheme);
      reduced.removeEventListener('change', refresh);
      document.removeEventListener('visibilitychange', refresh);
      canvasNode.width = canvasNode.height = 1;
    };
  }, []);
  return <div className="duplex-water" aria-hidden="true"><canvas ref={canvas}/></div>;
}
