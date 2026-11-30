import { createContext, useContext } from 'react';
import type { getEvidenceCard } from '../../lib/api';
import type { EvidenceRef, EvidenceLocator, EvidenceContext, DocumentOutline } from '../../types/evidence';

type TextLines = Pick<Extract<EvidenceLocator, { kind: 'text' }>, 'kind' | 'lineStart' | 'lineEnd'>;
export interface PreviewLocation { locator?: EvidenceLocator | TextLines; expectedHash?: string; focusText?: string }
export interface HtmlPreviewLease { url: string; release: () => void }

interface FilePreviewContextValue {
  openFilePreview: (path: string, location?: PreviewLocation) => void;
  pocketOriginals?: boolean;
  openEvidence?: (reference: EvidenceRef) => void;
  loadEvidenceContext?: (reference: EvidenceRef) => Promise<EvidenceContext>;
  loadDocumentOutline?: (reference: EvidenceRef, afterIndex?: number | null) => Promise<DocumentOutline>;
  openWebLink: (url: string, title?: string) => void;
  resolveFileUrl?: (path: string) => Promise<string>;
  loadEvidence?: typeof getEvidenceCard;
  createHtmlPreview?: (html: string) => Promise<HtmlPreviewLease>;
  togglePreviewPanel?: () => void;
  previewPanelOpen?: boolean;
  remote?: boolean;
}

export const FilePreviewContext = createContext<FilePreviewContextValue>({
  openFilePreview: () => undefined,
  openWebLink: () => undefined,
});

const PREVIEWABLE_EXTENSIONS = new Set([
  '.png', '.jpg', '.jpeg', '.webp', '.gif',
  '.md',
  '.markdown',
  '.txt',
  '.log',
  '.json',
  '.jsonl',
  '.toml',
  '.yaml',
  '.yml',
  '.ts',
  '.tsx',
  '.js',
  '.jsx',
  '.mjs',
  '.cjs',
  '.rs',
  '.py',
  '.go',
  '.java',
  '.c',
  '.h',
  '.cpp',
  '.cc',
  '.cxx',
  '.hpp',
  '.cs',
  '.css',
  '.scss',
  '.sass',
  '.less',
  '.html',
  '.htm',
  '.xml',
  '.sql',
  '.sh',
  '.bash',
  '.zsh',
  '.ps1',
  '.bat',
  '.cmd',
  '.csv',
  '.pdf',
  '.doc',
  '.docx',
  '.xls',
  '.xlsx',
  '.ppt',
  '.pptx',
  '.odt',
  '.ods',
  '.odp',
  '.epub',
]);

function basename(path: string): string {
  const normalized = path.replace(/[\\/]+$/, '');
  const lastSep = Math.max(normalized.lastIndexOf('/'), normalized.lastIndexOf('\\'));
  return lastSep === -1 ? normalized : normalized.slice(lastSep + 1);
}

function extensionOf(path: string): string {
  const name = basename(path);
  const dot = name.lastIndexOf('.');
  return dot >= 0 ? name.slice(dot).toLowerCase() : '';
}

export function canPreviewInApp(path: string): boolean {
  return PREVIEWABLE_EXTENSIONS.has(extensionOf(path));
}

export function useFilePreview() {
  return useContext(FilePreviewContext);
}
