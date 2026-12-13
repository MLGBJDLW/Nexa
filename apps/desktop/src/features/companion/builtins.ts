import type { NormalizedCompanionAnimation, NormalizedCompanionPack } from '../../lib/api';
import miso from './miso.png';
import pico from './pico.png';

// Both pixel-art sheets use the same rows. The last 16 cells are stationary
// gaze directions, clockwise from north, matching resolveLookDirection.
const frame = { width: 64, height: 64, columns: 8, rows: 19 };

function track(row: number, fps: number, looping = true): NormalizedCompanionAnimation {
  return {
    frames: Array.from({ length: frame.columns }, (_, column) => row * frame.columns + column),
    fps, looping, fallback: null,
  };
}

function animations() {
  const happy = track(4, 8, false);
  const working = track(5, 10);
  const failed = track(7, 6, false);
  const waiting = track(8, 5);
  const searching = track(10, 7);
  const reading = track(11, 6);
  const jumping = track(12, 10, false);
  const looks: Record<string, NormalizedCompanionAnimation> = {};
  for (let direction = 0; direction < 16; direction++) {
    looks[`look${direction}`] = {
      frames: [17 * frame.columns + direction], fps: 1, looping: false, fallback: null,
    };
  }
  return {
    idle: track(0, 5),
    moveRight: track(1, 10),
    moveLeft: track(2, 10),
    waving: track(3, 8, false),
    happy, beingPetted: happy, succeeded: happy,
    working, coding: working, runningTool: working,
    sleeping: track(6, 4),
    failed, cancelled: failed,
    waiting, waitingForApproval: waiting, waitingForUser: waiting,
    thinking: track(9, 5),
    searching, browsing: searching,
    readingFiles: reading, reviewing: reading,
    jumping, clicked: jumping,
    hovering: track(13, 6),
    draggingRight: track(14, 8),
    draggingLeft: track(15, 8),
    dropped: track(16, 10, false),
    ...looks,
  };
}

function pet(displayName: string, spritesheetPath: string, contentHash: string): NormalizedCompanionPack {
  return {
    id: `builtin:${displayName.toLowerCase()}`,
    displayName,
    description: null,
    dialect: 'nexa_v2',
    compatibility: 'native',
    spritesheetPath,
    contentHash,
    frame,
    animations: animations(),
    experimentalFeatures: [],
    managed: false,
  };
}

export const builtinPets: NormalizedCompanionPack[] = [
  pet('Miso', miso, '4cf9905e36fe0b7d761ab75af91f59b363ea4016dc234c899369b44c555bcff0'),
  pet('Pico', pico, '3ac8432e599d440f1dea55ab44201fe76a3debf30257ffb0ace42309a5492c9f'),
];
