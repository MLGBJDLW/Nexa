import { useImperativeHandle, useLayoutEffect, useRef, type Ref, type HTMLAttributes } from 'react';
import { Annotation, EditorState, Compartment } from '@codemirror/state';
import { Decoration, EditorView, keymap, ViewPlugin, type ViewUpdate } from '@codemirror/view';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { HighlightStyle, syntaxHighlighting, syntaxTree } from '@codemirror/language';
import { defaultKeymap, history, historyKeymap, insertNewline } from '@codemirror/commands';
import { styleTags, Tag, tags } from '@lezer/highlight';

const delimiter = Tag.define();
const linkDestination = Tag.define();
const draftMarkdown = markdown({
  base: markdownLanguage, addKeymap: false, completeHTMLTags: false,
  extensions: [{ props: [styleTags({
    'HeaderMark EmphasisMark StrikethroughMark CodeMark LinkMark': delimiter,
    'Link/URL Image/URL Link/LinkTitle Image/LinkTitle': linkDestination,
  })] }],
});
const markdownStyle = HighlightStyle.define([
  { tag: tags.heading, class: 'draft-heading' },
  { tag: tags.strong, class: 'draft-strong' },
  { tag: tags.emphasis, class: 'draft-emphasis' },
  { tag: tags.strikethrough, class: 'draft-strike' },
  { tag: tags.monospace, class: 'draft-code' },
  { tag: [tags.link, tags.url], class: 'draft-link' },
  { tag: tags.quote, class: 'draft-quote' },
  { tag: delimiter, class: 'draft-delimiter' },
  { tag: linkDestination, class: 'draft-destination' },
]);
// Keep completed markup rendered while typing. Expose the original syntax
// when the caret moves into a delimiter or link destination to edit it.
function cursorMarkup(view: EditorView) {
  const selection = view.state.selection.main;
  if (!view.hasFocus || !selection.empty) return Decoration.none;
  const token = syntaxTree(view.state).resolveInner(selection.head, 1);
  if (!/^(HeaderMark|EmphasisMark|StrikethroughMark|CodeMark|LinkMark|URL|LinkTitle)$/.test(token.name)) return Decoration.none;
  return Decoration.set([Decoration.mark({ class: 'draft-reveal' }).range(token.from, token.to)]);
}
const editableMarkup = ViewPlugin.fromClass(class {
  decorations;
  constructor(view: EditorView) { this.decorations = cursorMarkup(view); }
  update(update: ViewUpdate) {
    if (update.docChanged || update.selectionSet || update.focusChanged ||
        syntaxTree(update.startState) !== syntaxTree(update.state)) this.decorations = cursorMarkup(update.view);
  }
}, { decorations: plugin => plugin.decorations });
const attributes = new Compartment();
const undoHistory = new Compartment();
const historyExtension = history();
const externalDraft = Annotation.define<true>();
const format = [draftMarkdown, syntaxHighlighting(markdownStyle), EditorView.lineWrapping,
  editableMarkup, undoHistory.of(historyExtension), keymap.of([{ key: 'Shift-Enter', run: insertNewline }, ...historyKeymap, ...defaultKeymap])];

export interface DraftEditorHandle {
  focus(): void;
  getSelection(): { from: number; to: number };
  setCursor(position: number): void;
}

interface Props extends Omit<HTMLAttributes<HTMLDivElement>, 'onChange' | 'onSelect'> {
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

export function MarkdownDraftEditor({ editorRef, draftKey, value, label, description, placeholder, testId,
  disabled = false, onChange, onCursor, className = '', ...events }: Props) {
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
    const view = new EditorView({
      parent: mount.current!,
      doc: current.current.value,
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
    viewRef.current = view;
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
