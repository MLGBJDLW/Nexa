import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { NexaSelect } from '../ui/overlay';
import { listen } from '@tauri-apps/api/event';
import type { Terminal as XTerm, FontWeight } from '@xterm/xterm';
import type { FitAddon } from '@xterm/addon-fit';
import {
  ChevronDown,
  Copy,
  Link2,
  Loader2,
  Maximize2,
  MessageSquareText,
  Minimize2,
  PanelBottomOpen,
  Plus,
  Power,
  RotateCcw,
  TerminalSquare,
  X,
} from 'lucide-react';
import { toast } from 'sonner';
import * as api from '../../lib/api';
import type { TerminalEvent, TerminalSessionInfo, TerminalShell } from '../../lib/api';
import { useTheme } from '../../lib/ThemeProvider';
import { useTranslation } from '../../i18n';
import { Button } from '../ui/Button';

type TerminalStatus = 'idle' | 'starting' | 'running' | 'exited' | 'error';

const TERMINAL_EVENT = 'terminal:event';
export const TERMINAL_TOGGLE_EVENT = 'nexa:terminal-toggle';
export const TERMINAL_OPEN_EVENT = 'nexa:terminal-open';
const MAX_BUFFER_CHARS = 180_000;

const FALLBACK_TERMINAL_THEME = {
  background: '#0a0a0f',
  foreground: '#f0f0f5',
  cursor: '#2dd4bf',
  selectionBackground: '#14B8A620',
  black: '#12121a',
  red: '#ef4444',
  green: '#22c55e',
  yellow: '#f59e0b',
  blue: '#3b82f6',
  magenta: '#bc3fbc',
  cyan: '#11a8cd',
  white: '#f0f0f5',
  brightBlack: '#606070',
  brightRed: '#f87171',
  brightGreen: '#22c55e',
  brightYellow: '#f59e0b',
  brightBlue: '#3b82f6',
  brightMagenta: '#d670d6',
  brightCyan: '#29b8db',
  brightWhite: '#ffffff',
};

function cssColorVar(styles: CSSStyleDeclaration, name: string, fallback: string): string {
  const value = styles.getPropertyValue(name).trim();
  return value || fallback;
}

function readTerminalTheme() {
  if (typeof window === 'undefined') {
    return FALLBACK_TERMINAL_THEME;
  }
  const styles = window.getComputedStyle(document.documentElement);
  const surface0 = cssColorVar(styles, '--color-surface-0', FALLBACK_TERMINAL_THEME.background);
  const textPrimary = cssColorVar(styles, '--color-text-primary', FALLBACK_TERMINAL_THEME.foreground);
  const accentHover = cssColorVar(styles, '--color-accent-hover', FALLBACK_TERMINAL_THEME.cyan);
  const accentSubtle = cssColorVar(styles, '--color-accent-subtle', FALLBACK_TERMINAL_THEME.selectionBackground);

  return {
    ...FALLBACK_TERMINAL_THEME,
    background: surface0,
    foreground: textPrimary,
    cursor: accentHover,
    selectionBackground: accentSubtle,
  };
}

const TERMINAL_FONT_FALLBACK = '"CaskaydiaMono Nerd Font", "Cascadia Mono", "JetBrainsMono Nerd Font", "JetBrains Mono", "Symbols Nerd Font Mono", Consolas, monospace';

function readTerminalFont() {
  const styles = getComputedStyle(document.documentElement);
  return styles.getPropertyValue('--user-font-mono').trim()
    || styles.getPropertyValue('--theme-font-mono').trim()
    || TERMINAL_FONT_FALLBACK;
}

function clampOutputBuffer(value: string): string {
  if (value.length <= MAX_BUFFER_CHARS) return value;
  let start = value.length - MAX_BUFFER_CHARS;
  const first = value.charCodeAt(start);
  if (first >= 0xdc00 && first <= 0xdfff) start++;
  return value.slice(start);
}

function unseenTerminalData(data: string, start?: number | null, end?: number | null, seen?: number | null): string {
  if (seen == null || end == null || (start != null && start >= seen)) return data;
  if (end <= seen) return '';
  // Native cursors count decoded UTF-8 bytes. Only an overlapping snapshot
  // and event need slicing; ordinary live batches pass through unchanged.
  const bytes = new TextEncoder().encode(data);
  return new TextDecoder('utf-8', { ignoreBOM: true }).decode(bytes.subarray(Math.max(0, bytes.length - (end - seen))));
}

interface PendingTerminalSnapshot {
  sessionId: string;
  output: string;
  end?: number;
  terminal?: TerminalEvent;
  detached?: boolean;
}

function terminalOwner(session: TerminalSessionInfo) {
  return session.workspaceOwner ?? session.conversationId ?? undefined;
}

async function writeClipboardText(value: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(value);
    return;
  }
  const fallback = document.createElement('textarea');
  fallback.value = value;
  fallback.style.position = 'fixed';
  fallback.style.opacity = '0';
  document.body.appendChild(fallback);
  fallback.select();
  const copied = document.execCommand('copy');
  fallback.remove();
  if (!copied) {
    throw new Error('Clipboard is unavailable');
  }
}

