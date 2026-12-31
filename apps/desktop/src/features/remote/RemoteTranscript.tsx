import { WindowedRows } from '../../components/WindowedRows';
import { UserMarkdown } from '../../components/chat/UserMessageText';
import { memo, useMemo, useState } from 'react';
import { ArrowDown, CornerDownRight, CircleStop, Volume2, Copy, Check, Pencil, RotateCcw } from 'lucide-react';
import { StreamingMarkdown } from '../../components/chat/StreamingMarkdown';
import { useTranslation } from '../../i18n';
import { stripFollowupBlocks } from '../../lib/followupSuggestions';
import { remoteButton } from './remoteUi';
import { RemoteRunTimeline, type RemoteTimelineItem } from './RemoteRunTimeline';
import { completeReplayText, remoteCharacterCount } from './remoteHistory';
import { readAdvisorReview } from '../../lib/streaming/taskTimeline';
import { MessageImage, type MessageAttachmentSummary, type LoadMessageAttachment } from '../../components/chat/MessageImage';

export interface ChatMessage {
  id: string;
  role: string;
  content: string;
  totalChars: number;
  sortOrder: number;
  intermediate?: boolean;
  continuesTurn?: boolean;
  steering?: boolean;
  precedingUserId?: string;
  advisorReviews?: unknown[];
  toolCalls?: Array<{ id: string; name: string }>;
  thinking?: string;
  thinkingTotalChars?: number;
  attachments?: MessageAttachmentSummary[];
}

// A live answer shares a turn with its prompt. Keep pagination and speech
// callbacks stable so its tokens don't recount the prompt's Unicode text.
const RemoteChatMessage = memo(function RemoteChatMessage({
  readWhole, onRetry, onReuse, message, more, speak, speaking, answerRef, loadAttachment,
}: Pick<RemoteTranscriptProps, 'readWhole' | 'onReuse' | 'more' | 'speak' | 'answerRef' | 'loadAttachment'> & {
  onRetry?: () => void;
  message: ChatMessage;
  speaking: boolean;
}) {
  const { t } = useTranslation();
  const [copyState, setCopyState] = useState('');
  const attachments = !!message.attachments?.length && <div className="mb-2 flex max-w-full flex-wrap gap-2">{message.attachments.map(attachment =>
      attachment.mediaType?.startsWith('image/') && loadAttachment
        ? <MessageImage key={attachment.index} messageId={message.id} attachment={attachment} load={loadAttachment} />
        : <span key={attachment.index} className="rounded border border-border p-2 text-xs">{attachment.originalName}</span>,
    )}</div>;
  const partial = remoteCharacterCount(message.content) < message.totalChars;
  if (message.steering) return <article data-message-id={message.id} className="remote-steering flex items-start gap-2 rounded-lg border-l-2 border-accent bg-surface-1 px-3 py-2" aria-label={t('chat.steeringMessage')}>
    <CornerDownRight size={16} className="mt-0.5 shrink-0 text-accent" aria-hidden="true"/>
    <div className="min-w-0"><small className="text-accent">{t('chat.steeringLabel')}</small><UserMarkdown text={message.content} />{attachments}
      {partial && <button className={remoteButton} onClick={() => more(message)}>{t('remote.moreText')}</button>}
    </div>
  </article>;
  const isUser = message.role === 'user';
  const body = <>
    <p className={isUser ? 'sr-only' : 'mb-3 text-xs font-semibold text-text-tertiary'}>{isUser ? t('remote.you') : 'Nexa'}</p>
    {attachments}
    {isUser ? <UserMarkdown text={message.content} />
      : <StreamingMarkdown content={stripFollowupBlocks(message.content)} isStreaming={false} partial={partial} reduceMotion />}
    {partial && <button className={`${remoteButton} mt-3`} onClick={() => more(message)}>
      <ArrowDown size={14} />{t('remote.moreText')}
    </button>}
  </>;
  const canCopy = !!message.content && (!partial || !!readWhole);
  const actions = <>
    {canCopy && <><button type="button" disabled={copyState === 'loading'} className="mobile-read-aloud" aria-label={t('citation.copy')} onClick={async () => {
      try { setCopyState('loading'); await navigator.clipboard.writeText(partial && readWhole ? await readWhole(message) : message.content); setCopyState('ok'); }
      catch { setCopyState('error'); }
    }}>{copyState === 'ok' ? <Check size={16}/> : <Copy size={16}/>}</button>
      {copyState === 'error' && <span role="status">{t('common.error')}</span>}
      {onReuse && !partial && isUser && <button type="button" className="mobile-read-aloud" aria-label={t('chat.editDraft')} onClick={() => onReuse(message.content)}><Pencil size={16}/></button>}</>}
    {onRetry && <button className="mobile-read-aloud" aria-label={t('chat.retry')} onClick={onRetry}><RotateCcw size={16}/></button>}
    {message.role === 'assistant' && speak && <button className="mobile-read-aloud" aria-label={t(speaking ? 'remote.stopReading' : 'remote.readAloud')} onClick={() => speak(message)}>{speaking ? <CircleStop size={16}/> : <Volume2 size={16}/>}</button>}
  </>;
  return <article ref={answerRef} data-message-id={message.id} className={`remote-message ${isUser ? 'remote-message-user' : 'remote-answer'}`}>
    {isUser ? <><div className="remote-user-bubble">{body}</div>
      {canCopy && <div className="remote-user-actions">{actions}</div>}</> : <>{body}{actions}</>}
  </article>;
});

