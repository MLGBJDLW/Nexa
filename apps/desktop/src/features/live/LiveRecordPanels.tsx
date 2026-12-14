import { MeetingTranscript, stamp, type MeetingEditor } from './MeetingTranscript';
import { memo, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Activity, FileText, Maximize2, Mic, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { StreamingMarkdown } from '../../components/chat/StreamingMarkdown';
import { observeScrollFollow } from '../../lib/scrollFollow';
import type { LiveEntry, LiveSnapshot, MeetingResult } from './liveTransport';
import { CopyTextButton } from '../../components/ui/CopyTextButton';

const EntryPanel = memo(function EntryPanel({ entries, speech, conversation = false, heading }: { entries: LiveEntry[]; heading?: string; speech: boolean; conversation?: boolean }) {
  const { t } = useTranslation();
  const [limit, setLimit] = useState(60);
  const title = heading || t(speech ? 'live.transcriptTitle' : conversation ? 'live.replies' : 'live.observation');
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  useEffect(() => {
    if (!scroller.current || !content.current) return;
    return observeScrollFollow(scroller.current, content.current, following, () => {});
  }, []);
  return <section className="min-w-0 overflow-hidden rounded-xl border border-border bg-surface-1/60" data-testid={speech ? 'live-speech-panel' : 'live-observation-panel'}>
    <header className="flex items-center gap-2 border-b border-border px-4 py-3 text-sm font-medium">
      {speech ? <Mic size={15} className="text-accent" /> : <Activity size={15} className="text-accent" />}
      <h2>{title}</h2>
      <span className="ml-auto text-xs tabular-nums text-text-tertiary">{entries.length}</span>
      <CopyTextButton text={entries.map(entry => `[${Math.floor(entry.atMs / 60000)}:${String(Math.floor(entry.atMs / 1000) % 60).padStart(2, '0')}${entry.complete ? '' : ` · ${t('live.partial')}`}] ${entry.text}`).join('\n\n')} label={`${t('citation.copy')} · ${title}`} />
    </header>
    {speech && <p className="px-4 pt-3 text-xs text-text-tertiary">{t('live.speakerUnavailable')}</p>}
    <div ref={scroller} className="max-h-80 min-h-28 overflow-y-auto p-4 [overflow-anchor:none] [scrollbar-width:thin]" aria-live="polite" aria-relevant="additions text">
      <div ref={content} className="space-y-4">
        {!entries.length && <p className="py-5 text-sm text-text-tertiary">{t(speech ? 'live.speechEmpty' : 'live.observationEmpty')}</p>}
        {entries.length > limit && <button type="button" className="w-full rounded-lg border border-border p-2 text-xs" onClick={() => setLimit(n => n + 60)}>{t('live.earlier')} · {entries.length-limit}</button>}
        {entries.slice(-limit).map(entry => <article key={entry.id} className="grid grid-cols-[42px_minmax(0,1fr)] gap-3">
          <time className="pt-0.5 text-xs tabular-nums text-text-tertiary">{Math.floor(entry.atMs / 60000)}:{String(Math.floor(entry.atMs / 1000) % 60).padStart(2, '0')}</time>
          <div className="min-w-0">
            <div className="float-right"><CopyTextButton text={entry.text} label={`${t('citation.copy')} · ${Math.floor(entry.atMs / 1000)}s`} /></div>
            {!entry.complete && <span className="mb-1 block text-[11px] text-text-tertiary">{t('live.partial')}</span>}
            <p className="whitespace-pre-wrap break-words text-sm leading-relaxed">{entry.text}</p>
          </div>
        </article>)}
      </div>
    </div>
  </section>;
});

const RunningNotes = memo(function RunningNotes({ result }: {result?: MeetingResult}) {
  const {t} = useTranslation();
  const [cleared, setCleared] = useState<number>();
  const text = result?.atMs === cleared ? '' : result?.text ?? '';
  return <section data-testid="live-observation-panel" className="min-w-0 overflow-hidden rounded-xl border border-border bg-surface-1/60">
    <header className="flex flex-wrap items-center gap-2 border-b border-border px-4 py-3 text-sm font-medium">
      <Activity size={15} className="text-accent"/><h2 className="mr-auto">{t('live.liveResults')}</h2>
      {text && result && <><time className="text-xs tabular-nums text-text-tertiary">{stamp(result.atMs)}</time>
        <CopyTextButton text={text} label={t('citation.copy') + ' · ' + t('live.liveResults')}/>
        <button type="button" className="rounded-lg p-2 text-text-secondary hover:bg-surface-2" aria-label={t('common.close')} onClick={() => setCleared(result.atMs)}><X size={15}/></button></>}
      {!text && result && <button type="button" className="p-2 text-xs text-accent" onClick={() => setCleared(undefined)}>{t('common.undo')}</button>}
    </header>
    <div aria-live="polite" className="max-h-[55dvh] min-h-28 overflow-y-auto break-words p-4 text-sm leading-relaxed">
      {text ? <StreamingMarkdown content={text} isStreaming={false} reduceMotion/> : <p className="text-xs text-text-tertiary">{t('live.rollingHint')}</p>}
    </div>
  </section>;
});

export function LiveRecordPanels({ snapshot, summary, controls, summarizing, editor, active }: {
  editor?: MeetingEditor; active?: boolean;
  snapshot: LiveSnapshot | null; summary: string; controls: ReactNode; summarizing: boolean;
}) {
  const { t } = useTranslation();
  const dialog = useRef<HTMLDialogElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [results, setResults] = useState<boolean>();
  useEffect(() => setResults(undefined), [snapshot?.id, active]);
  // Metrics and recording progress change more often than the transcript.
  const { speech, observations, notices } = useMemo(() => {
    const speech: LiveEntry[] = [];
    const observations: LiveEntry[] = [];
    const notices: LiveEntry[] = [];
    for (const entry of snapshot?.entries ?? []) {
      if (entry.role === 'user') { if (entry.text.trim() || snapshot?.meeting?.notes.edits[entry.id]?.text) speech.push(entry); }
      else if (entry.role === 'notice') notices.push(entry);
      else observations.push(entry);
    }
    return { speech, observations, notices };
  }, [snapshot?.entries, snapshot?.meeting?.notes]);
  const meeting = snapshot?.meeting;
  const showResults = results ?? (active && meeting?.skill === 'translate');
  const title = meeting ? t(('live.' + meeting.skill) as 'live.minutes' | 'live.actions' | 'live.questions' | 'live.translate') : t('live.summaryTitle');
  const result = snapshot?.meetingResult;
  const relevant = result && (!active || (result.skill === meeting?.skill && result.language === meeting.language));
  const rolling = meeting && meeting.skill !== 'translate' && (active || relevant);
  const analysis = <>
    {(rolling || (!active && result)) && <RunningNotes key={snapshot?.id} result={relevant ? result : undefined}/>}
    {(!rolling || (!active && observations.length > 0)) &&
      <EntryPanel key={snapshot?.id + ':observations'} entries={observations} speech={false} conversation={snapshot?.voiceConversation} heading={meeting ? t('live.liveResults') : undefined}/>}
  </>;
  const summaryContent = summary
    ? <StreamingMarkdown content={summary} isStreaming={false} reduceMotion />
    : <p className="text-sm leading-relaxed text-text-tertiary">{t(summarizing ? 'live.summaryWorking' : meeting ? 'live.meetingResultHint' : 'live.summaryEmpty')}</p>;
  return <div className="grid min-w-0 items-start gap-4 xl:grid-cols-[minmax(0,1fr)_minmax(280px,0.9fr)]" data-testid="live-record-panels">
    {meeting && <div className="grid grid-cols-2 gap-1 rounded-xl border border-border bg-surface-1 p-1 xl:hidden" role="group" aria-label={t('live.meeting')}>
      {[false,true].map(value => <button key={String(value)} type="button" aria-pressed={value === showResults} onClick={() => setResults(value)}
        className={'min-h-11 rounded-lg px-1 text-sm font-medium ' + (value === showResults ? 'bg-accent/10 text-accent' : 'text-text-secondary')}>
        {t(!value ? 'live.transcriptTitle' : active ? 'live.liveResults' : 'live.summaryTitle')}
      </button>)}
    </div>}
    <div className={'min-w-0 space-y-4' + (meeting && showResults ? ' hidden xl:block' : '')}>
      {editor ? <MeetingTranscript key={snapshot?.id} entries={speech} editor={editor}/> : <EntryPanel key={`${snapshot?.id}:speech`} entries={speech} speech />}
      {(!meeting || !active) && analysis}
      {notices.length > 0 && <details className="rounded-xl border border-border px-4 py-3 text-xs text-text-tertiary"><summary className="cursor-pointer">{t('live.captureStatus')} · {notices.length}</summary><div className="mt-3 space-y-2">{notices.map(entry => <p key={entry.id}>{entry.text}</p>)}</div></details>}
      {Boolean(snapshot?.metrics.omittedEntries) && <p className="text-xs text-text-tertiary">{t('live.omitted')}: {snapshot?.metrics.omittedEntries}</p>}
    </div>
    <div className={'min-w-0 xl:contents' + (meeting && !showResults ? ' hidden' : '')}>
    {meeting && active ? analysis : <section className="min-w-0 rounded-xl border border-border bg-surface-1/60 xl:sticky xl:top-4" data-testid="live-summary-panel">
      <header className="flex items-center gap-2 border-b border-border px-4 py-3 text-sm font-medium"><FileText size={15} className="text-accent" /><h2 className="mr-auto">{title}</h2><CopyTextButton text={summary} disabled={summarizing} label={`${t('citation.copy')} · ${title}`} /><button type="button" className="ml-auto rounded p-1.5 text-text-tertiary hover:bg-surface-2 hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent" aria-label={t('live.expandSummary')} onClick={() => { dialog.current?.showModal(); setExpanded(true); }}><Maximize2 size={15} /></button></header>
      <div className="space-y-4 p-4">{controls}<div className="max-h-[55vh] overflow-y-auto break-words text-sm" data-testid="live-summary" aria-busy={summarizing}>{summaryContent}</div></div>
    </section>}
    </div>
    <dialog ref={dialog} onClose={event => { if (!event.currentTarget.open) setExpanded(false); }} aria-labelledby="live-summary-dialog-title" className="m-auto max-h-[85dvh] w-[min(900px,calc(100vw-2rem))] rounded-2xl border border-border bg-surface-1 p-0 text-text-primary shadow-xl backdrop:bg-black/45" data-testid="live-summary-dialog">
      <header className="flex flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-4"><h2 id="live-summary-dialog-title" className="text-lg font-semibold">{title}</h2><CopyTextButton text={summary} disabled={summarizing} label={`${t('citation.copy')} · ${title}`} /><button type="button" className="rounded p-2 hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent" aria-label={t('common.close')} onClick={() => dialog.current?.close()}><X size={18} /></button></header>
      <div className="max-h-[calc(85dvh-80px)] overflow-y-auto break-words p-6 leading-relaxed" aria-busy={summarizing}>{expanded && summaryContent}</div>
    </dialog>
  </div>;
}
