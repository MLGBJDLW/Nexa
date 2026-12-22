import { convertFileSrc } from '@tauri-apps/api/core';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import * as api from '../../lib/api';
import { finalAnswerToSpeechText } from '../../lib/autoSpeech';
import { classifyMediaError, mediaErrorMessage, playableMediaType, type SpeechPlaybackErrorCode } from './speechPlaybackRuntime';
import { requestSpeechPlayback } from './speechPlaybackRequest';

export type SpeechPlaybackState =
  | { status: 'idle' }
  | { status: 'synthesizing'; messageId: string }
  | { status: 'playing'; messageId: string }
  | { status: 'paused'; messageId: string }
  | { status: 'error'; messageId: string; code: SpeechPlaybackErrorCode; error: string; inputLimit?: { model: string; actual: number; limit: number } };

interface SpeechPlaybackContextValue {
  state: SpeechPlaybackState;
  speakMessage(messageId: string, text: string): Promise<void>;
  pause(): void;
  resume(): Promise<void>;
  stop(): void;
}

const SpeechPlaybackContext = createContext<SpeechPlaybackContextValue | null>(null);

export function SpeechPlaybackProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<SpeechPlaybackState>({ status: 'idle' });
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const generationRef = useRef(0);
  const timerRef = useRef<number | undefined>(undefined);

  const release = useCallback(() => {
    generationRef.current++;
    window.clearTimeout(timerRef.current);
    const audio = audioRef.current;
    audioRef.current = null;
    if (!audio) return;
    audio.onended = audio.onerror = null;
    audio.pause();
    audio.removeAttribute('src');
    audio.load();
  }, []);

  const stop = useCallback(() => {
    release();
    setState({ status: 'idle' });
  }, [release]);

  const fail = useCallback((messageId: string, code: SpeechPlaybackErrorCode) => {
    release();
    setState({ status: 'error', messageId, code, error: mediaErrorMessage(code) });
  }, [release]);

  const play = useCallback(async (messageId: string, audio: HTMLAudioElement) => {
    const generation = generationRef.current;
    const current = () => generationRef.current === generation && audioRef.current === audio;
    // A WebView can leave play() pending or stop decoding after it resolves.
    // Watch actual progress, never the total duration of the reply.
    let position = audio.currentTime;
    const watch = () => {
      window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => {
        if (!current()) return;
        if (audio.currentTime > position) { position = audio.currentTime; watch(); return; }
        fail(messageId, classifyMediaError(audio.error?.code));
      }, 15_000);
    };
    audio.onended = () => { if (current()) stop(); };
    audio.onerror = () => { if (current()) fail(messageId, classifyMediaError(audio.error?.code)); };
    watch();
    setState({ status: 'synthesizing', messageId });
    try {
      await audio.play();
      if (current()) setState({ status: 'playing', messageId });
    } catch (error) {
      if (!current()) return;
      if (error instanceof DOMException && error.name === 'NotAllowedError') {
        // Retry the prepared file inside the next user gesture without
        // making a second provider request.
        window.clearTimeout(timerRef.current);
        setState({ status: 'paused', messageId });
      } else fail(messageId, classifyMediaError(audio.error?.code));
    }
  }, [fail, stop]);

  const speakMessage = useCallback(async (messageId: string, markdown: string) => {
    release();
    const generation = generationRef.current;
    setState({ status: 'synthesizing', messageId });
    // Match the longest synthesis adapter timeout, allowing IPC cleanup.
    timerRef.current = window.setTimeout(() => {
      if (generation === generationRef.current) fail(messageId, 'provider');
    }, 310_000);
    try {
      const text = finalAnswerToSpeechText(markdown);
      if (!text) { fail(messageId, 'playback'); return; }
      const result = await requestSpeechPlayback(text, {
        loadConfig: async () => (await api.getAppConfig(true)).textToSpeech,
        synthesize: api.synthesizeSpeechPreview,
        isCurrent: () => generation === generationRef.current,
      });
      if (result.kind === 'cancelled' || generation !== generationRef.current) return;
      window.clearTimeout(timerRef.current);
      if (result.kind === 'input_limit') {
        setState({ status: 'error', messageId, code: 'input_limit', error: mediaErrorMessage('input_limit'), inputLimit: result });
        return;
      }
      const { preview } = result;
      const audio = document.createElement('audio');
      if (!playableMediaType(preview.mediaType, audio.canPlayType(preview.mediaType))) {
        fail(messageId, 'unsupported_format');
        return;
      }
      audioRef.current = audio;
      audio.src = convertFileSrc(preview.path);
      await play(messageId, audio);
    } catch {
      if (generation === generationRef.current) fail(messageId, 'provider');
    }
  }, [fail, play, release]);

  const pause = useCallback(() => {
    if (state.status !== 'playing' || !audioRef.current) return;
    window.clearTimeout(timerRef.current);
    audioRef.current.pause();
    setState({ status: 'paused', messageId: state.messageId });
  }, [state]);

  const resume = useCallback(async () => {
    if (state.status === 'paused' && audioRef.current) await play(state.messageId, audioRef.current);
  }, [play, state]);

  useEffect(() => release, [release]);

  const value = useMemo<SpeechPlaybackContextValue>(
    () => ({ state, speakMessage, pause, resume, stop }),
    [pause, resume, speakMessage, state, stop],
  );
  return <SpeechPlaybackContext.Provider value={value}>{children}</SpeechPlaybackContext.Provider>;
}

export function useSpeechPlayback(): SpeechPlaybackContextValue {
  const value = useContext(SpeechPlaybackContext);
  if (!value) throw new Error('useSpeechPlayback must be used within SpeechPlaybackProvider');
  return value;
}
