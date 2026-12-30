import { panelErrorKey } from './panel';
import { captureMeter } from './voiceMeter';
import { isPanelStop } from './controlSpeech';
import { invoke, isTauri } from '@tauri-apps/api/core';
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
  continuous: boolean;
  onAddressedStop: (id: string) => void;
  onFinal: (id: string, text: string, interrupted: boolean, playback: boolean) => void;
  onError: (message: string) => void;
}) {
  const { t } = useTranslation();
  const meter = useRef<ReturnType<typeof captureMeter> | null>(null);
  const onCapturePcm=useCallback((pcm:Uint8Array, rate:number)=>meter.current?.pcm(pcm, rate),[]);
  const runtime = useVoiceInputRuntime({freshRecordingOnly:true, echoCancellation:true,onCapturePcm});
  const latest = useRef({runtime, options});
  latest.current = {runtime, options};
  const owner = useRef<string | null>(null);
  const operating = useRef(false);
  const [levels, setLevels] = useState<number[]>([]);
  const playback = useRef(false);
  const interim = useRef<((text:string)=>void) | null>(null);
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
    if (result.status === 'transcribed') latest.current.options.onFinal(id, result.text.trim(), interrupted, playback.current);
    else if (result.status === 'error') latest.current.options.onError(result.code === 'permission_denied'
      ? t('voice.permissionDenied') : t(panelErrorKey(result.message,true)));
    else latest.current.options.onFinal(id, '', interrupted, playback.current);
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
    if (!finish) {
      playback.current = false;
      setLevels(Array(35).fill(0));
    }
    owner.current = id;
    operating.current = true;
    setPending(true);
    options.onError('');
    try {
      const result = await (finish ? runtime.finishActiveRecording() : runtime.toggleRecording());
      // A manual mic stop leaves the final wording for review. Only the
      // explicit pause policy may send or start another utterance.
      publish(id, result, !detectedPause);
    } catch (cause) {
      if (owner.current === id) { cancel(); latest.current.options.onError(t(panelErrorKey(cause,true))); }
    } finally {
      operating.current = false;
      setPending(false);
    }
  }, [cancel, publish, t]);

  // Only incoming microphone PCM may trigger an automatic pause.
  // Only normalized levels cross to the small native bar, never microphone PCM.
  useLayoutEffect(() => {
    const analyser = runtime.analyser;
    if (!options.enabled || !runtime.isRecording || !analyser) return;
    let lastProbe = -Infinity;
    let probing:Promise<void> | undefined;
    let active = true;
    let ending=false;
    let heard = false;
    let shortStop = false;
    let revision = 0;
    // Interim captions may precede real microphone audio or be replaced
    // while a playback probe is outstanding. Neither case can stop a task.
    interim.current = text => {
      const id = owner.current;
      const current = ++revision;
      shortStop = heard && !playback.current && latest.current.options.continuous && isPanelStop(text);
      if (!id || !shortStop || ending || !isPanelStop(text,true)) return;
      void Promise.resolve(probing).then(() => {
        const {runtime, options} = latest.current;
        if (active && owner.current === id && revision === current && !operating.current && !ending &&
            !playback.current && options.continuous && runtime.isRecording && runtime.partialTranscript === text) {
          options.onAddressedStop(id);
        }
      });
    };
    const current=captureMeter(setLevels,options.autoFinish ? edge=>{
      const id = owner.current;
      if (!id || operating.current) return;
      if (ending) return;
      const now = performance.now();
      if (edge === 'speech') {
        heard = true;
        if (isTauri() && !probing && !playback.current && now - lastProbe >= 135) {
          lastProbe = now;
          probing = invoke<boolean>('computer_use_playback_active_cmd').then(result => {
            if (active && owner.current === id && result) playback.current = true;
          }).catch(() => {
            if (active && owner.current === id) playback.current = true;
          }).finally(() => { probing = undefined; });
        }
      } else {
        ending=true;
        // A pending meter read is not evidence of sound. Finish only the
        // original dictation once its final probe has settled.
        void Promise.resolve(probing).then(()=>{
          if (active && owner.current===id && !operating.current) void record(id,true,true);
        });
      }
    } : undefined, () => shortStop && !playback.current);
    meter.current=current;
    const close=current.fallback(analyser);
    return () => { active=false;close();interim.current=null;if(meter.current===current)meter.current=null; };
  }, [runtime.analyser, runtime.isRecording, options.enabled, options.autoFinish, record]);
  useLayoutEffect(() => {
    interim.current?.(runtime.partialTranscript);
  }, [runtime.partialTranscript]);
  return {
    record, cancel, id: owner.current, recording: runtime.isRecording, processing: pending || runtime.busy,
    active: pending || runtime.isRecording || runtime.busy,
    levels,
  };
}
