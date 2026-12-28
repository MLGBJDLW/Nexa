import { createRoot } from 'react-dom/client';
import { ApprovalDialog } from '../../src/components/chat/ApprovalDialog';
import { I18nProvider } from '../../src/i18n';
let root: ReturnType<typeof createRoot> | undefined;
export function renderApproval(targetKind: string, toolName = 'computer_control', review?: string) {
  if (!root) {
    const host = document.createElement('div');
    host.style.cssText = 'position:fixed;inset:0;z-index:9999';
    document.body.append(host); root = createRoot(host);
  }
  root.render(<I18nProvider><ApprovalDialog embedded={toolName === 'nexa_desktop'} request={{
    id: 'approval-test', toolName, targetKind,
    permissionKey: 'trusted-key', targetValue: 'verified-scope', argumentsPreview: '{}',
    riskLevel: 'high', reason: 'Control this verified editor window for the current task.',
    ...(toolName === 'desktop_review' ? { id:targetKind, argumentsPreview:review ?? '{}', choices:['Continue','Take over'] } : {}),
    ...(targetKind === 'external_agent_choice' ? { choices: ['First answer', 'Second answer'] } : {}),
  }} /></I18nProvider>);
}
