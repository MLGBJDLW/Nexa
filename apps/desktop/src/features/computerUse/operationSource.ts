import type { ToolCallEvent } from '../../lib/streaming/protocol';

export type OperationSource = 'web' | 'files' | 'tool' | 'desktop' | 'native' | 'controls';
type Operation = Pick<ToolCallEvent, 'toolName' | 'status' | 'arguments' | 'artifacts' | 'isError'>;

const web = new Set(['web_search', 'web_fetch', 'fetch_url', 'web_research_context', 'browser_evidence_capture']);
const files = new Set(['read_file', 'read_files', 'list_dir', 'search_files', 'glob_files', 'code_intelligence', 'file_info', 'read_text_file']);
const record = (value: unknown): Record<string, unknown> | undefined =>
  value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : undefined;

// Fast desktop calls have no target when proposed, then a redacted
// target.kind=desktop in history. The standard window adapter has neither.
export function desktopDrawing(call: Operation): 'highlight' | 'annotate' | undefined {
  if (call.toolName !== 'computer_use' && call.toolName !== 'nexa_desktop') return;
  try {
    const args = record(JSON.parse(call.arguments ?? '{}'));
    const target = args?.targetKind ?? record(args?.target)?.kind;
    if (target !== undefined && target !== 'desktop') return;
    if (!target && call.toolName !== 'nexa_desktop' && !Number.isInteger(args?.frame)) return;
    if (args?.action === 'annotate' || args?.action === 'highlight') return args.action;
  } catch { /* Streaming arguments can be incomplete. */ }
}

// Return only a known source category. Neither arbitrary tool labels nor
// text, window titles, URLs, paths or arguments reach the floating window.
export function operationSource(call?: Operation): OperationSource | undefined {
  if (!call || (call.status !== 'running' && call.status !== 'done') || call.isError) return;
  if (web.has(call.toolName)) return 'web';
  if (files.has(call.toolName)) return 'files';
  if (call.toolName === 'desktop_automation') return 'native';
  if (call.toolName !== 'computer_use' && call.toolName !== 'nexa_desktop'
    && call.toolName !== 'computer_control' && call.toolName !== 'computer_observe') return 'tool';
  const artifacts = record(call.artifacts);
  const receipt = record(artifacts?.data) ?? record(record(artifacts?.toolOutput)?.data);
  if (call.status === 'done') {
    if (receipt?.delivery === 'background' && typeof receipt.route === 'string') return 'controls';
    if (receipt?.activationPath === 'installed_application' || receipt?.activationPath === 'existing_window') return 'native';
  }
  try {
    const input = record(JSON.parse(call.arguments ?? '{}'));
    const target = input?.targetKind ?? record(input?.target)?.kind;
    if (target === 'browser' || target === 'phone') return 'tool';
    if (input?.action === 'activate_installed' || input?.action === 'switch_app') return 'native';
  } catch { /* An incomplete tool preview never identifies a native route. */ }
  return 'desktop';
}

export interface DisplayOverview {
  count: number;
  pointer?: number;
  peek?: number;
}

// Only bounded indices travel to the overlay. Native screen coordinates,
// monitor identifiers and thumbnail pixels stay in the capture process.
export function displayOverview(call?: Operation): DisplayOverview | undefined {
  if (!call || call.status !== 'done' || call.isError || !['computer_use','nexa_desktop'].includes(call.toolName)) return;
  const receipt = record(record(call.artifacts)?.data);
  const count = receipt?.displayCount;
  if (typeof count !== 'number' || !Number.isInteger(count) || count < 2 || count > 32) return;
  const index = (n: unknown) => typeof n === 'number' && Number.isInteger(n) && n >= 0 && n < count ? n : undefined;
  return {count,pointer:index(receipt?.pointerDisplay),peek:index(receipt?.peekDisplay)};
}
