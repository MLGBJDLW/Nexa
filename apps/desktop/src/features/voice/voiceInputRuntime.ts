import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';

import * as api from '../../lib/api';
import { getModelStatus, invalidate as invalidateModelStatus } from '../../lib/modelStatusCache';
import type { SpeechToTextConfig } from '../../types/conversation';
import { findSttProviderPreset, retiredSttModel, sttRuntimeCapabilities, validTencentAsrCredentials } from '../../lib/sttProviderPresets';
import type { VideoConfig, WhisperModel } from '../../types/video';
import { useMicrophoneDevices } from './useMicrophoneDevices';
import { useVoiceRecorder } from './useVoiceRecorder';
import { BoundedAudioUploadQueue } from './boundedAudioQueue';
import { NativeVoiceSpoolUpload } from './nativeVoiceSpool';

export type VoiceRuntimeErrorCode =
  | 'busy'
  | 'permission_denied'
  | 'recording_failed'
  | 'transcription_failed'
  | 'realtime_backpressure'
  | 'realtime_deferred'
  | 'voice_cleanup_pending'
  | 'speech_provider_not_configured'
  | 'whisper_check_failed'
  | 'whisper_model_missing';

export type VoiceTransportState =
  | 'local'
  | 'online'
  | 'buffering'
  | 'degraded'
  | 'offline'
  | 'processing';

export interface VoiceRecordingContext {
  providerLabel: string;
  language: string | null;
  realtime: boolean;
}

export interface RealtimeTranscriptEvent {
  sessionId: string;
  sequence: number;
  kind: 'interim' | 'final' | 'error' | 'closed' | 'reconnecting' | 'connected';
  update?: 'appendDelta' | 'replaceSnapshot';
  text?: string;
  utteranceId?: string;
}

export type VoiceRuntimeActionResult =
  | { status: 'started' }
  | { status: 'empty' }
  | { status: 'transcribed'; text: string }
  | { status: 'error'; code: VoiceRuntimeErrorCode; message?: string };

export interface UseVoiceInputRuntimeOptions {
  videoConfig?: VideoConfig | null;
  /** Auto-send surfaces may only use a recording started by this gesture.
   * Leave saved audio available for explicit recovery in the composer. */
  freshRecordingOnly?: boolean;
  echoCancellation?: boolean;
  onCapturePcm?: (pcm:Uint8Array, sampleRate:number)=>void;
}

function whisperStatusKey(config: VideoConfig): string {
  return JSON.stringify(config);
}

export function getWhisperReadiness(config: VideoConfig): Promise<boolean> {
  return getModelStatus('whisper', whisperStatusKey(config), () => api.checkWhisperModel(config));
}

export function invalidateWhisperReadiness(): void {
  invalidateModelStatus('whisper');
}

export function normalizeTranscript(text: string): string {
  return text.trim();
}

export function projectRealtimeTranscriptText(
  current: string,
  event: RealtimeTranscriptEvent,
): string {
  if (event.kind === 'final') {
    return event.text ?? '';
  }
  if (event.kind !== 'interim') return current;
  if (event.update === 'replaceSnapshot' && typeof event.text === 'string') {
    return event.text;
  }
  return event.text ? current + event.text : current;
}

export function isRealtimeTranscriptionConfig(
  config?: SpeechToTextConfig | null,
): boolean {
  const capabilities = sttRuntimeCapabilities(config);
  return capabilities.audioInput === 'chunkStream'
    && capabilities.transcriptDelivery === 'interimAndFinal';
}

export function isSpeechToTextConfigured(config?: SpeechToTextConfig | null): boolean {
  if (!config || config.apiStyle === 'local_whisper') return true;
  if (config.apiStyle === 'tencent_realtime_asr') {
    return isRealtimeTranscriptionConfig(config) && validTencentAsrCredentials(config.apiKey)
      && config.baseUrl === 'wss://asr.cloud.tencent.com/asr/v2';
  }
  if (config.apiStyle === 'openai_realtime_transcription'
    || config.apiStyle === 'gemini_realtime_asr'
    || config.apiStyle === 'deepgram_realtime_asr'
    || config.apiStyle === 'deepgram_flux_realtime_asr'
    || config.apiStyle === 'mistral_realtime_asr'
    || config.apiStyle === 'dashscope_realtime_asr'
    || config.apiStyle === 'dashscope_streaming_asr') {
    return isRealtimeTranscriptionConfig(config)
      && Boolean(config.apiKey.trim() && config.baseUrl?.trim() && config.model.trim());
  }
  if (config.apiStyle === 'elevenlabs_asr') {
    const id = config.model.trim();
    return Boolean(config.apiKey.trim() && config.baseUrl?.trim() && findSttProviderPreset(config)?.models.some(
      model => model.descriptor.lifecycle !== 'removed' && (model.id === id || model.descriptor.aliases.includes(id)),
    ));
  }
  if (['openai_transcription', 'dashscope_asr', 'dashscope_audio_asr', 'gemini_interactions_asr', 'meta_asr'].includes(config.apiStyle)) {
    return Boolean(config.apiKey.trim() && config.baseUrl?.trim() && config.model.trim() && !retiredSttModel(config));
  }
  if (config.apiStyle === 'sherpa_onnx') {
    const common = Boolean(config.executablePath?.trim() && config.tokensPath?.trim());
    return config.sherpaModelFamily === 'zipformer'
      ? common && Boolean(config.encoderPath?.trim() && config.decoderPath?.trim() && config.joinerPath?.trim())
      : common && Boolean(config.modelPath?.trim());
  }
  return false;
}

