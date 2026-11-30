import { createElement, Fragment } from 'react';
import { useTranslation, type TranslationKey } from '../../i18n';
import { nativeSpeechErrorKey } from './nativeSpeechErrors';

// Tauri commands can reject with a string, an Error, or a serialized plugin error.
export function nativeErrorDetail(value: unknown): string {
  if (typeof value === 'string') return value || 'Error';
  if (value && typeof value === 'object') {
    const { code, message } = value as { code?: unknown; message?: unknown };
    const identifier = typeof code === 'string' || typeof code === 'number' ? String(code) : '';
    if (typeof message === 'string' && message) {
      return identifier && identifier !== message ? `${identifier} · ${message}` : message;
    }
    if (identifier) return identifier;
    if (value instanceof Error) return value.name;
  }
  return String(value);
}

// Android plugins and older paired desktops also return prose instead of error codes.
// Match the recovery action before a more general transport or permission failure.
const messages: ReadonlyArray<readonly [RegExp, TranslationKey]> = [
  [/no evidence in this pack is available under the phone's privacy settings/i, 'remote.pocketPackProtected'],
  [/offline evidence originals are only available in the protected preview/i, 'remote.pocketOriginalProtected'],
  [/offline original was revoked|offline original is no longer available/i, 'nativeError.refresh'],
  [/outcome_unknown|input delivery is uncertain|never repeat an uncertain|do not repeat an uncertain/i, 'nativeError.uncertainInput'],
  [/128 MiB import limit/i, 'nativeError.importLimit'],
  [/hash mismatch|source changed after|file (?:has )?changed|evidence text changed/i, 'nativeError.changed'],
  [/different (?:skill|theme|redaction rule)|transfer identity already used|same account exists/i, 'nativeError.conflict'],
  [/no indexed evidence|select knowledge sources in this project/i, 'nativeError.noEvidence'],
  [/manage desktop projects on the computer|run this account-pinned task on its original host/i, 'nativeError.desktopOnly'],
  [/workspace-enabled paired device|workspace sharing|workspace_grant_required/i, 'remote.workspaceRePair'],
  [/computer identity changed|computer identity is missing|different or incompatible computer/i, 'nativeError.identity'],
  [/HTTPS endpoint with a trusted certificate|use HTTPS for cloud providers|enter a valid provider URL/i, 'nativeError.trustedEndpoint'],
  [/pairing (?:link|code).*expired/i, 'remote.expired'],
  [/invalid pairing (?:URL|link)|pairing (?:URL|link|code|QR)|complete pairing link|camera could not be opened/i, 'remote.mobileScanInvalid'],
  [/no longer paired|pairing token unavailable/i, 'remote.revokedHint'],
  [/pair this computer first|choose a paired computer/i, 'remote.mobilePairHint'],
  [/sync cursor did not advance|cursor did not advance|did not advance its cursor|invalid evidence page cursor/i, 'nativeError.refresh'],
  [/invalid connection sync response|update both devices to use model connection sync/i, 'remote.mobileSyncUnsupported'],
  [/connection (?:was interrupted|changed|timed out|heartbeat expired|closed)|computer (?:is unreachable|routes changed)|network_error/i, 'nativeError.network'],
  [/unlock the phone|wake and unlock/i, 'nativeError.unlock'],
  [/enable task notifications|open Nexa to run a task without notifications|approval notification failed/i, 'nativeError.notifications'],
  [/another phone (?:operation|task)|active (?:phone )?task|stop the local phone task|turn off (?:computer|the current computer's) phone control/i, 'nativeError.taskBusy'],
  [/enable (?:Nexa in Phone settings|phone control access)|phone control (?:access disconnected|disconnected|is unavailable)|accessibility service disconnected/i, 'nativeError.control'],
  [/stale_observation|screen changed|foreground app or display changed|privacy settings changed|screen result is no longer available/i, 'nativeError.refresh'],
  [/protected screen|screen's accessible UI|screen contains sensitive controls/i, 'nativeError.protectedScreen'],
  [/screenshot|screen capture/i, 'remote.screenUnavailable'],
  [/exceeds? (?:the |\d)|too large|grew beyond the inline preview/i, 'nativeError.sizeLimit'],
  [/invalid (?:file|image encoding|transferred attachment)|missing (?:original )?filename|choose a (?:regular file|phone file|(?:shared |Inbox )?document|supported image|file in the phone workspace|JPEG)|document provider could not open|file data unavailable|file picker unavailable|binary data|image is empty/i, 'nativeError.selectFile'],
  [/choose a (?:pack|collection|workspace folder|project with a workspace folder)|(?:private )?workspace unavailable|personal asset is no longer available|review unavailable/i, 'nativeError.workspace'],
  [/API key|credential (?:is too large|is missing)|credential_not_configured/i, 'nativeError.credentials'],
  [/model connection|connection was removed|enter a model ID|model is no longer available|different provider|choose a configured official DeepSeek connection|select a model with image support/i, 'nativeError.model'],
  [/no longer pending|task has ended|no paused task|phone session is closed|no longer accepting instructions|choose (?:an available approval decision|one of the available approval options)|restore this archived conversation|checkpoint belongs to another conversation|occurrence belongs to another chat/i, 'nativeError.refresh'],
  [/phone_action_unavailable|unsupported|unavailable on the phone|requires Android|update the paired computer|native service unavailable/i, 'nativeError.unsupported'],
];

export function nativeErrorKey(detail: string, fallback: TranslationKey = 'nativeError.failed'): TranslationKey {
  if (/\bspeech_[a-z_]+\b|^incomplete_message$/.test(detail)) return nativeSpeechErrorKey(detail);
  return messages.find(([pattern]) => pattern.test(detail))?.[1] ?? fallback;
}

// The short recovery message follows the current locale. The original diagnostic is opt-in.
export function NativeError({ detail, fallback }: { detail: string; fallback?: TranslationKey }) {
  const { t } = useTranslation();
  const message = t(nativeErrorKey(detail, fallback));
  return createElement(Fragment, null, message, detail && detail !== message && createElement('details',
    { className: 'mt-1 min-w-0' }, createElement('summary', null, t('errorBoundary.details')),
    createElement('code', { className: 'whitespace-pre-wrap break-words text-xs' }, detail)));
}
