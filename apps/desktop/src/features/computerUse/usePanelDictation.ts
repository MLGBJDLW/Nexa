import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from '../../i18n';
import { useVoiceInputRuntime } from '../voice';
import type { VoiceRuntimeActionResult } from '../voice/voiceInputRuntime';

/** Dictation is independent of the chat model. The recorder, local/cloud
 * transcription and disclosure rules are shared with the main composer. */
export function usePanelDictation(options: {
  scope: string;
  enabled: boolean;
  autoFinish: boolean;
  onFinal: (id: string, text: string, interrupted: boolean) => void;
  onError: (message: string) => void;
}) {
  const { t } = useTranslation();
  const runtime = useVoiceInputRuntime({freshRecordingOnly:true});
  const latest = useRef({runtime, options});
  latest.current = {runtime, options};
  const owner = useRef<string | null>(null);
  const operating = useRef(false);
  const [pending, setPending] = useState(false);
  const cancel = useCallback((expected?: string) => {
    if (owner.current === null || (expected && owner.current !== expected)) return false;
    owner.current = null;
    latest.current.runtime.cancelRecording();
    return true;
  }, []);
  useLayoutEffect(() => {
    if (!options.enabled) cancel();
  }, [options.enabled, cancel]);
  useLayoutEffect(() => () => { cancel(); }, [cancel, options.scope]);

  const publish = useCallback((id: string, result: VoiceRuntimeActionResult, interrupted = false) => {
    if (id !== owner.current || !latest.current.options.enabled || result.status === 'started') return;
    owner.current = null;
    if (result.status === 'transcribed') latest.current.options.onFinal(id, result.text.trim(), interrupted);
    else if (result.status === 'error') latest.current.options.onError(result.code === 'permission_denied'
      ? t('voice.permissionDenied') : result.message || t('settings.computerUseSpeechSetup'));
    else latest.current.options.onFinal(id, '', true);
  }, [t]);
  useEffect(() => {
    if (!runtime.automaticResult) return;
    if (owner.current !== null) publish(owner.current, runtime.automaticResult, true);
    runtime.clearAutomaticResult();
  }, [runtime.automaticResult, runtime.clearAutomaticResult, publish]);
  const record = useCallback(async (id: string, finish: boolean, detectedPause = false) => {
    const {runtime, options} = latest.current;
    if (!options.enabled || operating.current || runtime.busy) return;
    if (finish ? owner.current !== id || !runtime.isRecording : owner.current !== null || runtime.isRecording) return;
    owner.current = id;
    operating.current = true;
    setPending(true);
    options.onError('');
    try {
      const result = await (finish ? runtime.finishActiveRecording() : runtime.toggleRecording());
      // A manual mic stop leaves the final wording for review. Only the
      // explicit pause policy may send or start another utterance.
      publish(id, result, finish && !detectedPause);
    } catch (cause) {
      if (owner.current === id) { cancel(); latest.current.options.onError(String(cause)); }
    } finally {
      operating.current = false;
      setPending(false);
    }
  }, [cancel, publish]);

  // Only a user-armed utterance is eligible for automatic submission. Require
  // sustained speech followed by a pause. Never submit an interim transcript.
  useEffect(() => {
    const analyser = runtime.analyser;
    if (!options.enabled || !options.autoFinish || !runtime.isRecording || !analyser) return;
    const samples = new Uint8Array(analyser.fftSize);
    let speech = 0;
    let lastVoice = 0;
    const timer = window.setInterval(() => {
      if (owner.current === null || operating.current) return;
      analyser.getByteTimeDomainData(samples);
      let energy = 0;
      for (const byte of samples) energy += (byte - 128) ** 2;
      const now = performance.now();
      if (energy / samples.length >= 5) {
        lastVoice = now;
        speech++;
      } else if (speech < 3 && now - lastVoice > 220) {
        speech = 0;
      } else if (speech >= 3 && now - lastVoice >= 850) {
        window.clearInterval(timer);
        void record(owner.current, true, true);
      }
    }, 90);
    return () => window.clearInterval(timer);
  }, [runtime.analyser, runtime.isRecording, options.enabled, options.autoFinish, record]);
  return {
    record, cancel, id: owner.current, recording: runtime.isRecording, processing: pending || runtime.busy,
    active: pending || runtime.isRecording || runtime.busy,
    partial: runtime.partialTranscript,
  };
}
