import { useImperativeHandle, useLayoutEffect, useRef, type RefObject } from 'react';
import type { DraftEditorProps, DraftSelection } from './MarkdownDraftEditor';
import { Annotation, EditorState, Compartment } from '@codemirror/state';
import { EditorView, keymap } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, insertNewline, isolateHistory } from '@codemirror/commands';

const attributes = new Compartment();
const undoHistory = new Compartment();
const historyExtension = history();
const externalDraft = Annotation.define<true>();
const syntax = new Compartment();
const format = [syntax.of([]), EditorView.lineWrapping, undoHistory.of(historyExtension), keymap.of([{ key: 'Shift-Enter', run: insertNewline }, ...historyKeymap, ...defaultKeymap])];

export function RichMarkdownDraftEditor({ editorRef, draftKey, value, label, description, placeholder, testId,
  disabled = false, onChange, onCursor, className = '', initialSelection, ...events
}: DraftEditorProps & { initialSelection: RefObject<DraftSelection | null> }) {
  const mount = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const current = useRef({ value, onChange, onCursor });
  current.current = { value, onChange, onCursor };
  const lastValue = useRef(value);
  const owner = useRef(draftKey);

  useImperativeHandle(editorRef, () => ({
    focus() { viewRef.current?.focus(); },
    getSelection() { return viewRef.current?.state.selection.main ?? { from: 0, to: 0 }; },
    setCursor(position) {
      const view = viewRef.current;
      if (view) view.dispatch({ selection: { anchor: Math.min(position, view.state.doc.length) }, scrollIntoView: true });
    },
  }), []);

  useLayoutEffect(() => {
    const previous = initialSelection.current;
    const restore = previous?.draftKey === owner.current ? previous : null;
    const host = mount.current!;
    const originalMinHeight = host.style.minHeight;
    // CodeMirror measures layout while mounting. Keep the outgoing field's
    // height until its full draft is rendered so the adjacent timeline cannot jump.
    if (restore) host.style.minHeight = `${restore.height}px`;
    const doc = current.current.value;
    const selection = restore ? { anchor: Math.min(restore.anchor, doc.length), head: Math.min(restore.head, doc.length) } : undefined;
    const before = restore?.beforeEdit;
    const view = new EditorView({
      parent: host,
      doc: before ?? doc,
      selection: before == null ? selection : undefined,
      extensions: [format, attributes.of([]), EditorView.updateListener.of(update => {
        if (update.transactions.some(tr => tr.annotation(externalDraft))) return;
        if (update.docChanged) {
          const text = update.state.doc.toString();
          lastValue.current = text;
          current.current.onChange(text);
        }
        if (update.docChanged || update.selectionSet) current.current.onCursor?.(update.state.selection.main.from);
      })],
    });
    if (before != null) view.dispatch({
      changes: { from: 0, to: before.length, insert: doc }, selection,
      annotations: [externalDraft.of(true), isolateHistory.of('full')],
    });
    if (restore) host.style.minHeight = originalMinHeight;
    viewRef.current = view;
    if (restore?.focused) view.focus();
    void import('./draftMarkdownSyntax').then(({ draftMarkdownSyntax }) => {
      if (viewRef.current === view) view.dispatch({ effects: syntax.reconfigure(draftMarkdownSyntax) });
    }).catch(() => { /* Editing remains available while syntax assets are offline. */ });
    lastValue.current = current.current.value;
    return () => { viewRef.current = null; view.destroy(); };
  }, []);

  useLayoutEffect(() => {
    const view = viewRef.current!;
    view.dispatch({ effects: attributes.reconfigure([
      EditorView.editable.of(!disabled), EditorState.readOnly.of(disabled),
      EditorView.contentAttributes.of({
        'aria-label': label, 'aria-multiline': 'true', 'aria-disabled': String(disabled),
        tabindex: disabled ? '-1' : '0',
        'aria-placeholder': placeholder, 'data-draft-key': draftKey,
        ...(testId && { 'data-testid': testId }), ...(description && { 'aria-description': description }),
      }),
    ]) });
  }, [draftKey, label, description, placeholder, testId, disabled]);

  useLayoutEffect(() => {
    const view = viewRef.current!;
    const switched = owner.current !== draftKey;
    if (!switched && value === lastValue.current) return;
    owner.current = draftKey;
    const doc = value === lastValue.current ? view.state.doc : view.state.toText(value);
    lastValue.current = value;
    // Android's EditContext receives document/selection changes through view updates.
    // Reset only undo history so a sent or previous chat's text cannot be recovered here.
    const replace = view.state.update({
      changes: doc === view.state.doc ? undefined : { from: 0, to: view.state.doc.length, insert: doc },
      selection: { anchor: switched ? doc.length : Math.min(view.state.selection.main.head, doc.length) },
      effects: undoHistory.reconfigure([]),
      annotations: externalDraft.of(true),
    });
    view.update([replace, replace.state.update({ effects: undoHistory.reconfigure(historyExtension) })]);
  }, [draftKey, value]);

  return <div {...events} ref={mount} className={`markdown-draft-editor ${className}`} data-empty={value.length === 0} />;
}
