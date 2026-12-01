import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useNavigate } from 'react-router';
import { Button } from '../../components/ui/Button';
import { useTranslation } from '../../i18n';
import type { EvidenceRef } from '../../types/evidence';
import { getEvidenceContext } from '../../lib/api';
import { useFilePreview } from '../preview/filePreviewContext';
import { PracticeConnection, usePracticeRevision } from './PracticeConnection';
import { RehearsalComparisonPicker } from './RehearsalComparisonPicker';
import { evidenceLocationLabel } from '../../lib/evidenceLocation';

interface Question {
  question: string;
  quote: string;
  comparisonQuote?: string;
}
interface Feedback {
  evidence: string;
  scope: string;
  uncertainty: string;
}
interface Props {
  reference: EvidenceRef;
  onClose: () => void;
}

export function EvidenceRehearsal(props: Props) {
  const { t } = useTranslation();
  const rev = usePracticeRevision();
  const [open, setOpen] = useState(false);
  return (
    <details
      onToggle={(e) => setOpen(e.currentTarget.open)}
      className="rounded-md border border-border p-2 text-sm"
    >
      <summary className="cursor-pointer font-medium">{t('practice.rehearse')}</summary>
      {open && <RehearsalRound key={rev} {...props} />}
    </details>
  );
}

function RehearsalRound({ reference, onClose }: Props) {
  const { t, locale } = useTranslation();
  const navigate = useNavigate();
  const { loadEvidenceContext = getEvidenceContext, openEvidence } = useFilePreview();
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const [route, setRoute] = useState('');
  const [comparison, setComparison] = useState<EvidenceRef | null>(null);
  const [questions, setQuestions] = useState<Question[]>([]);
  const [index, setIndex] = useState(0);
  const [answer, setAnswer] = useState('');
  const [feedback, setFeedback] = useState<Feedback | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const current = questions[index];
  async function continueInChat() {
    setBusy(true);
    setError('');
    try {
      const references = comparison ? [reference, comparison] : [reference];
      const cards = await Promise.all(
        references.map(async (ref) => {
          const fresh = await loadEvidenceContext(ref);
          const card = fresh.cards.find((item) => item.chunkId === ref.blockId);
          if (
            !card ||
            fresh.reference.status === 'missing' ||
            fresh.reference.documentHash !== ref.documentHash ||
            fresh.reference.contentHash !== ref.contentHash ||
            fresh.reference.extractionMethod === 'model_summary'
          ) {
            throw new Error(t('citation.loadError'));
          }
          return card;
        }),
      );
      if (!mounted.current) return;
      onClose();
      navigate('/chat', {
        state: {
          initialMessage: t('practice.voicePrompt', { question: JSON.stringify(current.question) }),
          rehearsalConnectionId: route,
          sourceIds: [...new Set(cards.map((card) => card.sourceId))],
          evidenceContext: cards[0],
          rehearsalComparison: cards[1],
        },
      });
    } catch (e) {
      if (mounted.current) setError(String(e));
    } finally {
      if (mounted.current) setBusy(false);
    }
  }
  async function generate() {
    setBusy(true);
    setError('');
    try {
      if (current) {
        const review = await invoke<Feedback>('review_rehearsal_answer_cmd', {
          connectionId: route,
          reference,
          comparison,
          question: current,
          answer,
          language: locale,
        });
        setFeedback(review);
      } else {
        const items = await invoke<Question[]>('rehearse_evidence_cmd', {
          connectionId: route,
          reference,
          comparison,
          language: locale,
        });
        setQuestions(items);
        setIndex(0);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="mt-2 space-y-2">
      <PracticeConnection value={route} onChange={setRoute} disabled={busy || questions.length > 0} />
      <RehearsalComparisonPicker
        primary={reference}
        value={comparison}
        onChange={setComparison}
        disabled={busy || questions.length > 0}
      />
      <p className="text-xs text-text-secondary">{t('practice.rehearseScope')}</p>
      {current && (
        <>
          <p className="font-medium">
            {index + 1}/3 · {current.question}
          </p>
          <label className="block text-xs">
            {t('practice.answer')}
            <textarea
              maxLength={8000}
              disabled={busy}
              value={answer}
              onChange={(e) => {
                setAnswer(e.target.value);
                setFeedback(null);
              }}
              className="mt-1 min-h-16 w-full rounded border border-border bg-surface-0 p-2 text-sm"
            />
          </label>
        </>
      )}
      {feedback && (
        <>
          <blockquote className="border-l-2 border-accent pl-2">{current.quote}</blockquote>
          {comparison && current.comparisonQuote && (
            <div>
              <button type="button" className="text-accent" onClick={() => openEvidence?.(comparison)}>
                {t('practice.otherPassage')} · {evidenceLocationLabel(comparison.locator, t)}
              </button>
              <blockquote className="border-l-2 border-accent pl-2">
                {current.comparisonQuote}
              </blockquote>
            </div>
          )}
          {(['evidence', 'scope', 'uncertainty'] as const).map((key) => (
            <p key={key}>
              <strong>{t(`practice.${key}`)}</strong> · {feedback[key]}
            </p>
          ))}
        </>
      )}
      {error && (
        <p role="alert" className="text-danger">
          {error}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {!feedback && (
          <Button
            size="sm"
            loading={busy}
            disabled={!route || (!!current && !answer.trim())}
            onClick={() => void generate()}
          >
            {t(current ? 'practice.review' : 'practice.start')}
          </Button>
        )}
        {feedback && (
          <Button
            size="sm"
            onClick={() => {
              setFeedback(null);
              setAnswer('');
              if (index === 2) {
                setQuestions([]);
                setIndex(0);
              } else setIndex(index + 1);
            }}
          >
            {t(index === 2 ? 'practice.restart' : 'practice.next')}
          </Button>
        )}
        {current && (
          <Button size="sm" variant="secondary" disabled={busy} onClick={() => void continueInChat()}>
            {t('practice.continueChat')}
          </Button>
        )}
      </div>
    </div>
  );
}