interface PhoneTurn {
  key: string;
  promptId?: string;
  visible: ChatMessage[];
  activityIndex?: number;
  activity: RemoteTimelineItem[];
}

interface RemoteTranscriptProps {
  readWhole?: (message: ChatMessage) => Promise<string>;
  onRetry?: (text: string) => void;
  onReuse?: (text: string) => void;
  focusMessageId?: string | null;
  pinnedPromptId?: string | null;
  messages: ChatMessage[]; timeline: RemoteTimelineItem[]; running: boolean; finalMessageId: string | null;
  runId: string | null; runUserId: string | null; more: (message: ChatMessage, channel?: 'content' | 'thinking') => void;
  speak?: (message: ChatMessage) => void; speakingId: string | null; answerRef?: (node: HTMLElement | null) => void;
  loadAttachment?: LoadMessageAttachment;
}

const EMPTY_TIMELINE: RemoteTimelineItem[] = [];
const LIVE_TURN: PhoneTurn = { key: 'live', visible: [], activity: [] };
const turnKey = (turn: PhoneTurn) => turn.key;

const RemoteTranscriptTurn = memo(function RemoteTranscriptTurn({ readWhole, onRetry, onReuse, turn, timeline, running, finalMessageId, runId, more, speak, speakingId, answerRef, loadAttachment }: Omit<RemoteTranscriptProps, 'messages' | 'runUserId'> & { turn: PhoneTurn }) {
  const finalIndex = turn.visible.findIndex(message => message.id === finalMessageId);
  const split = turn.activityIndex ?? (finalIndex >= 0 ? finalIndex : turn.visible.length);
  const renderMessage = (message: ChatMessage) => {
    const last = timeline[timeline.length - 1];
    const replay = message.id === finalMessageId && last?.kind === 'answer'
      && completeReplayText(message.content, message.totalChars, last.text);
    const displayed = replay ? { ...message, content: replay } : message;
    const prompt = onRetry && message.role === 'assistant' && message === turn.visible[turn.visible.length - 1]
      ? turn.visible.find(item => item.id === turn.promptId && item.role === 'user') : undefined;
    const retry = onRetry && prompt && !prompt.attachments?.length && remoteCharacterCount(prompt.content) === prompt.totalChars
      ? () => onRetry(prompt.content) : undefined;
    return <RemoteChatMessage readWhole={readWhole} onRetry={retry} onReuse={onReuse} key={message.id} message={displayed} more={more}
      loadAttachment={loadAttachment}
      answerRef={message.id === finalMessageId ? answerRef : undefined}
      speak={speak} speaking={speakingId === message.id}/>;
  };
  return <div className="remote-transcript">
    {turn.visible.slice(0, split).map(renderMessage)}
    {(turn.activity.length > 0 || timeline.length > 0) ?
      <RemoteRunTimeline key={runId ?? turn.key} saved={turn.activity} live={timeline}
        running={running} finalText={turn.visible[finalIndex]?.content}>
        {turn.visible.slice(split).map(renderMessage)}
      </RemoteRunTimeline> : turn.visible.slice(split).map(renderMessage)}
  </div>;
});

