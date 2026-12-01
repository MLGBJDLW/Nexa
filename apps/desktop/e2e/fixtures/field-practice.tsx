import { createRoot } from 'react-dom/client';
import { mockIPC } from '@tauri-apps/api/mocks';
import { I18nProvider } from '../../src/i18n';
import { HandoffPractice } from '../../src/features/browser/HandoffPractice';
import { FieldWorkbook } from '../../src/features/remote/FieldWorkbook';
import { PhoneFieldOrders } from '../../src/features/remote/PhoneFieldOrders';
const packet = {
  id: 'o',
  title: 'Assets.xlsx',
  sheet: 'Assets',
  keyColumn: 'Asset',
  fieldColumn: 'Serial',
  keys: ['A'],
};
const summary = { ...packet, count: 1 };
mockIPC(
  (cmd, args: any) => {
    if (cmd === 'save_handoff_lesson_cmd') {
      localStorage.setItem('fixture.training-export', args.content);
      return null;
    }
    if (cmd === 'remote_status_cmd')
      return {
        devices: [
          {
            id: 'phone',
            name: 'Phone',
            capabilities: ['portable-workspace-v1'],
          },
        ],
      };
    if (cmd === 'mobile_remote') {
      const req = args.params.request;
      if (req.action === 'fieldOrders') return [summary];
      if (req.action === 'fieldPacket') return packet;
      if (req.action === 'fieldAnswer') {
        if (!navigator.onLine) throw new Error('offline');
        localStorage.setItem('fixture.received', JSON.stringify(req.answer));
        return { status: 'received' };
      }
    }
    if (cmd === 'field_workbook_cmd') {
      const r = args.request;
      if (r.action === 'list')
        return localStorage.getItem('fixture.sent') ? [summary] : [];
      if (r.action === 'inspect')
        return {
          sheet: 'Assets',
          sheets: ['Assets'],
          columns: ['Asset', 'Serial'],
        };
      if (r.action === 'gaps') return { keys: ['A'] };
      if (r.action === 'send') {
        localStorage.setItem('fixture.sent', '1');
        return 'o';
      }
      if (r.action === 'review')
        return {
          workbookHash:
            localStorage.getItem('fixture.workbookHash') ?? 'a'.repeat(64),
          answers: [JSON.parse(localStorage.getItem('fixture.received')!)],
          rows: [{ key: 'A', current: '', status: 'ready' }],
        };
      if (r.action === 'export') {
        const currentHash =
          localStorage.getItem('fixture.workbookHash') ?? 'a'.repeat(64);
        if (r.workbookHash !== currentHash) {
          throw new Error('FIELD_WORKBOOK_CHANGED');
        }
        localStorage.setItem('fixture.approved', JSON.stringify(r.keys));
        return 'draft.xlsx';
      }
    }
    return null;
  },
  { shouldMockEvents: true },
);
const mode = location.hash.slice(1);
createRoot(document.getElementById('root')!).render(
  <I18nProvider>
    {mode === 'phone' ? (
      <PhoneFieldOrders host="desk" />
    ) : mode === 'lesson' ? (
      <HandoffPractice
        entries={[
          {
            action: 'click',
            phase: 'conditionMatched',
            tabId: 'tab',
            operationId: 'op',
            callId: 'call',
            sequence: 1,
            controlLabel: 'Archive record · secret-for-training-test',
          },
        ]}
        labels={{ click: 'browser.actionClick' }}
      />
    ) : (
      <FieldWorkbook path="Assets.xlsx" />
    )}
  </I18nProvider>,
);
