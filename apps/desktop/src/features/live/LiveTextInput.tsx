import { ArrowUp, Loader2 } from 'lucide-react';
import { useRef, useState } from 'react';
import { useTranslation } from '../../i18n';

/** A text turn travels over the existing live session. Session identity is
 * the React key so late acknowledgements can never clear a later draft. */
export function LiveTextInput({ enabled, submit, active }: {
  enabled: boolean; active: boolean; submit: (text: string) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [text, setText] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  async function send() {
    if (!enabled || !text.trim() || pending.current) return;
    pending.current = true;
    setBusy(true); setError('');
    try {
      await submit(text);
      setText(current => current === text ? '' : current);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }
  if (!active) return null;
  return <div className="mx-auto w-full max-w-xl" data-testid="live-text-input">
    <div className="flex w-full items-center gap-2 rounded-2xl border border-border bg-surface-1/95 px-3 py-1 text-text-primary focus-within:border-accent">
      <textarea aria-label={t('live.typeMessage')} placeholder={t('live.typeMessage')} rows={1}
        className="min-h-10 max-h-28 min-w-0 flex-1 resize-none bg-transparent py-2 text-base outline-none [field-sizing:content] sm:text-sm"
        value={text} onChange={event => setText(event.target.value)}
        onKeyDown={event => {
          if (event.key !== 'Enter' || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat) return;
          event.preventDefault(); void send();
        }}/>
      <button type="button" aria-label={t('chat.send')} disabled={!enabled || !text.trim() || busy}
        onClick={() => void send()} className="grid size-9 shrink-0 place-items-center rounded-full bg-accent text-white disabled:opacity-40">
        {busy ? <Loader2 className="animate-spin" size={17}/> : <ArrowUp size={17}/>}
      </button>
    </div>
    {error && <p role="alert" className="mt-1 break-words text-xs">{error}</p>}
  </div>;
}