export function formatRecordingDuration(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  const remainingSeconds = seconds % 60;
  return `${minutes}:${remainingSeconds.toString().padStart(2, '0')}`;
}

export function queuePendingVoiceSpool(ids: string[], sessionId: string): string[] {
  return ids.includes(sessionId) ? ids : [...ids, sessionId];
}

export function forgetPendingVoiceSpool(ids: string[], sessionId: string): string[] {
  return ids.filter((id) => id !== sessionId);
}

async function startManagedVoiceSpool(
  sampleRate: number,
  onFailure: () => void,
): Promise<NativeVoiceSpoolUpload> {
  const started = await api.startVoiceAudioSpool(sampleRate);
  return new NativeVoiceSpoolUpload(
    started,
    {
      append: api.appendVoiceAudioSpool,
      finish: api.finishVoiceAudioSpool,
      cancel: api.cancelVoiceAudioSpool,
    },
    {
      onBackpressure: onFailure,
      onError: onFailure,
    },
  );
}

function isPermissionDeniedError(error: unknown): boolean {
  return typeof DOMException !== 'undefined'
    && error instanceof DOMException
    && error.name === 'NotAllowedError';
}

export function withWhisperModel(config: VideoConfig, whisperModel: WhisperModel): VideoConfig {
  return { ...config, whisperModel };
}

