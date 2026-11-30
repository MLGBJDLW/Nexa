import { useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';

export function useOverlayPalette() {
  useEffect(() => {
    const root = document.documentElement;
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 1;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;
    let previous = '';
    let frame = 0;
    const sync = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const styles = getComputedStyle(root);
        const color = (token: string) => {
          const value = styles.getPropertyValue(token).trim();
          if (!CSS.supports('color', value)) return '';
          ctx.fillStyle = value;
          ctx.fillRect(0, 0, 1, 1);
          return '#' + Array.from(ctx.getImageData(0, 0, 1, 1).data.slice(0, 3), n => n.toString(16).padStart(2, '0')).join('');
        };
        const input = { surface: color('--color-surface-1'), text: color('--color-text-primary'), border: color('--color-border'), accent: color('--color-accent') };
        const serialized = JSON.stringify(input);
        if (previous === serialized) return;
        previous = serialized;
        void invoke('mobile_local', { action: 'overlayTheme', input }).catch(() => { if (previous === serialized) previous = ''; });
      });
    };
    const observer = new MutationObserver(sync);
    observer.observe(root, { attributes: true, attributeFilter: ['class', 'style', 'data-theme'] });
    const system = matchMedia('(prefers-color-scheme: dark)');
    system.addEventListener('change', sync);
    sync();
    return () => { cancelAnimationFrame(frame); observer.disconnect(); system.removeEventListener('change', sync); };
  }, []);
}