export const RemoteTranscript = memo(function RemoteTranscript({ readWhole, onRetry, onReuse, messages, focusMessageId, pinnedPromptId, timeline, running, finalMessageId, runUserId, runId, more, speak, speakingId, answerRef, loadAttachment }: RemoteTranscriptProps) {
  // Streaming updates only invalidate the live turn. Loaded history keeps its
  // grouping, pagination callbacks and rendered subtrees until history changes.
  const turns = useMemo(() => {
    const turns: PhoneTurn[] = [];
    let turn: PhoneTurn | undefined;
    for (const message of messages) {
      // A user prompt or a new response after a visible final starts a boundary,
      // including when an older history page starts part-way through a turn.
      if (!turn || (message.role === 'user' && !message.continuesTurn)
        || (!turn.promptId && turn.visible[0]?.role === 'assistant' && !message.continuesTurn)) {
        const promptId = message.role === 'user' && !message.continuesTurn ? message.id : message.precedingUserId;
        turn = { key: promptId ?? message.id, promptId, visible: [], activity: [] };
        turns.push(turn);
      }
      if (message.role === 'user') {
        turn.visible.push(message);
        if (turn.promptId === message.id && !message.steering && Array.isArray(message.advisorReviews)) {
          const seen = new Set<string>();
          for (const snapshot of message.advisorReviews) {
            const review = readAdvisorReview(snapshot);
            if (!review || seen.has(review.reviewId)) continue;
            seen.add(review.reviewId);
            turn.activity.push({ id: 'review:' + review.reviewId, kind: 'advisorReview', review, sequence: message.sortOrder });
          }
        }
        continue;
      }
      const intermediate = message.intermediate && message.id !== finalMessageId && message.id !== focusMessageId;
      for (const channel of ['thinking', 'content'] as const) {
        const text = message[channel];
        if (!text || (channel === 'content' && !intermediate)) continue;
        const length = channel === 'thinking' ? message.thinkingTotalChars : message.totalChars;
        turn.activity.push({ id: message.id + ':' + channel, sequence: message.sortOrder,
          kind: channel === 'thinking' ? 'thinking' : 'answer', text, totalChars: length,
          onMore: length && remoteCharacterCount(text) < length ? () => more(message, channel) : undefined });
      }
      for (const call of message.toolCalls ?? []) {
        turn.activity.push({ id: 'tool:' + call.id, sequence: message.sortOrder, kind: 'tool',
          tool: { toolName: call.name, status: 'recorded' } });
      }
      if (turn.activity.length && turn.activityIndex === undefined) turn.activityIndex = turn.visible.length;
      if (!intermediate && message.content) turn.visible.push(message);
    }
    return turns;
  }, [messages, focusMessageId, finalMessageId, more]);

  // Old peers do not send a user anchor. Attach their replay only to a
  // known final or the last open turn, never to an unrelated prior answer.
  const lastTurn = turns[turns.length - 1];
  const hasTimeline = timeline.length > 0;
  const { displayedTurns, liveTurn, anchorIndex } = useMemo(() => {
    let liveTurn = finalMessageId ? turns.find(item => item.visible.some(message => message.id === finalMessageId)) : undefined;
    if (!liveTurn && runUserId) liveTurn = turns.find(item => item.promptId === runUserId || item.visible.some(message => message.id === runUserId));
    if (!liveTurn && !runUserId && !lastTurn?.visible.some(message => message.role === 'assistant')) liveTurn = lastTurn;
    if (!liveTurn && hasTimeline) liveTurn = LIVE_TURN;
    const displayedTurns = liveTurn === LIVE_TURN ? [...turns, LIVE_TURN] : turns;
    const anchorIndex = focusMessageId ? displayedTurns.findIndex(turn => turn.visible.some(message => message.id === focusMessageId))
      : liveTurn ? displayedTurns.indexOf(liveTurn) : undefined;
    return { displayedTurns, liveTurn, anchorIndex };
  }, [turns, lastTurn, finalMessageId, runUserId, hasTimeline, focusMessageId]);
  // A ruler jump only needs its prompt mounted. Unlike a search hit, it never
  // promotes an intermediate answer or invalidates every measured history row.
  const pinnedIndex = pinnedPromptId ? displayedTurns.findIndex(turn => turn.promptId === pinnedPromptId) : anchorIndex;
  return <WindowedRows rows={displayedTurns} rowKey={turnKey} estimate={240} gap={16} pinnedIndex={pinnedIndex}>{item => {
    const live = item === liveTurn;
    return <RemoteTranscriptTurn readWhole={readWhole} onRetry={item === lastTurn && !running ? onRetry : undefined} onReuse={onReuse} key={item.key} turn={item} timeline={live ? timeline : EMPTY_TIMELINE}
      runId={live ? runId : null} running={live && running} finalMessageId={finalMessageId}
      more={more} speak={speak} speakingId={speakingId} answerRef={answerRef} loadAttachment={loadAttachment}/>;
  }}</WindowedRows>;
});