export function useVoiceInputRuntime(options: UseVoiceInputRuntimeOptions = {}) {
  const freshRecordingOnly = options.freshRecordingOnly === true;
  const microphones = useMicrophoneDevices();
  const recorder = useVoiceRecorder(microphones.selectedDeviceId);
  const [whisperModelExists, setWhisperModelExists] = useState<boolean | null>(null);
  const [whisperChecking, setWhisperChecking] = useState(false);
  const [whisperDownloading, setWhisperDownloading] = useState(false);
  const [transcribing, setTranscribing] = useState(false);
  const [starting, setStarting] = useState(false);
  const [safeStopping, setSafeStopping] = useState(false);
  const [partialTranscript, setPartialTranscript] = useState('');
  const [runtimeNotice, setRuntimeNotice] = useState<VoiceRuntimeErrorCode | null>(null);
  const [automaticResult, setAutomaticResult] = useState<VoiceRuntimeActionResult | null>(null);
  const [hasPendingVoiceSpool, setHasPendingVoiceSpool] = useState(false);
  const [transportState, setTransportState] = useState<VoiceTransportState>('local');
  const [recordingContext, setRecordingContext] = useState<VoiceRecordingContext | null>(null);
  const [activeMicrophoneLabel, setActiveMicrophoneLabel] = useState<string | null>(null);
  const realtimeSessionIdRef = useRef<string | null>(null);
  const realtimeUploadQueueRef = useRef<BoundedAudioUploadQueue | null>(null);
  const realtimeUploadErrorRef = useRef<string | null>(null);
  const realtimeAcceptingAudioRef = useRef(false);
  const realtimeEventSequenceRef = useRef(0);
  const realtimeSafeStopHandlerRef = useRef<() => void>(() => {});
  const voiceSpoolUploadRef = useRef<NativeVoiceSpoolUpload | null>(null);
  const pendingVoiceSpoolIdsRef = useRef<string[]>([]);
  const pendingVoiceCleanupIdsRef = useRef<string[]>([]);
  const finishing = useRef<{ result: Promise<VoiceRuntimeActionResult>; cancel: () => void } | null>(null);
  const voiceSpoolSafeStopHandlerRef = useRef<() => void>(() => {});
  const startInProgressRef = useRef(false);
  const startupGenerationRef = useRef(0);
  const startupAbortModeRef = useRef<'active' | 'cancel' | 'preserve'>('active');
  const discardInProgressRef = useRef(false);

  // Invalidate an unresolved high-level startup synchronously with unmount.
  // Passive cleanup can run after a just-resolved IPC promise has already
  // advanced into microphone capture.
  useLayoutEffect(() => () => {
    if (startupAbortModeRef.current === 'active') {
      startupAbortModeRef.current = 'preserve';
    }
    startupGenerationRef.current += 1;
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<RealtimeTranscriptEvent>('speech-to-text:realtime', (event) => {
      if (event.payload.sessionId !== realtimeSessionIdRef.current) return;
      if (event.payload.sequence <= realtimeEventSequenceRef.current) return;
      realtimeEventSequenceRef.current = event.payload.sequence;
      if (event.payload.kind === 'interim' || event.payload.kind === 'final') {
        setPartialTranscript((current) => projectRealtimeTranscriptText(current, event.payload));
      } else if (event.payload.kind === 'error') {
        realtimeUploadErrorRef.current = event.payload.text ?? 'Realtime transcription failed';
        realtimeSafeStopHandlerRef.current();
      } else if (event.payload.kind === 'reconnecting') {
        setTransportState('buffering');
      } else if (event.payload.kind === 'connected') {
        setTransportState('online');
      }
    }).then((dispose) => {
      if (disposed) dispose();
      else unlisten = dispose;
    }).catch(() => {
      // The listener is unavailable outside the Tauri runtime (for example in
      // isolated component tests); command failures still surface to callers.
    });
    if (!freshRecordingOnly) void api.listVoiceAudioSpools().then((spools) => {
      if (disposed) return;
      pendingVoiceSpoolIdsRef.current = spools
        .filter((spool) => spool.state === 'ready')
        .map((spool) => spool.sessionId);
      pendingVoiceCleanupIdsRef.current = spools
        .filter((spool) => spool.state === 'deletionPending')
        .map((spool) => spool.sessionId);
      setHasPendingVoiceSpool(
        pendingVoiceSpoolIdsRef.current.length > 0
          || pendingVoiceCleanupIdsRef.current.length > 0,
      );
      if (pendingVoiceCleanupIdsRef.current.length > 0) {
        setRuntimeNotice('voice_cleanup_pending');
      }
    }).catch(() => {
      // Recovery discovery is best-effort outside Tauri and during shutdown.
    });
    return () => {
      disposed = true;
      unlisten?.();
      const sessionId = realtimeSessionIdRef.current;
      realtimeUploadQueueRef.current?.cancel();
      if (sessionId) void api.cancelRealtimeTranscription(sessionId);
      const voiceSpool = voiceSpoolUploadRef.current;
      voiceSpoolUploadRef.current = null;
      if (voiceSpool) void voiceSpool.preserveAcceptedAudio().catch(() => {});
    };
  }, [freshRecordingOnly]);

  const resolveVideoConfig = useCallback(
    async (configOverride?: VideoConfig | null): Promise<VideoConfig> =>
      configOverride ?? options.videoConfig ?? api.getVideoConfig(),
    [options.videoConfig],
  );

  const refreshWhisperReadiness = useCallback(
    async (configOverride?: VideoConfig | null): Promise<boolean> => {
      setWhisperChecking(true);
      try {
        const config = await resolveVideoConfig(configOverride);
        const exists = await getWhisperReadiness(config);
        setWhisperModelExists(exists);
        return exists;
      } catch {
        setWhisperModelExists(false);
        return false;
      } finally {
        setWhisperChecking(false);
      }
    },
    [resolveVideoConfig],
  );

  const resetWhisperReadiness = useCallback(() => {
    setWhisperModelExists(null);
  }, []);

  const ensureWhisperReadyForRecording = useCallback(async (): Promise<VoiceRuntimeActionResult | null> => {
    setWhisperChecking(true);
    try {
      const config = await resolveVideoConfig();
      const exists = await getWhisperReadiness(config);
      setWhisperModelExists(exists);
      return exists ? null : { status: 'error', code: 'whisper_model_missing' };
    } catch (error) {
      setWhisperModelExists(false);
      return {
        status: 'error',
        code: 'whisper_check_failed',
        message: String(error),
      };
    } finally {
      setWhisperChecking(false);
    }
  }, [resolveVideoConfig]);

  const ensureSpeechProviderReadyForRecording = useCallback(async (): Promise<VoiceRuntimeActionResult | null> => {
    try {
      const appConfig = await api.getAppConfig(true);
      const speechConfig = appConfig.speechToText;
      if (!isSpeechToTextConfigured(speechConfig)) {
        return { status: 'error', code: 'speech_provider_not_configured' };
      }
      if (speechConfig?.apiStyle !== 'local_whisper') return null;
      return ensureWhisperReadyForRecording();
    } catch (error) {
      setRecordingContext(null);
      setTransportState('local');
      return {
        status: 'error',
        code: 'whisper_check_failed',
        message: String(error),
      };
    }
  }, [ensureWhisperReadyForRecording]);

  const downloadWhisperModel = useCallback(
    async (configOverride?: VideoConfig | null): Promise<void> => {
      const config = await resolveVideoConfig(configOverride);
      setWhisperDownloading(true);
      try {
        await api.downloadWhisperModel(config);
        invalidateWhisperReadiness();
        setWhisperModelExists(true);
      } finally {
        setWhisperDownloading(false);
      }
    },
    [resolveVideoConfig],
  );

  const deleteWhisperModel = useCallback(async (): Promise<void> => {
    await api.deleteWhisperModel();
    invalidateWhisperReadiness();
    setWhisperModelExists(false);
  }, []);

  const transcribeManagedVoiceSpool = useCallback(async (
    sessionId: string,
    current: () => boolean = () => true,
  ): Promise<VoiceRuntimeActionResult> => {
    setTranscribing(true);
    try {
      const result = await api.transcribeVoiceAudioSpool(sessionId);
      if (!current()) return { status: 'empty' };
      const transcript = normalizeTranscript(result.transcript);
      pendingVoiceSpoolIdsRef.current = forgetPendingVoiceSpool(
        pendingVoiceSpoolIdsRef.current,
        sessionId,
      );
      if (result.cleanupPending) {
        pendingVoiceCleanupIdsRef.current = queuePendingVoiceSpool(
          pendingVoiceCleanupIdsRef.current,
          sessionId,
        );
        setRuntimeNotice('voice_cleanup_pending');
      }
      setHasPendingVoiceSpool(
        pendingVoiceSpoolIdsRef.current.length > 0
          || pendingVoiceCleanupIdsRef.current.length > 0,
      );
      return transcript ? { status: 'transcribed', text: transcript } : { status: 'empty' };
    } catch (error) {
      if (!current()) return { status: 'empty' };
      const entries = await api.listVoiceAudioSpools().catch(() => null);
      if (!current()) return { status: 'empty' };
      const cleanupPending = entries?.some(
        (entry) => entry.sessionId === sessionId && entry.state === 'deletionPending',
      ) ?? false;
      if (cleanupPending) {
        pendingVoiceSpoolIdsRef.current = forgetPendingVoiceSpool(
          pendingVoiceSpoolIdsRef.current,
          sessionId,
        );
        pendingVoiceCleanupIdsRef.current = queuePendingVoiceSpool(
          pendingVoiceCleanupIdsRef.current,
          sessionId,
        );
        setRuntimeNotice('voice_cleanup_pending');
      } else {
        pendingVoiceSpoolIdsRef.current = queuePendingVoiceSpool(
          pendingVoiceSpoolIdsRef.current,
          sessionId,
        );
      }
      setHasPendingVoiceSpool(true);
      return {
        status: 'error',
        code: cleanupPending ? 'voice_cleanup_pending' : 'transcription_failed',
        message: String(error),
      };
    } finally {
      if (current()) setTranscribing(false);
    }
  }, []);

  const removeRecording = useCallback(async (upload: NativeVoiceSpoolUpload) => {
    const { sessionId } = upload;
    pendingVoiceSpoolIdsRef.current = forgetPendingVoiceSpool(pendingVoiceSpoolIdsRef.current, sessionId);
    try {
      // Idempotent even when a user cancels during successful cleanup.
      await upload.cancel();
      pendingVoiceCleanupIdsRef.current = forgetPendingVoiceSpool(pendingVoiceCleanupIdsRef.current, sessionId);
    } catch {
      pendingVoiceCleanupIdsRef.current = queuePendingVoiceSpool(pendingVoiceCleanupIdsRef.current, sessionId);
      setRuntimeNotice('voice_cleanup_pending');
    }
    setHasPendingVoiceSpool(pendingVoiceSpoolIdsRef.current.length > 0 || pendingVoiceCleanupIdsRef.current.length > 0);
  }, []);

  const degradeRealtimeToSpool = useCallback((showNotice: boolean) => {
    const sessionId = realtimeSessionIdRef.current;
    if (!sessionId && !realtimeAcceptingAudioRef.current) return;
    realtimeAcceptingAudioRef.current = false;
    realtimeSessionIdRef.current = null;
    realtimeEventSequenceRef.current = 0;
    realtimeUploadQueueRef.current?.cancel('Realtime provider degraded to native spool');
    realtimeUploadQueueRef.current = null;
    realtimeUploadErrorRef.current = 'Realtime provider degraded to native spool';
    // Preserve the latest words while the retained audio awaits transcription.
    setTransportState('degraded');
    if (showNotice) setRuntimeNotice('realtime_deferred');
    if (sessionId) void api.cancelRealtimeTranscription(sessionId);
  }, []);

  useEffect(() => {
    realtimeSafeStopHandlerRef.current = () => degradeRealtimeToSpool(true);
    return () => {
      realtimeSafeStopHandlerRef.current = () => {};
    };
  }, [degradeRealtimeToSpool]);

  const queueRealtimeAudio = useCallback((sessionId: string, chunk: Uint8Array) => {
    if (!realtimeAcceptingAudioRef.current || realtimeSessionIdRef.current !== sessionId) return;
    realtimeUploadQueueRef.current?.enqueue(chunk);
  }, []);

  const finishActiveRecording = useCallback(async (): Promise<VoiceRuntimeActionResult> => {
    // A failed realtime queue may switch to managed audio while Stop drains.
    // The same recording must have only one finish operation across both paths.
    if (finishing.current) return finishing.current.result;
    const generation = startupGenerationRef.current;
    const upload = voiceSpoolUploadRef.current;
    const sessionId = realtimeSessionIdRef.current;
    const uploadQueue = realtimeUploadQueueRef.current;
    const current = () => startupGenerationRef.current === generation && voiceSpoolUploadRef.current === upload;
    const empty: VoiceRuntimeActionResult = { status: 'empty' };
    const detachRealtime = (cancel: boolean) => {
      if (!sessionId || realtimeSessionIdRef.current !== sessionId) return;
      realtimeSessionIdRef.current = null;
      realtimeEventSequenceRef.current = 0;
      realtimeUploadQueueRef.current = null;
      realtimeUploadErrorRef.current = null;
      uploadQueue?.cancel();
      if (cancel) void api.cancelRealtimeTranscription(sessionId);
    };

    setSafeStopping(true);
    setTransportState('processing');
    const finish = async (): Promise<VoiceRuntimeActionResult> => {
      try {
        // Leave the realtime sink open until the worklet releases its last PCM.
        await recorder.stopRecording();
      } catch (error) {
        if (!current()) return empty;
        detachRealtime(true);
        if (upload) void removeRecording(upload);
        return { status: 'error', code: 'recording_failed', message: String(error) };
      } finally {
        if (current()) realtimeAcceptingAudioRef.current = false;
      }
      if (!current()) return empty;
      if (!upload) {
        detachRealtime(true);
        return empty;
      }

      // Sealing the native file does not end cancellation ownership. Keep
      // this exact upload available to cancelRecording through transcription.
      setTranscribing(true);
      try {
        await upload.finish();
      } catch (error) {
        if (!current()) return empty;
        try {
          await upload.finishAcceptedAudio();
        } catch (recoveryError) {
          if (!current()) return empty;
          detachRealtime(true);
          return {
            status: 'error',
            code: 'recording_failed',
            message: `${String(error)}. Accepted audio remains checkpointed: ${String(recoveryError)}`,
          };
        }
      }
      if (!current()) return empty;

      // Cancellation can itself reject flush() or the provider's final
      // receipt. Only a live owner may start a new transcription request.
      const fallback = () => {
        if (!current()) return empty;
        detachRealtime(true);
        return transcribeManagedVoiceSpool(upload.sessionId, current);
      };
      if (!sessionId || realtimeUploadErrorRef.current) return fallback();
      let transcript: string;
      try {
        await uploadQueue?.flush();
        if (!current()) return empty;
        if (realtimeUploadErrorRef.current) return fallback();
        transcript = normalizeTranscript(await api.finishRealtimeTranscription(sessionId));
      } catch {
        return fallback();
      }
      if (!current()) return empty;
      // Do not let interim text supersede an accepted final result while
      // the file is being deleted. A cleanup error must never cause replay.
      detachRealtime(false);
      await removeRecording(upload);
      return transcript ? { status: 'transcribed', text: transcript } : empty;
    };

    // Stop must release every waiter even if the native receipt never comes.
    // The owner checks above also fence any later settlement of that request.
    let cancel!: () => void;
    const cancelled = new Promise<VoiceRuntimeActionResult>(resolve => { cancel = () => resolve(empty); });
    const result = Promise.race([finish(), cancelled]).then(value => current() ? value : empty);
    finishing.current = { result, cancel };
    try {
      return await result;
    } finally {
      if (current()) voiceSpoolUploadRef.current = null;
      if (finishing.current?.result === result) {
        finishing.current = null;
        setTranscribing(false);
        setSafeStopping(false);
        setRecordingContext(null);
        setActiveMicrophoneLabel(null);
      }
    }
  }, [recorder, removeRecording, transcribeManagedVoiceSpool]);

  const stopVoiceSpoolSafely = useCallback(() => {
    if (!voiceSpoolUploadRef.current) return;
    const generation = startupGenerationRef.current;
    void finishActiveRecording().then(result => {
      if (startupGenerationRef.current === generation) setAutomaticResult(result);
    });
  }, [finishActiveRecording]);

  useEffect(() => {
    voiceSpoolSafeStopHandlerRef.current = stopVoiceSpoolSafely;
    return () => {
      voiceSpoolSafeStopHandlerRef.current = () => {};
    };
  }, [stopVoiceSpoolSafely]);

  const clearRuntimeNotice = useCallback(() => setRuntimeNotice(null), []);
  const clearAutomaticResult = useCallback(() => setAutomaticResult(null), []);

  const toggleRecording = useCallback(async (): Promise<VoiceRuntimeActionResult> => {
    if (transcribing || whisperChecking || safeStopping || startInProgressRef.current || finishing.current) {
      return { status: 'error', code: 'busy' };
    }

    if (recorder.isRecording) {
      return finishActiveRecording();
    }

    const startupGeneration = startupGenerationRef.current + 1;
    startupGenerationRef.current = startupGeneration;
    startupAbortModeRef.current = 'active';
    const startupIsCurrent = () => startupGenerationRef.current === startupGeneration;
    const releaseStaleUpload = (upload: NativeVoiceSpoolUpload) => {
      const release = startupAbortModeRef.current === 'preserve'
        ? upload.preserveAcceptedAudio()
        : upload.cancel();
      void release.catch(() => {});
    };
    startInProgressRef.current = true;
    setStarting(true);
    try {
      const pendingVoiceSpoolId = pendingVoiceSpoolIdsRef.current[0];
      if (pendingVoiceSpoolId && !freshRecordingOnly) {
        const result = await transcribeManagedVoiceSpool(pendingVoiceSpoolId);
        return startupIsCurrent() ? result : { status: 'empty' };
      }

      const readinessError = await ensureSpeechProviderReadyForRecording();
      if (!startupIsCurrent()) return { status: 'empty' };
      if (readinessError) return readinessError;

      const appConfig = await api.getAppConfig(true);
      if (!startupIsCurrent()) return { status: 'empty' };
      const speechConfig = appConfig.speechToText;
      const realtime = isRealtimeTranscriptionConfig(speechConfig);
      const sampleRate = sttRuntimeCapabilities(speechConfig).sampleRateHz;
      const handleCaptureStateChange = (state: 'capturing' | 'interrupted') => {
        if (!startupIsCurrent()) return;
        if (state === 'interrupted') {
          setTransportState('buffering');
        } else {
          setTransportState(realtimeUploadErrorRef.current
            ? 'degraded'
            : realtime ? 'online' : 'local');
        }
      };
      const handleCaptureIssue = (state: 'interrupted' | 'disconnected') => {
        if (!startupIsCurrent()) return;
        setTransportState(state === 'disconnected' ? 'offline' : 'buffering');
        voiceSpoolSafeStopHandlerRef.current();
      };
      setRecordingContext({
        providerLabel: speechConfig?.model?.trim()
          || speechConfig?.provider?.trim()
          || (realtime ? 'Realtime STT' : 'Local STT'),
        language: speechConfig?.language?.trim() || null,
        realtime,
      });
      setActiveMicrophoneLabel(null);
      setTransportState(realtime ? 'buffering' : 'local');
      const upload = await startManagedVoiceSpool(
        sampleRate,
        () => { if (startupIsCurrent()) voiceSpoolSafeStopHandlerRef.current(); },
      );
      if (!startupIsCurrent()) {
        releaseStaleUpload(upload);
        return { status: 'empty' };
      }
      voiceSpoolUploadRef.current = upload;
      setRuntimeNotice(null);
      setAutomaticResult(null);
      setPartialTranscript('');

      if (realtime) {
        let sessionId: string | null = null;
        try {
          sessionId = await api.startRealtimeTranscription();
          if (!startupIsCurrent()) {
            if (voiceSpoolUploadRef.current === upload) voiceSpoolUploadRef.current = null;
            releaseStaleUpload(upload);
            void api.cancelRealtimeTranscription(sessionId);
            return { status: 'empty' };
          }
          realtimeSessionIdRef.current = sessionId;
          realtimeEventSequenceRef.current = 0;
          realtimeUploadQueueRef.current = new BoundedAudioUploadQueue(
            (chunk) => api.appendRealtimeTranscriptionAudio(sessionId!, chunk),
            {
              // The native session journals PCM before sending it. Batch a
              // brief IPC backlog instead of disabling live text after only
              // eight 20 ms frames. The shared byte budget still bounds memory;
              // sustained failure falls back to the separately retained spool.
              preserveAudio: true,
              onRejected: () => degradeRealtimeToSpool(true),
              onError: (error) => {
                if (!startupIsCurrent() || realtimeSessionIdRef.current !== sessionId) return;
                realtimeUploadErrorRef.current = error.message;
                degradeRealtimeToSpool(true);
              },
            },
          );
          realtimeUploadErrorRef.current = null;
          realtimeAcceptingAudioRef.current = true;
          setTransportState('online');
        } catch (error) {
          if (!startupIsCurrent()) {
            if (voiceSpoolUploadRef.current === upload) voiceSpoolUploadRef.current = null;
            releaseStaleUpload(upload);
            if (sessionId) void api.cancelRealtimeTranscription(sessionId);
            return { status: 'empty' };
          }
          realtimeUploadErrorRef.current = String(error);
          setTransportState('degraded');
          setRuntimeNotice('realtime_deferred');
        }
        try {
          await recorder.startRecording({
            targetSampleRate: sampleRate,
            echoCancellation: options.echoCancellation,
            onPcmChunk: (chunk) => {
              options.onCapturePcm?.(chunk, sampleRate);
              const accepted = upload.enqueue(chunk);
              if (sessionId) queueRealtimeAudio(sessionId, chunk);
              return accepted;
            },
            onCaptureIssue: handleCaptureIssue,
            onCaptureStateChange: handleCaptureStateChange,
            onCaptureReady: ({ label }) => setActiveMicrophoneLabel(label),
          });
          if (!startupIsCurrent()) {
            recorder.cancelRecording();
            if (realtimeSessionIdRef.current === sessionId) {
              realtimeSessionIdRef.current = null;
              realtimeEventSequenceRef.current = 0;
              realtimeUploadQueueRef.current?.cancel('Cancelled stale voice startup');
              realtimeUploadQueueRef.current = null;
              realtimeUploadErrorRef.current = null;
            }
            if (voiceSpoolUploadRef.current === upload) voiceSpoolUploadRef.current = null;
            releaseStaleUpload(upload);
            if (sessionId) void api.cancelRealtimeTranscription(sessionId);
            return { status: 'empty' };
          }
          void microphones.refresh();
        } catch (error) {
          if (realtimeSessionIdRef.current === sessionId) {
            realtimeSessionIdRef.current = null;
            realtimeEventSequenceRef.current = 0;
            realtimeUploadQueueRef.current?.cancel();
            realtimeUploadQueueRef.current = null;
            realtimeUploadErrorRef.current = null;
          }
          realtimeAcceptingAudioRef.current = false;
          if (voiceSpoolUploadRef.current === upload) voiceSpoolUploadRef.current = null;
          void upload.cancel();
          if (sessionId) void api.cancelRealtimeTranscription(sessionId);
          throw error;
        }
      } else {
        try {
          await recorder.startRecording({
            targetSampleRate: sampleRate,
            echoCancellation: options.echoCancellation,
            onPcmChunk: (chunk) => {options.onCapturePcm?.(chunk, sampleRate);return upload.enqueue(chunk);},
            onCaptureIssue: handleCaptureIssue,
            onCaptureStateChange: handleCaptureStateChange,
            onCaptureReady: ({ label }) => setActiveMicrophoneLabel(label),
          });
          if (!startupIsCurrent()) {
            recorder.cancelRecording();
            if (voiceSpoolUploadRef.current === upload) voiceSpoolUploadRef.current = null;
            releaseStaleUpload(upload);
            return { status: 'empty' };
          }
          void microphones.refresh();
        } catch (error) {
          if (voiceSpoolUploadRef.current === upload) voiceSpoolUploadRef.current = null;
          void upload.cancel();
          throw error;
        }
      }
      return { status: 'started' };
    } catch (error) {
      if (!startupIsCurrent()) return { status: 'empty' };
      setRecordingContext(null);
      setActiveMicrophoneLabel(null);
      setTransportState('local');
      return {
        status: 'error',
        code: isPermissionDeniedError(error) ? 'permission_denied' : 'recording_failed',
        message: String(error),
      };
    } finally {
      startInProgressRef.current = false;
      setStarting(false);
    }
  }, [
    recorder,
    degradeRealtimeToSpool,
    ensureSpeechProviderReadyForRecording,
    finishActiveRecording,
    freshRecordingOnly,
    options.echoCancellation,
    options.onCapturePcm,
    microphones,
    queueRealtimeAudio,
    safeStopping,
    transcribeManagedVoiceSpool,
    transcribing,
    whisperChecking,
  ]);

  const busy = transcribing || whisperChecking || safeStopping || starting;

  const discardPendingVoiceSpool = useCallback(async (): Promise<VoiceRuntimeActionResult> => {
    if (discardInProgressRef.current) return { status: 'error', code: 'busy' };
    const sessionId = pendingVoiceCleanupIdsRef.current[0]
      ?? pendingVoiceSpoolIdsRef.current[0];
    if (!sessionId) {
      setHasPendingVoiceSpool(false);
      return { status: 'empty' };
    }

    discardInProgressRef.current = true;
    setTranscribing(true);
    try {
      await api.cancelVoiceAudioSpool(sessionId);
      pendingVoiceSpoolIdsRef.current = forgetPendingVoiceSpool(
        pendingVoiceSpoolIdsRef.current,
        sessionId,
      );
      pendingVoiceCleanupIdsRef.current = forgetPendingVoiceSpool(
        pendingVoiceCleanupIdsRef.current,
        sessionId,
      );
      setHasPendingVoiceSpool(
        pendingVoiceSpoolIdsRef.current.length > 0
          || pendingVoiceCleanupIdsRef.current.length > 0,
      );
      return { status: 'empty' };
    } catch (error) {
      pendingVoiceSpoolIdsRef.current = forgetPendingVoiceSpool(
        pendingVoiceSpoolIdsRef.current,
        sessionId,
      );
      pendingVoiceCleanupIdsRef.current = queuePendingVoiceSpool(
        pendingVoiceCleanupIdsRef.current,
        sessionId,
      );
      setHasPendingVoiceSpool(true);
      setRuntimeNotice('voice_cleanup_pending');
      return {
        status: 'error',
        code: 'voice_cleanup_pending',
        message: String(error),
      };
    } finally {
      discardInProgressRef.current = false;
      setTranscribing(false);
    }
  }, []);

  const cancelRecording = useCallback(() => {
    startupAbortModeRef.current = 'cancel';
    startupGenerationRef.current += 1;
    finishing.current?.cancel();
    recorder.cancelRecording();
    const sessionId = realtimeSessionIdRef.current;
    realtimeSessionIdRef.current = null;
    realtimeEventSequenceRef.current = 0;
    realtimeAcceptingAudioRef.current = false;
    realtimeUploadQueueRef.current?.cancel();
    realtimeUploadQueueRef.current = null;
    realtimeUploadErrorRef.current = null;
    setRuntimeNotice(null);
    setAutomaticResult(null);
    setPartialTranscript('');
    setRecordingContext(null);
    setActiveMicrophoneLabel(null);
    setTransportState('local');
    if (sessionId) void api.cancelRealtimeTranscription(sessionId);
    const voiceSpool = voiceSpoolUploadRef.current;
    voiceSpoolUploadRef.current = null;
    if (voiceSpool) void removeRecording(voiceSpool);
  }, [recorder, removeRecording]);

  const toggleRecordingPause = useCallback(async (): Promise<VoiceRuntimeActionResult> => {
    if (!recorder.isRecording || transcribing || safeStopping) {
      return { status: 'error', code: 'busy' };
    }
    try {
      if (recorder.isPaused) await recorder.resumeRecording();
      else await recorder.pauseRecording();
      return { status: 'started' };
    } catch (error) {
      return {
        status: 'error',
        code: 'recording_failed',
        message: String(error),
      };
    }
  }, [recorder, safeStopping, transcribing]);

  const recordingDockVisible = recordingContext !== null
    && (recorder.isRecording || safeStopping || transcribing);
  const hasRetryableVoiceSpool = pendingVoiceSpoolIdsRef.current.length > 0;

  return useMemo(
    () => ({
      microphones,
      recorder,
      whisper: {
        modelExists: whisperModelExists,
        checking: whisperChecking,
        downloading: whisperDownloading,
        refresh: refreshWhisperReadiness,
        reset: resetWhisperReadiness,
        download: downloadWhisperModel,
        deleteModel: deleteWhisperModel,
      },
      isRecording: recorder.isRecording,
      isPaused: recorder.isPaused,
      captureState: recorder.captureState,
      isTranscribing: transcribing,
      busy,
      recordingDockVisible,
      recordingDuration: recorder.recordingDuration,
      transportState,
      recordingContext,
      activeMicrophoneLabel,
      partialTranscript,
      runtimeNotice,
      automaticResult,
      hasPendingVoiceSpool,
      hasRetryableVoiceSpool,
      clearRuntimeNotice,
      clearAutomaticResult,
      analyser: recorder.analyser,
      toggleRecording,
      finishActiveRecording,
      toggleRecordingPause,
      cancelRecording,
      discardPendingVoiceSpool,
      formatDuration: formatRecordingDuration,
    }),
    [
      busy,
      activeMicrophoneLabel,
      cancelRecording,
      discardPendingVoiceSpool,
      deleteWhisperModel,
      downloadWhisperModel,
      microphones,
      hasPendingVoiceSpool,
      hasRetryableVoiceSpool,
      partialTranscript,
      runtimeNotice,
      automaticResult,
      clearAutomaticResult,
      clearRuntimeNotice,
      recorder,
      recordingContext,
      recordingDockVisible,
      refreshWhisperReadiness,
      resetWhisperReadiness,
      toggleRecording,
      finishActiveRecording,
      toggleRecordingPause,
      transcribing,
      transportState,
      whisperChecking,
      whisperDownloading,
      whisperModelExists,
    ],
  );
}
