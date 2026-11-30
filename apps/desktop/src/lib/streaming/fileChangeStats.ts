import { formatToolTarget, parseArgsRecord } from './toolCardPresentation';

export interface DiffStatsArtifact {
  kind: 'diffStats';
  filesChanged: number;
  additions: number;
  deletions: number;
  hunks: number;
  replacements?: number;
  operation: string;
  paths: string[];
}

const FILE_TARGET_ARG_KEYS = [
  'path',
  'file',
  'filename',
  'filePath',
  'filepath',
  'targetPath',
  'target_path',
  'resourcePath',
  'resource_path',
  'absolutePath',
  'absolute_path',
];

const FILE_NEW_TEXT_ARG_KEYS = [
  'content',
  'text',
  'body',
  'new_str',
  'newStr',
  'newString',
  'new_string',
  'replacement',
  'newContent',
  'new_content',
];

const FILE_OLD_TEXT_ARG_KEYS = [
  'old_str',
  'oldStr',
  'oldString',
  'old_string',
  'oldContent',
  'old_content',
  'search',
  'old',
];

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function decodeJsonStringFragment(raw: string, start: number): string {
  let out = '';
  let escaped = false;
  for (let i = start; i < raw.length; i += 1) {
    const char = raw[i];
    if (escaped) {
      if (char === 'n') out += '\n';
      else if (char === 'r') out += '\r';
      else if (char === 't') out += '\t';
      else if (char === 'b') out += '\b';
      else if (char === 'f') out += '\f';
      else if (char === 'u') {
        const hex = raw.slice(i + 1, i + 5);
        if (/^[0-9a-fA-F]{4}$/.test(hex)) {
          out += String.fromCharCode(parseInt(hex, 16));
          i += 4;
        } else {
          out += char;
        }
      } else {
        out += char;
      }
      escaped = false;
      continue;
    }
    if (char === '\\') {
      escaped = true;
      continue;
    }
    if (char === '"') break;
    out += char;
  }
  return out;
}

function extractJsonStringFieldFragment(raw: string | undefined, key: string): string | null {
  if (!raw) return null;
  const match = new RegExp(`"${escapeRegExp(key)}"\\s*:\\s*"`, 'i').exec(raw);
  if (!match) return null;
  const value = decodeJsonStringFragment(raw, match.index + match[0].length);
  return value.trim().length > 0 ? value : '';
}

function extractStringArg(
  raw: string,
  parsed: Record<string, unknown> | null,
  keys: string[],
): string | null {
  if (parsed) {
    for (const key of keys) {
      const value = parsed[key];
      if (typeof value === 'string') return value;
    }
    return null;
  }
  for (const key of keys) {
    const value = extractJsonStringFieldFragment(raw, key);
    if (value != null) return value;
  }
  return null;
}

function countTextLines(value: string | null): number {
  if (!value) return 0;
  const normalized = value.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
  const withoutTrailingNewline = normalized.endsWith('\n')
    ? normalized.slice(0, -1)
    : normalized;
  if (!withoutTrailingNewline) return 0;
  return withoutTrailingNewline.split('\n').length;
}

function countPatchLines(patch: string): { additions: number; deletions: number } {
  let additions = 0;
  let deletions = 0;
  for (const line of patch.replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n')) {
    if (line.startsWith('+++') || line.startsWith('---')) continue;
    if (line.startsWith('+')) additions += 1;
    if (line.startsWith('-')) deletions += 1;
  }
  return { additions, deletions };
}

function inferFileChangeOperation(toolName: string): string {
  const lower = toolName.toLowerCase();
  if (lower.includes('create_file')) return 'create';
  if (lower.includes('apply_patch')) return 'edit_file';
  if (lower.includes('download_asset')) return 'download';
  return 'edit';
}

export function deriveFileChangeStatsFromArgs({
  rawArgs,
  toolName,
  isFileChange,
}: {
  rawArgs?: string;
  toolName: string;
  isFileChange: boolean;
}): { stats: DiffStatsArtifact; target: string | null } | null {
  if (!isFileChange || !rawArgs) return null;
  const parsed = parseArgsRecord(rawArgs);
  const operation = inferFileChangeOperation(toolName);
  const path = extractStringArg(rawArgs, parsed, FILE_TARGET_ARG_KEYS);
  const patch = extractStringArg(rawArgs, parsed, ['patch', 'diff']);
  const countedPatch = patch ? countPatchLines(patch) : null;
  const newText = countedPatch ? null : extractStringArg(rawArgs, parsed, FILE_NEW_TEXT_ARG_KEYS);
  const oldText = countedPatch ? null : extractStringArg(rawArgs, parsed, FILE_OLD_TEXT_ARG_KEYS);
  const additions = countedPatch?.additions ?? countTextLines(newText);
  const deletions = operation === 'create'
    ? 0
    : countedPatch?.deletions ?? countTextLines(oldText);

  if (!path && additions === 0 && deletions === 0) return null;

  return {
    target: path ? formatToolTarget('path', path) : null,
    stats: {
      kind: 'diffStats',
      filesChanged: 1,
      additions,
      deletions,
      hunks: additions > 0 || deletions > 0 ? 1 : 0,
      operation,
      paths: path ? [path] : [],
    },
  };
}
