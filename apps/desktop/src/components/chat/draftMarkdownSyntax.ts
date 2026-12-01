import { Decoration, EditorView, ViewPlugin, type ViewUpdate } from '@codemirror/view';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { HighlightStyle, syntaxHighlighting, syntaxTree } from '@codemirror/language';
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

export const draftMarkdownSyntax = [draftMarkdown, syntaxHighlighting(markdownStyle), editableMarkup];