function terminalStatusLabel(status: TerminalStatus): string {
  switch (status) {
    case 'starting':
      return 'Starting';
    case 'running':
      return 'Running';
    case 'exited':
      return 'Exited';
    case 'error':
      return 'Error';
    default:
      return 'Ready';
  }
}

function terminalStatusClass(status: TerminalStatus): string {
  switch (status) {
    case 'running':
      return 'bg-success';
    case 'starting':
      return 'bg-accent';
    case 'error':
      return 'bg-danger';
    case 'exited':
      return 'bg-warning';
    default:
      return 'bg-text-tertiary';
  }
}

export interface TerminalAgentSelection {
  text: string;
  outputTail: string;
  session: TerminalSessionInfo;
}

interface TerminalDockProps {
  conversationId?: string;
  agentLabel?: string;
  onSendSelectionToAgent?: (selection: TerminalAgentSelection) => void;
  onRenderedChange?: (rendered: boolean) => void;
  /** Attach a host-owned login process using the same terminal renderer. */
  attachedSession?: TerminalSessionInfo;
}

export function TerminalDock({
  conversationId,
  agentLabel,
  onSendSelectionToAgent,
  onRenderedChange,
  attachedSession,
}: TerminalDockProps) {
  const { theme } = useTheme();
  const { t } = useTranslation();
  const [emulator, setEmulator] = useState<typeof import('./terminalEmulator')>();
  const [isOpen, setIsOpen] = useState(Boolean(attachedSession));
  const [isTall, setIsTall] = useState(false);
  const [selectedShell, setSelectedShell] = useState<TerminalShell>('default');
  const [shellProfiles, setShellProfiles] = useState<api.ShellProfile[]>([]);
  useEffect(() => {
    if (!isOpen || attachedSession) return;
    let cancelled = false;
    void api.discoverShellEnvironments().then(result => {
      if (!cancelled && Array.isArray(result?.profiles)) setShellProfiles(result.profiles);
    }).catch(() => {});
    return () => { cancelled = true; };
  }, [isOpen, attachedSession]);
  const [session, setSession] = useState<TerminalSessionInfo | null>(null);
  const [availableSessions, setAvailableSessions] = useState<TerminalSessionInfo[]>([]);
  const [isRestoring, setIsRestoring] = useState(false);
  const [status, setStatus] = useState<TerminalStatus>('idle');
  const [error, setError] = useState<string | null>(null);
  const [selection, setSelection] = useState('');
  const hostRef = useRef<HTMLDivElement | null>(null);
  const xtermRef = useRef<XTerm | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const sessionIdRef = useRef<string | null>(null);
  const statusRef = useRef<TerminalStatus>('idle');
  const outputBufferRef = useRef('');
  const outputEndRef = useRef<number | undefined>(undefined);
  const pendingSnapshotRef = useRef<PendingTerminalSnapshot | null>(null);
  // Closing targets the selected PTY even before its snapshot is ready.
  // Input stays disabled until attachSession commits this target.
  const pendingSessionRef = useRef<TerminalSessionInfo | null>(null);
  const listenerReadyRef = useRef<Promise<void> | null>(null);
  const resizeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const startingRef = useRef<{
    isCurrent: () => boolean;
    launch: Promise<TerminalSessionInfo>;
  } | null>(null);
  const restoringRef = useRef<{
    isCurrent: () => boolean;
    listing: Promise<TerminalSessionInfo[]>;
  } | null>(null);
  const requestRef = useRef({ conversationId });
  const renderedRequestRef = useRef<typeof requestRef.current | null>(null);
  const renderedSessionId = useCallback(() => renderedRequestRef.current === requestRef.current
    ? sessionIdRef.current : null, []);
  const replaySession = useCallback((term: XTerm, reset: boolean) => {
    const request = requestRef.current;
    const sessionId = sessionIdRef.current;
    renderedRequestRef.current = null;
    // xterm parses writes asynchronously. A successful native attach does
    // not mean the old PTY's queued bytes have left the renderer yet.
    const ready = () => {
      if (!sessionId || xtermRef.current !== term || requestRef.current !== request
        || sessionIdRef.current !== sessionId) return;
      term.clearSelection();
      setSelection('');
      renderedRequestRef.current = request;
    };
    const output = (reset ? '\x18\x1bc' : '') + outputBufferRef.current;
    if (!output) {
      ready();
      return Promise.resolve();
    }
    return new Promise<void>(resolve => term.write(output, () => {
      ready();
      resolve();
    }));
  }, []);
  useLayoutEffect(() => {
    // Commit ownership before input can reach the new view. An abandoned render
    // must not invalidate the terminal still displayed by React.
    requestRef.current = { conversationId };
    sessionIdRef.current = null;
    return () => {
      // Invalidate native replies on unmount without disposing user PTYs.
      requestRef.current = { ...requestRef.current };
      sessionIdRef.current = null;
      pendingSnapshotRef.current = null;
      pendingSessionRef.current = null;
    };
  }, [conversationId]);
  const beginSessionRequest = useCallback(() => {
    if (requestRef.current.conversationId !== conversationId) return null;
    const request = { conversationId };
    requestRef.current = request;
    pendingSnapshotRef.current = null;
    pendingSessionRef.current = null;
    return () => requestRef.current === request;
  }, [conversationId]);
  const toggleTerminalPanel = useCallback(() => {
    setIsOpen((value) => !value);
  }, []);

  useEffect(() => {
    statusRef.current = status;
  }, [status]);

  const appendTerminalData = useCallback((data: string) => {
    outputBufferRef.current = clampOutputBuffer(outputBufferRef.current + data);
    xtermRef.current?.write(data);
  }, []);

  const appendSystemLine = useCallback((message: string) => {
    appendTerminalData(`\r\n\x1b[2m${message}\x1b[0m\r\n`);
  }, [appendTerminalData]);

  const finishSession = useCallback((event: TerminalEvent) => {
    setSelection('');
    if (event.kind === 'exit') {
      sessionIdRef.current = null;
      appendSystemLine(event.signal ? `process exited by ${event.signal}` : `process exited with code ${event.exitCode ?? 'unknown'}`);
      setSession(null);
      setError(null);
      setAvailableSessions(sessions => sessions.filter(item => item.id !== event.sessionId));
      setStatus('exited');
    } else {
      const message = event.data || 'terminal session failed';
      appendSystemLine(message);
      setError(message);
      setStatus('error');
    }
  }, [appendSystemLine]);

  const attachSession = useCallback(async (
    info: TerminalSessionInfo,
    isCurrent: () => boolean,
    showHeader = false,
  ) => {
    pendingSessionRef.current = info;
    const pending: PendingTerminalSnapshot = { sessionId: info.id, output: '' };
    pendingSnapshotRef.current = pending;
    try {
      await listenerReadyRef.current;
      if (!isCurrent()) return;
      const snapshot = await api.snapshotTerminalSession(info.id, MAX_BUFFER_CHARS).catch(error => {
        // A short-lived session may exit and leave the native registry while the snapshot is in flight.
        if (pending.terminal) return null;
        throw error;
      });
      if (!isCurrent()) return;
      sessionIdRef.current = info.id;
      pendingSessionRef.current = null;
      const header = showHeader ? `\r\n\x1b[2m${info.shell} · ${info.cwd}\x1b[0m\r\n` : '';
      outputBufferRef.current = clampOutputBuffer(header + (snapshot?.output ?? '')
        + unseenTerminalData(pending.output, undefined, pending.end, snapshot?.outputEnd));
      outputEndRef.current = pending.end == null ? snapshot?.outputEnd : Math.max(snapshot?.outputEnd ?? 0, pending.end);
      const current = snapshot?.session ?? info;
      setSession(pending.detached ? { ...current, conversationId: null } : current);
      setSelection('');
      setError(null);
      setStatus('running');
      // xterm.reset() leaves already queued writes and parser state intact.
      // Cancel a partial escape sequence, then reset in order before replay.
      if (xtermRef.current) void replaySession(xtermRef.current, true);
      if (pending.terminal) finishSession(pending.terminal);
    } finally {
      if (pendingSnapshotRef.current === pending) pendingSnapshotRef.current = null;
    }
  }, [finishSession, replaySession]);

  const resizeActiveTerminal = useCallback(() => {
    const term = xtermRef.current;
    const fitAddon = fitAddonRef.current;
    if (!term || !fitAddon) return;
    try {
      fitAddon.fit();
    } catch {
      return;
    }
    const sessionId = sessionIdRef.current;
    if (!sessionId) return;
    void api.resizeTerminalSession(sessionId, term.rows, term.cols).catch((err) => {
      console.warn('[TerminalDock] resize failed:', err);
    });
  }, []);

  const activateSession = useCallback(async (target: TerminalSessionInfo, isCurrent: () => boolean) => {
    sessionIdRef.current = null;
    pendingSessionRef.current = target;
    outputBufferRef.current = '';
    outputEndRef.current = undefined;
    xtermRef.current?.clearSelection();
    xtermRef.current?.write('\x18\x1bc');
    setSession(target);
    setSelection('');
    setStatus('starting');
    try {
      const active = conversationId
        ? await api.selectTerminalSession(target.id, conversationId)
        : target;
      if (isCurrent()) await attachSession(active, isCurrent);
    } catch (switchError) {
      if (!isCurrent()) return;
      setError(switchError instanceof Error ? switchError.message : String(switchError));
      setStatus('error');
    }
  }, [attachSession, conversationId]);

  const closeActiveSession = useCallback(async (nextStatus: TerminalStatus = 'exited', restoreRemaining = true) => {
    let target = pendingSessionRef.current ?? session;
    let sessionId = sessionIdRef.current ?? pendingSessionRef.current?.id;
    const pendingList = !sessionId && restoringRef.current?.isCurrent()
      ? restoringRef.current.listing : null;
    let candidates = availableSessions;
    const pendingStart = !sessionId && startingRef.current?.isCurrent() ? startingRef.current.launch : null;
    const isCurrent = beginSessionRequest();
    if (!isCurrent) return false;
    setIsRestoring(Boolean(pendingList || pendingStart));
    sessionIdRef.current = null;
    setSession(null);
    setAvailableSessions((sessions) => sessions.filter((item) => item.id !== sessionId));
    setSelection('');
    setStatus(nextStatus);
    try {
      if (pendingStart) {
        // The late launch publishes itself as active. Reap it before selecting
        // a sibling so it cannot overwrite the restored native selection.
        target = await pendingStart.catch(() => null);
        sessionId = target?.id;
      } else if (pendingList) {
        candidates = await pendingList;
        target = candidates[0] ?? null;
        sessionId = target?.id;
        if (isCurrent()) setAvailableSessions(candidates.slice(1));
      }
      if (sessionId) await api.closeTerminalSession(sessionId);
    } catch (err) {
      if (!isCurrent()) return false;
      sessionIdRef.current = sessionId ?? null;
      setSession(target);
      const failed = target;
      if (failed) setAvailableSessions(sessions => [...sessions.filter(item => item.id !== failed.id), failed]);
      const message = err instanceof Error ? err.message : String(err);
      setError(message);
      setStatus('error');
      appendSystemLine(message);
      return false;
    } finally {
      if ((pendingList || pendingStart) && isCurrent()) setIsRestoring(false);
    }
    if (!isCurrent()) return false;
    const remaining = restoreRemaining && !attachedSession && candidates.find(item =>
      item.id !== sessionId && terminalOwner(item) === conversationId);
    if (remaining) await activateSession(remaining, isCurrent);
    return isCurrent();
  }, [activateSession, appendSystemLine, attachedSession, availableSessions, beginSessionRequest, conversationId, session]);

  const closeTerminalDock = useCallback(async () => {
    setIsOpen(false);
    setIsTall(false);
    setError(null);
    if (await closeActiveSession('idle') && !sessionIdRef.current) {
      outputBufferRef.current = '';
      xtermRef.current?.reset();
    }
  }, [closeActiveSession]);

  const startSession = useCallback(async (shell: TerminalShell = selectedShell) => {
    if (startingRef.current?.isCurrent() || restoringRef.current?.isCurrent()) return;
    const isCurrent = beginSessionRequest();
    if (!isCurrent) return;

    setIsOpen(true);
    setIsRestoring(false);
    setError(null);
    setStatus('starting');
    sessionIdRef.current = null;
    setSession(null);
    setSelection('');
    outputBufferRef.current = '';
    xtermRef.current?.reset();

    let started: TerminalSessionInfo | undefined;
    try {
      const term = xtermRef.current;
      const launch = api.startTerminalSession({
        shell,
        rows: term?.rows ?? 24,
        cols: term?.cols ?? 80,
        conversationId: conversationId ?? null,
      });
      startingRef.current = { isCurrent, launch };
      started = await launch;
      if (!isCurrent()) return;
      // Start publishes the PTY and its initial binding atomically.
      const info = started;
      setAvailableSessions((sessions) => [
        ...sessions.filter((item) => item.id !== info.id),
        info,
      ]);
      await attachSession(info, isCurrent, true);
      if (isCurrent()) resizeActiveTerminal();
    } catch (err) {
      if (!isCurrent()) return;
      if (started) {
        // The host created a process but binding or attaching failed. Retain
        // its handle on screen so a retry or explicit close can still reap it.
        pendingSessionRef.current = null;
        sessionIdRef.current = started.id;
        setSession(started);
      }
      const message = err instanceof Error ? err.message : String(err);
      setError(message);
      setStatus('error');
      appendSystemLine(message);
    } finally {
      if (startingRef.current?.isCurrent === isCurrent) startingRef.current = null;
    }
  }, [appendSystemLine, attachSession, beginSessionRequest, conversationId, resizeActiveTerminal, selectedShell]);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;

    listenerReadyRef.current = listen<TerminalEvent>(TERMINAL_EVENT, (event) => {
      if (cancelled) return;
      const payload = event.payload;
      if (!payload) return;
      const pending = pendingSnapshotRef.current;
      if (payload.kind === 'detached') {
        const detach = (item: TerminalSessionInfo) => item.id === payload.sessionId
          ? { ...item, workspaceOwner: terminalOwner(item), conversationId: null } : item;
        if (pending?.sessionId === payload.sessionId) pending.detached = true;
        if (pendingSessionRef.current?.id === payload.sessionId) {
          pendingSessionRef.current = detach(pendingSessionRef.current);
        }
        setSession(item => item && detach(item));
        setAvailableSessions(items => items.map(detach));
        return;
      }
      if (pending && payload.sessionId === pending.sessionId) {
        if (payload.kind === 'data') {
          pending.output = clampOutputBuffer(pending.output
            + unseenTerminalData(payload.data ?? '', payload.outputStart, payload.outputEnd, pending.end));
          if (payload.outputEnd != null) pending.end = Math.max(payload.outputEnd, pending.end ?? 0);
        } else pending.terminal = payload;
        return;
      }
      if (payload.sessionId !== sessionIdRef.current) {
        if (payload.kind === 'exit') {
          setAvailableSessions(sessions => sessions.filter(item => item.id !== payload.sessionId));
        }
        return;
      }
      if (payload.kind === 'data') {
        const data = unseenTerminalData(payload.data ?? '', payload.outputStart, payload.outputEnd, outputEndRef.current);
        if (data) appendTerminalData(data);
        if (payload.outputEnd != null) outputEndRef.current = Math.max(payload.outputEnd, outputEndRef.current ?? 0);
      } else finishSession(payload);
    }).then((dispose) => {
      if (cancelled) {
        dispose();
      } else {
        unlisten = dispose;
      }
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [appendTerminalData, finishSession]);

  useEffect(() => {
    if (!isOpen || emulator) return;
    let cancelled = false;
    void import('./terminalEmulator').then(module => {
      if (!cancelled) setEmulator(module);
    }).catch(error => {
      if (!cancelled) toast.error(String(error));
    });
    return () => { cancelled = true; };
  }, [isOpen, emulator]);

  useEffect(() => {
    if (!isOpen || !emulator || !hostRef.current || xtermRef.current) return;
    const { Terminal: XTerm, FitAddon, WebLinksAddon, Unicode11Addon } = emulator;

    const term = new XTerm({
      allowProposedApi: true,
      cursorBlink: true,
      convertEol: false,
      fontFamily: readTerminalFont(),
      fontSize: 14,
      lineHeight: 1.1,
      minimumContrastRatio: 1,
      customGlyphs: true,
      rescaleOverlappingGlyphs: true,
      scrollback: 5000,
      theme: readTerminalTheme(),
    });
    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.loadAddon(new WebLinksAddon());
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = '11';
    term.open(hostRef.current);
    // Queue the saved output before any live batches can reach this renderer.
    xtermRef.current = term;
    const openingRequest = requestRef.current;
    const openingId = sessionIdRef.current;
    const replay = replaySession(term, false);
    const reopenedSession = () => requestRef.current === openingRequest
      && xtermRef.current === term && sessionIdRef.current === openingId ? openingId : null;
    let disposed = false;
    const ownsInput = (request: typeof openingRequest, id: string) =>
      !disposed && requestRef.current === request && sessionIdRef.current === id && statusRef.current === 'running';
    // The native writer orders bytes once they exist. Reserve the paste's
    // place before reading the clipboard so Enter cannot submit an older line.
    let clipboard: { request: typeof openingRequest; ready: Promise<boolean> } | undefined;
    let applyingPaste = false;
    // WebGL draws box/powerline glyphs consistently. DOM remains usable when
    // the device has no working graphics context or loses it after opening.
    void (async () => {
      try {
        const { LigaturesAddon } = await import('@xterm/addon-ligatures');
        if (disposed) return;
        term.loadAddon(new LigaturesAddon());
      } catch { /* Font ligatures are optional. */ }
      const { WebglAddon } = await import('@xterm/addon-webgl');
      if (disposed) return;
      const addon = new WebglAddon();
      try {
        addon.onContextLoss(() => { if (!disposed) addon.dispose(); });
        term.loadAddon(addon);
      } catch { addon.dispose(); }
    })().catch(() => { /* Keep the DOM renderer if optional graphics loading fails. */ });
    term.attachCustomKeyEventHandler((event) => {
      if (event.type !== 'keydown') return true;
      const key = event.key.toLowerCase();
      const copyShortcut = key === 'c' && (event.ctrlKey || event.metaKey);
      if (copyShortcut && term.hasSelection()) {
        event.preventDefault();
        event.stopPropagation();
        const selectedText = term.getSelection();
        void writeClipboardText(selectedText)
          .then(() => toast.success(t('chat.terminalSelectionCopied')))
          .catch((copyError) => {
            const message = copyError instanceof Error ? copyError.message : String(copyError);
            appendSystemLine(message);
          });
        return false;
      }
      const pasteShortcut = (key === 'v' && (event.metaKey || event.ctrlKey))
        || (key === 'insert' && event.shiftKey);
      if (pasteShortcut) {
        if (!navigator.clipboard?.readText) return true;
        event.preventDefault();
        event.stopPropagation();
        const sessionId = renderedSessionId() ?? reopenedSession();
        const request = requestRef.current;
        if (!sessionId || !ownsInput(request, sessionId)) return false;
        const previous = clipboard?.request === request ? clipboard.ready : true;
        const ready = Promise.all([navigator.clipboard.readText(), replay, previous])
          .then(([text, , accepted]) => {
            if (!accepted || !ownsInput(request, sessionId) || renderedSessionId() !== sessionId) return false;
            // xterm restores bracketed-paste mode during replay, then emits
            // the normalized bytes synchronously through onData.
            applyingPaste = true;
            try {
              if (text) term.paste(text);
            } finally {
              applyingPaste = false;
            }
            return true;
          })
          .catch((pasteError) => {
            if (ownsInput(request, sessionId)) appendSystemLine(pasteError instanceof Error ? pasteError.message : String(pasteError));
            return false;
          });
        clipboard = { request, ready };
        void ready.then(() => { if (clipboard?.ready === ready) clipboard = undefined; });
        return false;
      }
      return true;
    });
    // A reopened PTY already owns keyboard input while its buffer is being
    // painted. Only admit bytes xterm attributed to a real key in that gap.
    // Parser replies generated by replay and stale selections stay blocked.
    let replayKey: string | undefined;
    term.onKey(({ key }) => { replayKey = key; });
    term.onData((data) => {
      const sessionId = renderedSessionId() ?? (data === replayKey ? reopenedSession() : null);
      replayKey = undefined;
      const request = requestRef.current;
      if (!sessionId || !ownsInput(request, sessionId)) return;
      const send = () => {
        void api.writeTerminalSession(sessionId, data).catch(err => {
          if (ownsInput(request, sessionId)) appendSystemLine(err instanceof Error ? err.message : String(err));
        });
      };
      if (!applyingPaste && clipboard?.request === request) {
        void clipboard.ready.then(ok => { if (ok && ownsInput(request, sessionId)) send(); });
      } else send();
    });
    term.onSelectionChange(() => {
      if (!disposed) setSelection(renderedSessionId() ? term.getSelection() : '');
    });
    fitAddonRef.current = fitAddon;

    const firstFit = requestAnimationFrame(() => {
      resizeActiveTerminal();
    });

    const observer = new ResizeObserver(() => {
      if (resizeTimerRef.current) clearTimeout(resizeTimerRef.current);
      resizeTimerRef.current = setTimeout(resizeActiveTerminal, 80);
    });
    observer.observe(hostRef.current);

    return () => {
      disposed = true;
      cancelAnimationFrame(firstFit);
      observer.disconnect();
      if (resizeTimerRef.current) {
        clearTimeout(resizeTimerRef.current);
        resizeTimerRef.current = null;
      }
      fitAddonRef.current = null;
      renderedRequestRef.current = null;
      xtermRef.current = null;
      term.dispose();
    };
  }, [appendSystemLine, emulator, isOpen, renderedSessionId, replaySession, resizeActiveTerminal, t]);

  useEffect(() => {
    if (!isOpen || !emulator) return;
    let disposed = false;
    let revision = 0;
    let appearance: Awaited<ReturnType<typeof api.getTerminalAppearance>> | null = null;
    let lastStyle = '';
    let frame = 0;
    const isLight = () => document.documentElement.dataset.themeMode === 'light' || theme === 'light' || theme === 'bloom';
    let light = isLight();
    const apply = async () => {
      const term = xtermRef.current;
      if (disposed || !term) return;
      const colors = { ...readTerminalTheme(), ...appearance?.theme };
      const fontFamily = appearance?.fontFamily
        ? `${JSON.stringify(appearance.fontFamily)}, ${TERMINAL_FONT_FALLBACK}` : readTerminalFont();
      const style = JSON.stringify([colors, fontFamily, appearance?.fontSize, appearance?.fontWeight, appearance?.cursorStyle]);
      if (style === lastStyle) return;
      lastStyle = style;
      term.options.theme = colors;
      term.options.fontFamily = fontFamily;
      term.options.fontSize = appearance?.fontSize ?? 14;
      term.options.fontWeight = Math.min(900, Math.max(100, Math.round((appearance?.fontWeight ?? 400) / 100) * 100)) as FontWeight;
      term.options.cursorStyle = appearance?.cursorStyle ?? 'bar';
      if (hostRef.current) {
        hostRef.current.style.backgroundColor = colors.background;
        hostRef.current.style.fontFamily = fontFamily;
        hostRef.current.style.fontSize = `${term.options.fontSize}px`;
        hostRef.current.dataset.appearanceSource = appearance?.source ?? 'Nexa';
      }
      await document.fonts.load(`${term.options.fontSize}px ${fontFamily}`).catch(() => {});
      if (!disposed && style === lastStyle) { resizeActiveTerminal(); term.refresh(0, term.rows - 1); }
    };
    const update = async () => {
      const requestedRevision = ++revision;
      light = isLight();
      const result = await api.getTerminalAppearance(session?.shell ?? selectedShell, light).catch(() => null);
      if (disposed || requestedRevision !== revision) return;
      appearance = result;
      await apply();
    };
    void update();
    window.addEventListener('focus', update);
    const observer = new MutationObserver(() => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        if (isLight() !== light) void update();
        else void apply();
      });
    });
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'class', 'data-theme-mode'] });
    return () => { disposed = true; cancelAnimationFrame(frame); observer.disconnect(); window.removeEventListener('focus', update); };
  }, [emulator, isOpen, selectedShell, session?.shell, theme, resizeActiveTerminal]);

  useEffect(() => {
    let cancelled = false;
    const ownsRequest = beginSessionRequest();
    if (!ownsRequest) return;
    const isCurrent = () => !cancelled && ownsRequest();
    // The host returns the selected terminal first in one consistent list.
    // Close can await the exact same pending selection without a second read.
    const listing = attachedSession ? Promise.resolve([attachedSession])
      : api.listTerminalSessions(conversationId)
        .then(sessions => sessions.filter(item => terminalOwner(item) === conversationId));
    restoringRef.current = { isCurrent, listing };
    setIsRestoring(true);
    setAvailableSessions([]);
    sessionIdRef.current = null;
    setSession(null);
    setSelection('');
    setStatus('idle');
    outputBufferRef.current = '';
    xtermRef.current?.reset();

    const restore = async () => {
      try {
        if (attachedSession) {
          setIsOpen(true);
          await attachSession(attachedSession, isCurrent);
          return;
        }
        const matching = await listing;
        if (!isCurrent()) return;
        setAvailableSessions(matching);
        if (matching[0]) await attachSession(matching[0], isCurrent);
      } catch (restoreError) {
        if (isCurrent()) {
          const target = pendingSessionRef.current;
          if (target) {
            // The waiter can remove a PTY before its reader delivers Exit.
            // Keep the ID for that event without treating this as an empty
            // workspace or allowing input into the unrendered session.
            pendingSessionRef.current = null;
            sessionIdRef.current = target.id;
            setSession(target);
            setError(String(restoreError));
            setStatus('error');
          } else {
            console.warn('[TerminalDock] session restore failed:', restoreError);
          }
        }
      } finally {
        if (restoringRef.current?.isCurrent === isCurrent) restoringRef.current = null;
        if (isCurrent()) {
          setIsRestoring(false);
        }
      }
    };
    void restore();
    return () => {
      cancelled = true;
    };
  }, [attachSession, attachedSession, beginSessionRequest, conversationId]);

  useEffect(() => {
    if (attachedSession || !isOpen || isRestoring || restoringRef.current?.isCurrent()) return;
    if (sessionIdRef.current || status !== 'idle') return;
    void startSession(selectedShell);
  }, [attachedSession, isOpen, isRestoring, selectedShell, startSession, status]);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.repeat || event.altKey || event.shiftKey || event.isComposing) {
        return;
      }
      if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'j') {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      toggleTerminalPanel();
    };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [toggleTerminalPanel]);

  useEffect(() => {
    window.addEventListener(TERMINAL_TOGGLE_EVENT, toggleTerminalPanel);
    return () => window.removeEventListener(TERMINAL_TOGGLE_EVENT, toggleTerminalPanel);
  }, [toggleTerminalPanel]);

  useEffect(() => {
    const handler = () => setIsOpen(true);
    window.addEventListener(TERMINAL_OPEN_EVENT, handler);
    return () => window.removeEventListener(TERMINAL_OPEN_EVENT, handler);
  }, []);

  const handleShellChange = (value: TerminalShell) => {
    setSelectedShell(value);
    if (isOpen) {
      void startSession(value);
    }
  };

  const handleSessionChange = useCallback((sessionId: string) => {
    if (startingRef.current?.isCurrent()) return;
    const next = availableSessions.find((item) => item.id === sessionId);
    if (!next || terminalOwner(next) !== conversationId) return;
    const isCurrent = beginSessionRequest();
    if (!isCurrent) return;
    setIsRestoring(false);
    void activateSession(next, isCurrent);
  }, [activateSession, availableSessions, beginSessionRequest, conversationId]);

  const restartActiveSession = useCallback(async () => {
    if (!await closeActiveSession('exited', false)) return;
    await startSession(selectedShell);
  }, [closeActiveSession, selectedShell, startSession]);

  const handleOpen = () => {
    setIsOpen(true);
  };

  const handleCopySelection = useCallback(() => {
    if (!selection) return;
    void writeClipboardText(selection)
      .then(() => toast.success(t('chat.terminalSelectionCopied')))
      .catch((copyError) => {
        const message = copyError instanceof Error ? copyError.message : String(copyError);
        appendSystemLine(message);
      });
  }, [appendSystemLine, selection, t]);

  const handleSendSelectionToAgent = useCallback(() => {
    if (!selection || !session || session.id !== renderedSessionId() || !onSendSelectionToAgent) return;
    onSendSelectionToAgent({
      text: selection,
      outputTail: outputBufferRef.current.slice(-12_000),
      session,
    });
    xtermRef.current?.clearSelection();
    setSelection('');
  }, [onSendSelectionToAgent, renderedSessionId, selection, session]);

  const statusText = terminalStatusLabel(status);
  const panelHeight = isTall ? 'h-[42vh] min-h-72' : 'h-64 min-h-48';
  const shouldRenderDock = isOpen || status !== 'idle' || Boolean(session) || Boolean(error);

  useEffect(() => {
    onRenderedChange?.(shouldRenderDock);
  }, [onRenderedChange, shouldRenderDock]);

  useEffect(() => () => {
    onRenderedChange?.(false);
  }, [onRenderedChange]);

  if (!shouldRenderDock) {
    return null;
  }

  return (
    <div
      className="shrink-0 border-t border-border/60 bg-surface-1/90"
      data-testid="terminal-dock"
      data-theme-surface="transparent"
    >
      <div
        className="flex min-h-10 flex-wrap items-center gap-2 px-3 py-1.5"
        data-testid="terminal-dock-header"
        data-theme-surface="chrome"
      >
        <button
          type="button"
          onClick={isOpen ? toggleTerminalPanel : attachedSession ? () => setIsOpen(true) : handleOpen}
          className="inline-flex h-8 min-w-0 items-center gap-2 rounded-md border border-border/55 bg-surface-2/70 px-2.5 text-xs font-medium text-text-primary transition-colors hover:border-border-hover hover:bg-surface-3"
          aria-expanded={isOpen}
          aria-keyshortcuts="Control+J Meta+J"
          title="Terminal (Ctrl+J / Cmd+J)"
        >
          {isOpen ? <ChevronDown className="h-3.5 w-3.5 shrink-0" /> : <PanelBottomOpen className="h-3.5 w-3.5 shrink-0" />}
          <TerminalSquare className="h-3.5 w-3.5 shrink-0 text-accent" />
          <span className="truncate">Terminal</span>
        </button>
        <span className="inline-flex h-8 items-center gap-1.5 rounded-md border border-border/45 bg-surface-0/55 px-2 text-[11px] text-text-secondary">
          {status === 'starting' ? (
            <Loader2 className="h-3 w-3 animate-spin text-accent" />
          ) : (
            <span className={`h-2 w-2 rounded-full ${terminalStatusClass(status)}`} />
          )}
          {statusText}
        </span>
        {!attachedSession && <NexaSelect
          value={selectedShell}
          disabled={status === 'starting' || isRestoring}
          onChange={(event) => handleShellChange(event.target.value as TerminalShell)}
          className="h-8 rounded-md border border-border/55 bg-surface-0 px-2 text-xs text-text-primary outline-none transition-colors hover:border-border-hover focus:border-accent"
          aria-label="Terminal shell"
        >
          {[{ value: 'default', label: t('settings.shellSavedDefault') }, ...shellProfiles.map(profile => ({ value: profile.id, label: profile.label }))].map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </NexaSelect>}
        {!attachedSession && (availableSessions.length > 1 || (!session && availableSessions.length > 0)) && (
          <NexaSelect
            value={session?.id ?? ''}
            disabled={status === 'starting' || isRestoring}
            onChange={(event) => handleSessionChange(event.target.value)}
            className="h-8 max-w-44 rounded-md border border-border/55 bg-surface-0 px-2 text-xs text-text-primary outline-none transition-colors hover:border-border-hover focus:border-accent"
            aria-label="Active terminal session"
            title="Active terminal session"
          >
            {!session && <option disabled value="">{statusText}</option>}
            {availableSessions.map((item, index) => (
              <option key={item.id} value={item.id}>
                {`${index + 1}: ${item.shell}${item.processId ? ` #${item.processId}` : ''}`}
              </option>
            ))}
          </NexaSelect>
        )}
        {session && (
          <div className="min-w-0 flex-1 truncate text-[11px] text-text-tertiary">
            {session.shell}
            {session.processId ? ` #${session.processId}` : ''} · {session.cwd}
          </div>
        )}
        {!session && error && (
          <div className="min-w-0 flex-1 truncate text-[11px] text-danger">
            {error}
          </div>
        )}
        {session && conversationId && session.conversationId === conversationId && (
          <span
            data-testid="terminal-agent-link"
            className="inline-flex h-7 max-w-48 items-center gap-1 rounded-md border border-accent/20 bg-accent/10 px-2 text-[10px] text-accent"
            title={t('chat.terminalLinkedToAgent', { agent: agentLabel || conversationId })}
          >
            <Link2 className="h-3 w-3 shrink-0" />
            <span className="truncate">
              {t('chat.terminalLinkedToAgent', { agent: agentLabel || conversationId })}
            </span>
          </span>
        )}
        {selection && (
          <div className="inline-flex h-8 items-center gap-1 rounded-md border border-info/25 bg-info/10 px-1.5">
            <span className="px-1 text-[10px] text-info">
              {t('chat.terminalSelectionCount', { count: selection.length })}
            </span>
            <Button
              variant="ghost"
              size="sm"
              iconOnly
              icon={<Copy size={13} />}
              aria-label={t('chat.terminalCopySelection')}
              title={t('chat.terminalCopySelection')}
              onClick={handleCopySelection}
            />
            <Button
              variant="ghost"
              size="sm"
              iconOnly
              icon={<MessageSquareText size={13} />}
              data-testid="terminal-send-selection"
              aria-label={t('chat.terminalSendSelection')}
              title={t('chat.terminalSendSelection')}
              onClick={handleSendSelectionToAgent}
              disabled={!onSendSelectionToAgent}
            />
          </div>
        )}
        <div className="ml-auto flex items-center gap-1">
          {!attachedSession && <><Button
            variant="ghost"
            size="sm"
            iconOnly
            icon={<Plus size={14} />}
            aria-label="Start terminal"
            title="Start terminal"
            onClick={() => void startSession(selectedShell)}
            disabled={status === 'starting' || isRestoring}
          />
          <Button
            variant="ghost"
            size="sm"
            iconOnly
            icon={<RotateCcw size={14} />}
            aria-label="Restart terminal"
            title="Restart terminal"
            onClick={() => void restartActiveSession()}
            disabled={status === 'starting' || isRestoring}
          /></>}
          <Button
            variant="ghost"
            size="sm"
            iconOnly
            icon={isTall ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
            aria-label={isTall ? 'Shrink terminal' : 'Grow terminal'}
            title={isTall ? 'Shrink terminal' : 'Grow terminal'}
            onClick={() => setIsTall((value) => !value)}
          />
          <Button
            variant="ghost"
            size="sm"
            iconOnly
            icon={<Power size={14} />}
            aria-label="Stop terminal"
            title="Stop terminal"
            onClick={() => void closeActiveSession('exited')}
            disabled={!sessionIdRef.current}
          />
          <Button
            variant="ghost"
            size="sm"
            iconOnly
            icon={<X size={14} />}
            aria-label="Close terminal"
            title="Close terminal"
            onClick={() => void closeTerminalDock()}
          />
        </div>
      </div>
      {isOpen && (
        <div
          className={`border-t border-border/50 bg-surface-0 p-2 ${panelHeight}`}
          data-theme-surface="overlay"
          data-theme-overlay-tone="canvas"
        >
          <div ref={hostRef} data-testid="terminal-screen" className="h-full w-full overflow-hidden" />
        </div>
      )}
    </div>
  );
}
