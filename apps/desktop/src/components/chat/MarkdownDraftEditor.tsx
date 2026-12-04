import { useCallback, useEffect, useImperativeHandle, useRef, useState, type HTMLAttributes, type Ref } from 'react';

export interface DraftEditorHandle {
  focus(): void;
  getSelection(): { from: number; to: number };
  setCursor(position: number): void;
}

export interface DraftEditorProps extends Omit<HTMLAttributes<HTMLDivElement>, 'onChange' | 'onSelect'> {
  editorRef: Ref<DraftEditorHandle>;
  draftKey: string;
  value: string;
  label: string;
  description?: string;
  placeholder: string;
  testId?: string;
  disabled?: boolean;
  onChange(value: string): void;
  onCursor?(position: number): void;
}

export interface DraftSelection {
  draftKey: string;
  height: number;
  anchor: number;
  head: number;
  focused: boolean;
  beforeEdit?: string;
}

type RichEditor = typeof import('./RichMarkdownDraftEditor').RichMarkdownDraftEditor;
let loadedEditor: RichEditor | undefined;

export function MarkdownDraftEditor(props: DraftEditorProps) {
  const { editorRef, draftKey, value, label, description, placeholder, testId, disabled, onChange, onCursor, className = '', ...events } = props;
  const [RichEditor, setRichEditor] = useState(() => loadedEditor);
  const [composingDraft, setComposingDraft] = useState<string | null>(null);
  const native = useRef<HTMLTextAreaElement | null>(null);
  const selection = useRef<DraftSelection | null>(null);
  const edit = useRef<{ draftKey: string; before: string; after: string } | null>(null);
  const rich = useRef<DraftEditorHandle | null>(null);
  const compositionFrame = useRef(0);

  useEffect(() => {
    let mounted = true;
    if (!loadedEditor) {
      void import('./RichMarkdownDraftEditor').then(module => {
        loadedEditor = module.RichMarkdownDraftEditor;
        if (mounted) setRichEditor(() => module.RichMarkdownDraftEditor);
      }).catch(() => { /* The native input remains editable if the chunk is unavailable. */ });
    } else setRichEditor(() => loadedEditor);
    return () => { mounted = false; cancelAnimationFrame(compositionFrame.current); };
  }, []);

  useImperativeHandle(editorRef, () => ({
    focus() { if (rich.current) rich.current.focus(); else native.current?.focus(); },
    getSelection() {
      return rich.current?.getSelection() ?? { from: native.current?.selectionStart ?? 0, to: native.current?.selectionEnd ?? 0 };
    },
    setCursor(position) {
      if (rich.current) rich.current.setCursor(position);
      else native.current?.setSelectionRange(position, position);
    },
  }), []);

  const bindNative = useCallback((node: HTMLTextAreaElement | null) => {
    const field = native.current;
    if (!node && field) {
      const backwards = field.selectionDirection === 'backward';
      selection.current = {
        draftKey: field.dataset.draftKey!,
        height: field.parentElement?.offsetHeight ?? field.offsetHeight,
        anchor: backwards ? field.selectionEnd : field.selectionStart,
        head: backwards ? field.selectionStart : field.selectionEnd,
        focused: document.activeElement === field,
        beforeEdit: edit.current?.draftKey === field.dataset.draftKey && edit.current?.after === field.value
          ? edit.current.before : undefined,
      };
      edit.current = null;
    }
    native.current = node;
  }, []);

  if (RichEditor && (disabled || composingDraft !== draftKey || !native.current)) {
    return <RichEditor {...props} editorRef={rich} initialSelection={selection} />;
  }
  const endComposition = () => {
    // Let the browser deliver the final input event before moving the caret.
    cancelAnimationFrame(compositionFrame.current);
    compositionFrame.current = requestAnimationFrame(() => setComposingDraft(null));
  };
  return <div {...events} className={`markdown-draft-editor ${className}`} data-empty={!value}>
    <textarea key={draftKey} ref={bindNative} rows={1} data-draft-key={draftKey} data-testid={testId}
      aria-label={label} aria-description={description} aria-placeholder={placeholder} placeholder={placeholder}
      readOnly={disabled} aria-disabled={Boolean(disabled)} tabIndex={disabled ? -1 : 0}
      value={value} onChange={event => {
        const after = event.currentTarget.value;
        const before = edit.current?.draftKey === draftKey && edit.current.after === value ? edit.current.before : value;
        edit.current = { draftKey, before, after };
        onChange(after);
        onCursor?.(event.currentTarget.selectionStart);
      }}
      onSelect={event => onCursor?.(event.currentTarget.selectionStart)}
      onCompositionStart={() => { cancelAnimationFrame(compositionFrame.current); setComposingDraft(draftKey); }}
      onCompositionEnd={endComposition} onBlur={endComposition} />
  </div>;
}
