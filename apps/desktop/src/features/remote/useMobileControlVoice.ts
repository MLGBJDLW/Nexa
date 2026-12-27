import { Channel, invoke } from '@tauri-apps/api/core';
import { useEffect, useRef, useState } from 'react';
import { encodeLiveAudio, type LiveConnection } from '../live/liveTransport';
import { LiveAudioQueue } from '../live/liveAudioQueue';
import { useVoiceRecorder } from '../voice/useVoiceRecorder';
import type { SpeechTiming } from '../computerUse/fastTiming';
import { legacyDuplexPreference } from '../live/duplexPreference';

type VoiceRoute = {
  key: string;
  connectionId: string;
  protocol: 'openAiRealtime' | 'qwenRealtime';
  model: string;
  label: string;
};
type VoiceEvent = {
  turn: number;
  kind: 'begin' | 'recognizing' | 'partial' | 'final' | 'stop' | 'discarded';
  text?: string;
};
interface Capture {
  session?: string;
  channel: Channel<VoiceEvent>;
  activeTurn: number;
  native: boolean;
  muted: boolean;
  beganAt?: number;
  committedAt?: number;
  retired: number;
  queue?: LiveAudioQueue;
}
interface Handler {
  begin: () => void;
  recognizing: () => void;
  discarded: () => void;
  partial: (text: string) => void;
  final: (text: string, timing: SpeechTiming) => void;
  stop: () => void;
  error: (cause: unknown) => void;
  level: (amount: number) => void;
}
const close = (sessionId: string) =>
  invoke('mobile_live', { action: 'stopControl', input: { sessionId } }).catch(() => {});

// Only the phone connection selected for speech receives PCM. The action
// endpoint receives the final words, never a parallel stream of screen images.
export function useMobileControlVoice(callbacks: Handler) {
  const refs = useRef(callbacks);
  refs.current = callbacks;
  const [routes, setRoutes] = useState<VoiceRoute[]>([]);
  const [selected, setSelected] = useState('');
  const capture = useRef<Capture | null>(null);
  const { startRecording, cancelRecording } = useVoiceRecorder();
  const route = routes.find((v) => v.key === selected);
  useEffect(() => {
    let live = true;
    void invoke<LiveConnection[]>('mobile_live', { action: 'connections', input: {} })
      .then((list) => {
        if (!live) return;
        const choices = list.flatMap((c) =>
          c.externalAgent
            ? []
            : (['openAiRealtime', 'qwenRealtime'] as const).flatMap((protocol) =>
                (c.duplexModels?.[protocol] ?? [])
                  .filter((model) => !c.audioOnlyModels?.includes(model))
                  .map((model) => ({
                    key: JSON.stringify([c.id, protocol, model]),
                    connectionId: c.id,
                    model,
                    protocol,
                    label: c.name + ' · ' + model,
                  })),
              ),
        );
        setRoutes(choices);
        const saved = legacyDuplexPreference('local-phone');
        const match = choices.find(
          (x) =>
            x.connectionId === saved?.connectionId && x.model === saved.model && x.protocol === saved.protocol,
        );
        if (match && !capture.current) setSelected(match.key);
      })
      .catch(() => {});
    return () => {
      live = false;
      stop();
    };
  }, []);
  function stop() {
    const owner = capture.current;
    if (!owner) return;
    capture.current = null;
    owner.channel.onmessage = () => {};
    owner.queue?.close();
    if (!owner.native) cancelRecording();
    if (owner.session) void close(owner.session);
  }
  function mute(muted: boolean) {
    const owner = capture.current;
    if (!owner?.native) return;
    owner.muted = muted;
    if (muted) owner.retired = Math.max(owner.retired, owner.activeTurn);
  }
  async function start(startNative?: (sessionId: string) => Promise<boolean>) {
    if (!route || capture.current) return;
    const channel = new Channel<VoiceEvent>();
    const owner: Capture = { channel, activeTurn: 0, retired: 0, native: !!startNative, muted: !!startNative };
    capture.current = owner;
    const current = () => capture.current === owner;
    const fail = (cause: unknown) => {
      if (current()) {
        stop();
        refs.current.error(cause);
      }
    };
    channel.onmessage = (event) => {
      if (!current() || event.turn <= owner.retired || (document.hidden && !owner.native)) return;
      if (owner.muted) {
        owner.retired = event.turn;
        return;
      }
      if (event.kind === 'begin') {
        if (event.turn <= owner.activeTurn) return;
        owner.activeTurn = event.turn;
        owner.beganAt = performance.now();
        owner.committedAt = undefined;
        refs.current.begin();
      } else if (event.turn === owner.activeTurn) {
        if (event.kind === 'recognizing') {
          owner.committedAt ??= performance.now();
          refs.current.recognizing();
          return;
        }
        if (event.kind === 'partial') {
          refs.current.partial(event.text ?? '');
          return;
        }
        owner.retired = event.turn;
        if (event.kind === 'final' && event.text?.trim()) {
          const timing: SpeechTiming = {};
          if (owner.committedAt !== undefined) {
            timing.recognitionMs = performance.now() - owner.committedAt;
            if (owner.beganAt !== undefined) timing.speechMs = owner.committedAt - owner.beganAt;
          }
          refs.current.final(event.text, timing);
        } else if (event.kind === 'stop') refs.current.stop();
        else refs.current.discarded();
      }
    };
    try {
      const { connectionId, protocol, model } = route;
      const ready = await invoke<{ id: string; sampleRate: number }>('mobile_control_listen', {
        connectionId,
        protocol,
        model,
        updates: channel,
      });
      if (!current()) {
        void close(ready.id);
        return;
      }
      owner.session = ready.id;
      if (startNative) {
        // Android owns the recorder and feeds this exact transcription
        // session. Never open a second WebView microphone or replay PCM.
        const started = await startNative(ready.id);
        if (current() && !started) fail('speech_interrupted');
        if (current()) {
          // Ownership passed to mobile_voice_call, including teardown.
          owner.session = undefined;
          owner.muted = false;
        }
        return;
      }
      const frames = (ready.sampleRate * 40) / 1000;
      const queue = new LiveAudioQueue(
        frames * 2,
        async (bytes) => {
          if (current())
            await invoke('mobile_live_audio', { sessionId: ready.id, pcm: encodeLiveAudio(bytes) });
        },
        fail,
      );
      owner.queue = queue;
      await startRecording({
        targetSampleRate: ready.sampleRate,
        echoCancellation: true,
        maxBatchFrames: frames,
        onCaptureIssue: () => fail('speech_interrupted'),
        onPcmChunk: (data) => {
          if (!current()) return false;
          const pcm = new DataView(data.buffer, data.byteOffset, data.length);
          let peak = 0;
          for (let i = 0; i + 1 < data.length; i += 16) peak = Math.max(peak, Math.abs(pcm.getInt16(i, true)));
          refs.current.level(Math.min(1, peak / 9000));
          return queue.append(data);
        },
      });
    } catch (cause) {
      fail(cause);
    }
  }
  const hearing = () => {
    const owner = capture.current;
    return !!owner && owner.activeTurn > owner.retired;
  };
  return { available: !!route, routes, selected, setSelected, start, stop, mute, hearing, active: () => !!capture.current };
}
