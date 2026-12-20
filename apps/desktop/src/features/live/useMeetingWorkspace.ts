import { useCallback, useEffect, useRef, useState } from 'react';
import { meetingAudioChanged } from './meetingAudio';
import { type LiveTransport, type PhoneCapture, type PhoneMeetingState, type StartLiveRequest } from './liveTransport';
import { useLiveSession } from './useLiveSession';

// Only the standalone microphone route belongs to the Android service. Camera,
// observation, paired and duplex sessions retain their own lifecycle.
export function useMeetingWorkspace(transport: LiveTransport) {
  const live = useLiveSession(transport);
  const {setError, setSnapshot} = live;
  const phone = transport.phoneMeetings;
  const [speech, setSpeech] = useState<boolean>();
  const [capture, setCapture] = useState<PhoneCapture>();
  const fastCaptions = useRef(false);
  fastCaptions.current = Boolean(capture && !capture.localOnly && !capture.muted && !capture.disconnected);
  const [starting, setStarting] = useState(false);
  const [checking, setChecking] = useState(!!phone);
  const [closing, setClosing] = useState(false);
  const current = useRef<string | undefined>(undefined);
  const visible = useRef(live.snapshot);
  visible.current = live.snapshot;
  const version = useRef(0);
  const pending = useRef(false);
  const opening = useRef<string | undefined>(undefined);
  const mounted = useRef(false);
  const apply = useCallback(async (state: PhoneMeetingState, request: number) => {
    if (!mounted.current || request !== version.current) return;
    const {capture: next, snapshot} = state;
    if (next.finished) {
      // Only a terminal read crosses the full journal barrier.
      if (current.current && current.current !== next.id) return;
      if (!next.localOnly) {
        try {
          const record = await transport.load(next.id);
          if (!mounted.current || request !== version.current) return;
          setSnapshot(record.snapshot);
        } catch (reason) {
          if (!mounted.current || request !== version.current) return;
          setSnapshot(null);
          setError(String(reason));
        }
      }
      current.current = undefined;
      setCapture(undefined);
      setClosing(false);
      if (next.error) setError(next.error);
      void phone?.acknowledge(next.id).catch(() => {});
      meetingAudioChanged.dispatchEvent(new Event('change'));
      return;
    }
    current.current = next.id;
    setCapture(next);
    if (next.error) setError(next.error);
    if (snapshot) setSnapshot(old => {
      if (old?.id !== snapshot.id) return snapshot;
      if (old.sequence > snapshot.sequence) return old;
      if ((old.meeting?.notes.revision ?? 0) > (snapshot.meeting?.notes.revision ?? 0)) {
        return {...snapshot, meeting:old.meeting};
      }
      return snapshot;
    });
  }, [phone, setError, setSnapshot, transport]);

  const sync = useCallback(async () => {
    if (!phone || pending.current || document.hidden) return;
    const request = version.current;
    try {
      const seen = visible.current?.id === current.current ? visible.current : null;
      const state = await phone.status(current.current, seen?.sequence, seen?.meeting?.notes.revision);
      if (request !== version.current || !mounted.current) return;
      if (state) await apply(state, request);
      else if (current.current) {
        current.current = undefined;
        setSnapshot(null);
        setClosing(false);
        setCapture(undefined);
        meetingAudioChanged.dispatchEvent(new Event('change'));
      }
    } catch (e) {
      if (mounted.current && request === version.current) setError(String(e));
    } finally { if (mounted.current) setChecking(false); }
  }, [phone, apply, setSnapshot, setError]);

  useEffect(() => {
    mounted.current = true;
    if (!phone) return;
    let disposed = false;
    void phone.speech().then(ready => { if (!disposed) setSpeech(ready); })
      .catch(() => { if (!disposed) setSpeech(false); });
    let timer: ReturnType<typeof setTimeout>;
    let reading = false;
    const poll = async () => {
      clearTimeout(timer);
      if (reading || disposed || document.hidden) return;
      reading = true;
      await sync();
      reading = false;
      if (!disposed && !document.hidden && current.current) {
        // The Android service owns the microphone. Its revision-aware read
        // omits unchanged transcripts. Only visible captions need a fast poll.
        timer = setTimeout(poll, fastCaptions.current ? 200 : 750);
      }
    };
    void poll();
    document.addEventListener('visibilitychange', poll);
    return () => {
      disposed = true; mounted.current = false; version.current++;
      if (opening.current) {
        void phone.activate(opening.current, false).catch(() => {});
        opening.current = undefined;
      }
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', poll);
    };
  }, [phone, sync, capture?.id]);

  async function begin(request: StartLiveRequest | null, keep: boolean) {
    if (!phone || current.current || pending.current || checking) return;
    const token = ++version.current;
    pending.current = true;
    const requestId = opening.current = crypto.randomUUID();
    setStarting(true); setError(''); setSnapshot(null);
    try {
      const opened = await phone.start(request, keep, requestId);
      const accept = opening.current === requestId && mounted.current && token === version.current;
      await phone.activate(requestId, accept);
      if (!accept || opening.current !== requestId) {
        const stopped = await phone.stop(opened.capture.id);
        if (stopped) await apply(stopped, token);
      } else {
        await apply(opened, token);
      }
    }
    catch (e) {
      if (opening.current === requestId && mounted.current && token === version.current) setError(String(e));
    } finally {
      opening.current = undefined;
      pending.current = false;
      if (mounted.current) setStarting(false);
    }
  }

  async function stop() {
    const id = current.current;
    if (phone && !id && pending.current) {
      const requestId = opening.current;
      opening.current = undefined;
      if (requestId) await phone.activate(requestId, false).catch(() => {});
      return;
    }
    if (!phone || !id) return live.stop();
    if (pending.current) return;
    const token = ++version.current;
    pending.current = true;
    setClosing(true);
    try {
      const state = await phone.stop(id);
      if (state) await apply(state, token);
    } catch (e) {
      if (mounted.current && token === version.current) setError(String(e));
    } finally {
      pending.current = false;
      if (mounted.current) setClosing(false);
    }
  }

  const mute = async (value: boolean) => {
    const id = current.current;
    if (!phone || !id) return live.setMicrophoneMuted(value);
    const token = ++version.current;
    try {
      await phone.mute(id, value);
      if (token === version.current && mounted.current) await sync();
    } catch (e) { if (token === version.current && mounted.current) setError(String(e)); }
  };

  return {
    ...live, capture, speech, checking, starting,
    closing: closing || live.finalizing || !!capture?.stopping,
    active: live.active || !!capture || starting,
    busy: live.busy || starting || closing || !!capture?.stopping,
    muted: capture?.muted ?? live.muted,
    localOnly: capture?.localOnly ?? live.localOnly,
    reconnecting: capture?.disconnected ?? live.reconnecting,
    setMicrophoneMuted: mute,
    audioState: capture ? {
      enabled: capture.keepAudio, seconds:capture.samples / capture.sampleRate,
      gaps:capture.gaps, captionGaps:capture.captionGaps, saving:capture.stopping, error:null,
    } : live.audioState,
    startLocalRecording: () => phone ? begin(null, true) : live.startLocalRecording(),
    start: (...args: Parameters<typeof live.start>) => {
      const [request, source, , keep] = args;
      return phone && request.meeting && request.microphone && source === 'none'
        ? begin(request, !!keep) : live.start(...args);
    },
    stop,
  };
}
