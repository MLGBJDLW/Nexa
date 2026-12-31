import { useEffect, useRef } from 'react';
import { getReducedMotionPreference, subscribeReducedMotion } from '../../lib/motionPreference';
import { createLakeSurface } from './lakeSurface';
import { lakeThemeReader } from './lakePalette';
import type { LakeScene } from './lakeScenery';
import './duplexLake.css';

export function DuplexLake({ microphone, output, scene }: { microphone: AnalyserNode | null; output: AnalyserNode | null; scene: LakeScene }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const initialScene = useRef(scene);
  const switchScene = useRef<((scene: LakeScene) => void) | null>(null);
  const meters = useRef({ microphone, output });
  meters.current = { microphone, output };
  useEffect(() => {
    const canvasNode = canvas.current!;
    const readTheme = lakeThemeReader(canvasNode);
    let theme = readTheme();
    let reduced = getReducedMotionPreference();
    const surface = createLakeSurface(canvasNode, theme, initialScene.current, (): void => {
      if (reduced && !document.hidden) refresh();
    });
    if (!surface) return;
    const taps: { x:number; y:number }[] = [];
    const pointers = new Map<number, { fromX:number; fromY:number; x:number; y:number }>();
    const track = (event: PointerEvent) => {
      if (reduced || document.hidden) return;
      const x = event.offsetX, y = event.offsetY;
      const point = pointers.get(event.pointerId);
      if (point) { point.x = x; point.y = y; }
      else pointers.set(event.pointerId, { fromX:x, fromY:y, x, y });
    };
    const tap = (event: PointerEvent) => {
      if (event.button !== 0 || reduced || document.hidden) return;
      pointers.delete(event.pointerId);
      track(event);
      if (taps.length < 4) taps.push({ x:event.offsetX, y:event.offsetY });
    };
    const release = (event: PointerEvent) => { pointers.delete(event.pointerId); };
    canvasNode.addEventListener('pointerdown', tap);
    canvasNode.addEventListener('pointermove', track);
    canvasNode.addEventListener('pointerleave', release);
    canvasNode.addEventListener('pointerup', release);
    canvasNode.addEventListener('pointercancel', release);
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
        let interacting = taps.length > 0;
        for (const {x,y} of taps) surface.touch(elapsed, x, y);
        taps.length = 0;
        for (const point of pointers.values()) {
          if (surface.drag(elapsed, point.fromX, point.fromY, point.x, point.y)) {
            point.fromX = point.x; point.fromY = point.y;
            interacting = true;
          }
        }
        surface.draw(elapsed, mic, playback, false);
        interval = interacting || elapsed < 2 || Math.max(mic, playback) > .07 ? 1000 / 30 : 1000 / 20;
        last = now;
      }
      frame = requestAnimationFrame(animate);
    };
    const refresh = () => {
      cancelAnimationFrame(frame);
      pointers.clear(); taps.length = 0;
      last = null;
      if (document.hidden) return;
      if (reduced) {
        elapsed = Math.max(elapsed, 1.34);
        surface.draw(elapsed, 0, 0, true);
      } else frame = requestAnimationFrame(animate);
    };
    const resize = () => {
      const { width, height } = canvasNode.getBoundingClientRect();
      surface.resize(width, height);
      refresh();
    };
    switchScene.current = next => {
      surface.setScene(next, reduced || document.hidden);
      if (reduced) refresh();
    };
    const observer = new ResizeObserver(resize);
    observer.observe(canvasNode);
    const syncTheme = () => {
      const next = readTheme();
      if (theme === next) return;
      theme = next;
      surface.setTheme(next, reduced || document.hidden);
      if (reduced) refresh();
    };
    const appearance = new MutationObserver(syncTheme);
    const attributes = {attributes:true, attributeFilter:['class','style','data-theme-mode','data-themed','data-custom-theme']};
    appearance.observe(document.documentElement, attributes);
    const phone = canvasNode.closest('.mobile-app');
    if (phone) appearance.observe(phone, attributes);
    const scheme = matchMedia('(prefers-color-scheme: dark)');
    scheme.addEventListener('change', syncTheme);
    const unsubscribe = subscribeReducedMotion(() => {
      reduced = getReducedMotionPreference();
      refresh();
    });
    document.addEventListener('visibilitychange', refresh);
    resize();
    return () => {
      switchScene.current = null;
      surface.dispose();
      cancelAnimationFrame(frame); observer.disconnect(); appearance.disconnect();
      canvasNode.removeEventListener('pointerdown', tap);
      canvasNode.removeEventListener('pointermove', track);
      canvasNode.removeEventListener('pointerleave', release);
      canvasNode.removeEventListener('pointerup', release);
      canvasNode.removeEventListener('pointercancel', release);
      scheme.removeEventListener('change', syncTheme);
      unsubscribe();
      document.removeEventListener('visibilitychange', refresh);
      canvasNode.width = canvasNode.height = 1;
    };
  }, []);
  useEffect(() => { switchScene.current?.(scene); }, [scene]);
  return <div className="duplex-water" aria-hidden="true"><canvas ref={canvas}/></div>;
}
