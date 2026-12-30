import { CircleDashed, Eye, Globe2, Keyboard, MousePointer2, MousePointerClick, Move, MoveVertical, PanelTop, Smartphone } from 'lucide-react';
import { interactionOperation } from '../../lib/streaming/interactionPresentation';
import type { ToolCallEvent } from '../../lib/streaming/protocol';
import { desktopDrawing } from './operationSource';

const icons = {
  move:MousePointer2, click:MousePointerClick, drag:Move, scroll:MoveVertical, keyboard:Keyboard,
  window:PanelTop, highlight:CircleDashed, observe:Eye, browser:Globe2, phone:Smartphone,
};
export type Gesture = keyof typeof icons;

function gesture(action: string): Gesture | null {
  switch (action) {
    case 'highlight': return 'highlight';
    case 'hover': case 'move': case 'move_mouse': return 'move';
    case 'click': case 'double_click': case 'tap': case 'invoke': case 'set_checked': case 'select': return 'click';
    case 'type': case 'type_text': case 'set_text': case 'set_value': case 'press': case 'key': return 'keyboard';
    case 'drag': return 'drag';
    case 'scroll': case 'scroll_forward': case 'scroll_backward': return 'scroll';
    case 'observe': case 'screenshot': case 'wait_for': case 'capture_window': case 'wait_for_change': return 'observe';
    case 'open_app': case 'home': case 'recents': case 'back': return 'phone';
    case 'open_tab': case 'activate_tab': case 'navigate': case 'go_back': case 'go_forward': return 'browser';
    case 'focus_window': case 'expand': case 'collapse': return 'window';
    default: return null;
  }
}

/** Project the last consecutive admitted gestures only. Neither input text
 * nor the target's title, URL or coordinates travel to the floating window. */
export function recentGestures(calls: readonly ToolCallEvent[]): Gesture[] {
  const trail: Gesture[] = [];
  for (let i=calls.length-1; i>=0 && trail.length<3; i--) {
    const call = calls[i];
    if (call.status !== 'running' && call.status !== 'done') break;
    const op = interactionOperation(call.toolName, call.arguments);
    const icon = op ? gesture(op.action) : desktopDrawing(call) ? 'highlight' : null;
    if (!icon) break;
    trail.unshift(icon);
  }
  return trail;
}

export function GestureTrail({path}: {path?: Gesture[]}) {
  if (!path?.length) return null;
  return <span className="flex items-center gap-1 text-accent" aria-hidden data-testid="computer-use-path">
    {path.slice(-3).map((key,index,path) => {
      const Icon = icons[key];
      return Icon && <span key={index} className={`flex items-center gap-1 ${index < path.length-1 ? 'opacity-55' : ''}`}>
        {index > 0 && <span className="w-2 border-t border-dashed"/>}<Icon size={13}/>
      </span>;
    })}
  </span>;
}
