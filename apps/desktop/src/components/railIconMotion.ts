import type { FocusEvent, PointerEvent, SyntheticEvent } from 'react';
import { getReducedMotionPreference } from '../lib/motionPreference';

// Individual transform properties compose with the rail's hover/press transform.
// Leave the link, its drag handle, and any status badge stationary.
const gestures = {
  logo: { scale: [1, 0.92, 1.12, 1], rotate: ['0deg', '-7deg', '0deg'] },
  command: { rotate: ['0deg', '96deg', '90deg'] },
  search: { translate: ['0px', '-1.5px -1px', '1.5px -1px', '0px'] },
  sources: { rotate: ['0deg', '-9deg', '3deg', '0deg'], translate: ['0px', '0 -2px', '0px'] },
  knowledge: { scale: [1, 1.12, 0.98, 1.06, 1] },
  live: { scale: [1, 0.88, 1.14, 1], opacity: [1, 0.65, 1] },
  chat: {
    translate: ['0px', '-1.5px', '1.5px', '-1px', '1px', '0px'],
    rotate: ['0deg', '-9deg', '9deg', '-5deg', '5deg', '0deg'],
  },
  tasks: { translate: ['0px', '0 -2.5px', '0 1px', '0px'] },
  workflows: { translate: ['0px', '-1px -1px', '1px 1px', '0px'] },
  bell: { rotate: ['0deg', '-16deg', '13deg', '-8deg', '4deg', '0deg'] },
  pointer: { translate: ['0px', '-2px -2px', '0px'], scale: [1, 0.9, 1] },
  vibrate: { translate: ['0px', '-1px', '1px', '-1px', '1px', '0px'] },
  settings: { rotate: ['0deg', '66deg', '60deg'] },
  refresh: { rotate: ['0deg', '180deg'] },
  download: { translate: ['0px', '0 2.5px', '0 -1px', '0px'] },
} satisfies Record<string, PropertyIndexedKeyframes>;

export type RailGesture = keyof typeof gestures;

export function railIconMotion(gesture: RailGesture) {
  function play({ currentTarget }: SyntheticEvent<HTMLElement>) {
    // The animated pet and update progress have their own motion inside a span.
    const icon = currentTarget.querySelector<SVGSVGElement>(':scope > svg');
    if (!icon?.animate || getReducedMotionPreference()) return;
    const scale = Number(getComputedStyle(icon).getPropertyValue('--theme-duration-scale') || 1);
    if (!scale) return;

    // Restart only this interaction, including on a second click during hover.
    for (const animation of icon.getAnimations({ subtree: true })) {
      if (animation.id === 'rail-gesture') animation.cancel();
    }
    const timing = { id: 'rail-gesture', duration: 360 * scale };
    icon.animate({ ...gestures[gesture], easing: 'ease-in-out' }, timing);
    if (gesture === 'workflows') {
      icon.querySelectorAll('rect').forEach((node, index) => {
        node.animate({ fill: ['transparent', 'currentColor', 'transparent'] }, {
          ...timing, duration: 210 * scale, delay: index * 120 * scale,
        });
      });
    }
  }

  return {
    onPointerEnter(event: PointerEvent<HTMLElement>) {
      if (event.pointerType !== 'touch' && !event.buttons) play(event);
    },
    onFocus(event: FocusEvent<HTMLElement>) {
      if (event.currentTarget.matches(':focus-visible')) play(event);
    },
    onClickCapture: play,
  };
}
