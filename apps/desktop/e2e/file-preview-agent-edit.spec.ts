import { expect, test } from './timeline-test';

declare global {
  interface Window {
    __lastAgentPrompt?: string;
    __lastSourceIds?: string[];
    __previewCalls?: Array<{ path: string; conversationId?: string | null }>;
  }
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');

    type Conversation = {
      id: string;
      title: string;
      provider: string;
      model: string;
      systemPrompt: string;
      createdAt: string;
      updatedAt: string;
    };

    type Message = {
      id: string;
      conversationId: string;
      role: 'system' | 'user' | 'assistant' | 'tool';
      content: string;
      toolCallId: string | null;
      toolCalls: Array<{ id: string; name: string; arguments: string }>;
      artifacts: Record<string, unknown> | null;
      tokenCount: number;
      createdAt: string;
      sortOrder: number;
      thinking: string | null;
      imageAttachments: null;
    };

    const nowIso = new Date().toISOString();
    let seq = 0;
    const nextId = (prefix: string) => `${prefix}-${Date.now()}-${seq++}`;
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

    window.__lastAgentPrompt = undefined;
    window.__lastSourceIds = undefined;
    window.__previewCalls = [];

    const defaultAgentConfig = {
      id: 'cfg-agent-edit',
      name: 'Agent Edit Config',
      provider: 'open_ai',
      apiKey: '',
      baseUrl: null,
      model: 'gpt-4.1',
      temperature: 0.3,
      maxTokens: 4096,
      contextWindow: 1047576,
      isDefault: true,
      reasoningEnabled: null,
      thinkingBudget: null,
      reasoningEffort: null,
      maxIterations: null,
      summarizationModel: null,
      summarizationProvider: null,
      subagentAllowedTools: null,
      subagentAllowedSkillIds: null,
      subagentMaxParallel: null,
      subagentMaxCallsPerTurn: null,
      subagentTokenBudget: null,
      toolTimeoutSecs: null,
      agentTimeoutSecs: null,
      dynamicToolVisibility: null,
      traceEnabled: null,
      requireToolConfirmation: null,
      createdAt: nowIso,
      updatedAt: nowIso,
    };

    const conversations: Record<string, Conversation> = {
      'conv-agent-edit': {
        id: 'conv-agent-edit',
        title: 'Agent Edit Source',
        provider: 'open_ai',
        model: 'gpt-4.1',
        systemPrompt: '',
        createdAt: nowIso,
        updatedAt: nowIso,
      },
    };

    const messagesByConversation: Record<string, Message[]> = {
      'conv-agent-edit': [
        {
          id: 'm-assistant-file',
          conversationId: 'conv-agent-edit',
          role: 'assistant',
          content: 'Open `D:\\Vault\\scripts\\server.py` and inspect `D:\\Vault\\docs\\manual.pdf`. Also improve `D:\\Vault\\notes\\agent-edit.md`, preview `D:\\Vault\\web\\index.html`, inspect `D:\\Vault\\docs\\office-proposal.docx`, `D:\\Vault\\docs\\structured-report.docx`, and `D:\\Vault\\sheets\\budget.xlsx`. See [Late log passage](file:///D:/Vault/notes/audit.log#L110001-L110002@' + 'a'.repeat(64) + ').',
          toolCallId: null,
          toolCalls: [],
          artifacts: null,
          tokenCount: 0,
          createdAt: nowIso,
          sortOrder: 0,
          thinking: null,
          imageAttachments: null,
        },
      ],
    };

    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;
    const previewAcks: Record<string, unknown>[] = [];
    const previewPending: Record<string, unknown>[] = [];
    let externalOpens = 0;
    let delayedPreview: (() => void) | undefined;
    let browserSession: any = null;
    let browserLoading = false;
    const htmlOpens: unknown[] = [];
    Object.assign(window, { __htmlOpens: htmlOpens, __browserSession: () => browserSession, __returnBrowserToAgent: () => { if (browserSession) browserSession.controlOwner = { type: 'none' }; }, __holdBrowserLoad: () => { browserLoading = true; }, __finishBrowserLoad: () => { browserLoading = false; } });
    const emitPreview = (requestId: string, path: string, line: number | null = null, resourcePaths: string[] = [], conversationId: string | null = 'conv-agent-edit') => {
      const payload = { requestId, path, line, resourcePaths, conversationId, callId: requestId };
      previewPending.push(payload);
      for (const [id, listener] of listeners) if (listener.event === 'preview:open') callbackMap.get(listener.handlerId)?.({ event: 'preview:open', id, payload });
    };
    Object.assign(window, { __emitAgentPreview: emitPreview, __previewAcks: previewAcks, __externalOpens: () => externalOpens, __releasePreview: () => delayedPreview?.(), __cancelAgentPreview: (requestId: string) => {
      for (const [id, listener] of listeners) if (listener.event === 'preview:cancel') callbackMap.get(listener.handlerId)?.({ event: 'preview:cancel', id, payload: { requestId } });
    } });

    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      if (cmd === 'agent_chat_cmd') args = (args.request as Record<string, unknown>) ?? {};
      switch (cmd) {
        case 'prepare_html_preview_cmd': htmlOpens.push(args); return { previewId: 'html-test', path: args.path, url: 'http://nexa-test.localhost:12345/__nexa_bootstrap/test' };
        case 'open_agent_html_preview_cmd': {
          if (Object.keys(args).join(',') !== 'requestId') throw new Error('Only the authorized request ID may cross this boundary');
          const request = previewPending.find(request => request.requestId === args.requestId);
          if (!request) throw new Error('The preview request was cancelled');
          if (browserSession?.controlOwner.type === 'user') throw new Error('Browser control belongs to the user; wait until they hand it back');
          htmlOpens.push({ path: request.path, resourcePaths: request.resourcePaths });
          browserSession = { id: 'browser-agent', conversationId: request.conversationId, profileId: 'test', activeTabId: 'tab-a-new', tabs: [
            { id: 'tab-a-new', sessionId: 'browser-agent', url: 'http://nexa-test.localhost:12345/__nexa_bootstrap/test', title: 'index.html', active: true, loading: browserLoading, status: 'loading' },
            { id: 'tab-z-old', sessionId: 'browser-agent', url: 'http://nexa-test.localhost:12345/__nexa_bootstrap/test', title: 'older index.html', active: false, loading: true, status: 'loading' },
          ], controlOwner: { type: 'agent', callId: request.callId }, workspaceVisible: true, cleanupPending: false, visibilityRevision: 1, visibilityRequested: true };
          return { sessionId: browserSession.id, tabId: 'tab-a-new', readiness: 'opened' };
        }
        case 'present_agent_html_preview_cmd':
          if (Object.keys(args).join(',') !== 'requestId' || !previewPending.some(request => request.requestId === args.requestId)) throw new Error('Unauthorized presentation');
          return { sessionId: browserSession.id, tabId: 'tab-a-new', readiness: 'presented' };
        case 'browser_close_session_cmd':
          if (browserSession?.id !== args.sessionId) throw new Error('Wrong session');
          browserSession = null;
          return null;
        case 'release_html_preview_cmd': return null;
        case 'browser_active_session_cmd': return browserSession ? { ...browserSession, tabs: browserSession.tabs.map((tab: any) => ({ ...tab, loading: browserLoading })) } : null;
        case 'browser_create_session_cmd': {
          const input = args.input as any;
          browserSession = { id: 'browser-test', conversationId: input.conversationId, profileId: 'test', activeTabId: 'tab-html', tabs: [{ id: 'tab-html', sessionId: 'browser-test', url: input.url, title: 'index.html', active: true, loading: browserLoading, status: 'idle' }], controlOwner: { type: 'user' }, workspaceVisible: true, cleanupPending: false, visibilityRevision: 1, visibilityRequested: true };
          return browserSession;
        }
        case 'browser_open_tab_cmd': browserSession.tabs = [{ ...browserSession.tabs[0], url: args.url }]; return browserSession.tabs[0];
        case 'browser_set_bounds_cmd': return null;
        case 'pending_preview_requests_cmd': return previewPending;
        case 'acknowledge_preview_request_cmd': previewAcks.push(args.result as Record<string, unknown>); return null;
        case 'open_file_in_default_app': externalOpens++; return null;
        case 'plugin:event|listen': {
          const listenerId = listenerSeq++;
          listeners.set(listenerId, {
            event: String(args.event ?? ''),
            handlerId: Number(args.handler ?? 0),
          });
          return listenerId;
        }
        case 'plugin:event|unlisten':
          listeners.delete(Number(args.eventId ?? 0));
          return null;
        case 'get_wizard_state_cmd':
          return { completed: true, completedAt: nowIso };
        case 'list_agent_configs_cmd':
          return [clone(defaultAgentConfig)];
        case 'save_agent_config_cmd':
          return clone(defaultAgentConfig);
        case 'set_default_agent_config_cmd':
          return null;
        case 'get_model_context_window':
          return 1047576;
        case 'list_conversations_cmd':
          return Object.values(conversations).map(clone);
        case 'list_projects_cmd':
          return [];
        case 'get_conversation_cmd': {
          const id = String(args.id ?? '');
          return [clone(conversations[id]), clone(messagesByConversation[id] ?? [])] as const;
        }
        case 'get_conversation_turns_cmd':
        case 'get_agent_task_runs_cmd':
        case 'list_sources':
        case 'get_conversation_sources_cmd':
        case 'list_checkpoints_cmd':
        case 'list_user_memories_cmd':
        case 'list_skills_cmd':
        case 'list_builtin_skills_cmd':
        case 'list_mcp_servers_cmd':
          return [];
        case 'set_conversation_sources_cmd':
          window.__lastSourceIds = Array.isArray(args.sourceIds)
            ? args.sourceIds.map(String)
            : [];
          return null;
        case 'update_conversation_system_prompt_cmd':
        case 'update_conversation_collection_context_cmd':
        case 'compact_conversation_cmd':
        case 'agent_stop_cmd':
          return null;
        case 'get_index_stats':
          return { totalDocuments: 1, totalChunks: 1, ftsRows: 1 };
        case 'get_privacy_config':
          return { enabled: false, excludePatterns: [], redactPatterns: [] };
        case 'get_embedder_config_cmd':
          return {
            provider: 'tfidf',
            apiKey: '',
            apiBaseUrl: '',
            apiModel: '',
            localModel: '',
            modelPath: '',
            vectorDimensions: 384,
          };
        case 'get_ocr_config_cmd':
          return {
            enabled: false,
            minConfidence: 0.5,
            llmFallback: false,
            detectionLimit: 2048,
            useCls: false,
          };
        case 'check_ocr_models_cmd':
          return false;
          return 0;
        case 'plugin:dialog|open':
          return localStorage.getItem('e2e-picked-file');
        case 'read_generated_image_data_url_cmd':
          if (localStorage.getItem('e2e-delay-image') === '1') {
            await new Promise<void>(resolve => Object.assign(window, { __releasePreviewImage: resolve }));
          }
          return 'data:image/svg+xml;base64,' + btoa('<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="teal"/></svg>');
        case 'preview_file_cmd':
          window.__previewCalls!.push({ path: String(args.path), conversationId: args.conversationId as string | null | undefined });
          if (localStorage.getItem('e2e-delay-preview') === '1') await new Promise<void>(resolve => { delayedPreview = resolve; });
          if (String(args.path).endsWith('image.svg')) return { path: String(args.path),displayName:'image.svg',sourceId:null,agentEditAllowed:true,sourceName:'Temporary',extension:'.svg',mimeType:'image/svg+xml',kind:'image',content:null,editable:false,sizeBytes:90,hash:'metadata:image',lineCount:0,truncated:false,warning:null };
          if (String(args.path ?? '').endsWith('index.html')) {
            return {
              path: 'D:\\Vault\\web\\index.html',
              displayName: 'index.html',
              sourceId: 'src-web-preview',
              sourceName: 'Web Preview',
              extension: '.html',
              mimeType: 'text/html',
              kind: 'html',
              language: 'html',
              content: [
                '<!doctype html>',
                '<html>',
                '<head><style>body { font-family: sans-serif; color: #123456; }</style></head>',
                '<body><h1>Original preview</h1></body>',
                '</html>',
              ].join('\n'),
              encoding: 'utf-8',
              editable: true,
              sizeBytes: 156,
              modifiedAt: nowIso,
              hash: 'sha256-html-preview',
              lineCount: 5,
              truncated: false,
              warning: null,
              structuredPreview: null,
              renderedPreview: null,
              capabilities: {
                canRenderStructured: false,
                canExtractText: true,
                needsExternalRuntime: false,
                structuredUnavailableReason: null,
              },
            };
          }
          if (String(args.path ?? '').endsWith('structured-report.docx')) {
            return {
              path: 'D:\\Vault\\docs\\structured-report.docx',
              displayName: 'structured-report.docx',
              sourceId: 'src-office-docs',
              sourceName: 'Office Docs',
              extension: '.docx',
              mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
              kind: 'document',
              language: null,
              content: [
                'Quarterly Report',
                'Revenue increased for enterprise accounts.',
                'North America: $125K',
              ].join('\n'),
              encoding: 'extracted-text',
              editable: false,
              sizeBytes: 92000,
              modifiedAt: nowIso,
              hash: 'sha256-structured-report',
              officeSourceSha256: 'b'.repeat(64),
              lineCount: 3,
              truncated: false,
              warning: null,
              structuredPreview: {
                type: 'document',
                assets: [],
                blocks: [
                  {
                    type: 'heading',
                    sourceParagraph: 1,
                    level: 1,
                    alignment: null,
                    runs: [
                      {
                        text: 'Quarterly Report',
                        bold: true,
                        italic: false,
                        underline: false,
                        color: null,
                        backgroundColor: null,
                        fontSize: 'xlarge',
                        hyperlink: null,
                      },
                    ],
                  },
                  {
                    type: 'paragraph',
                    alignment: null,
                    runs: [
                      {
                        text: 'Revenue increased for enterprise accounts.',
                        bold: false,
                        italic: false,
                        underline: false,
                        color: null,
                        backgroundColor: null,
                        fontSize: null,
                        hyperlink: null,
                      },
                    ],
                  },
                  {
                    type: 'table',
                    rows: [
                      {
                        cells: [
                          {
                            blocks: [
                              {
                                type: 'paragraph',
                                alignment: null,
                                runs: [
                                  {
                                    text: 'Region',
                                    bold: true,
                                    italic: false,
                                    underline: false,
                                    color: null,
                                    backgroundColor: null,
                                    fontSize: null,
                                    hyperlink: null,
                                  },
                                ],
                              },
                            ],
                          },
                          {
                            blocks: [
                              {
                                type: 'paragraph',
                                alignment: null,
                                runs: [
                                  {
                                    text: 'Revenue',
                                    bold: true,
                                    italic: false,
                                    underline: false,
                                    color: null,
                                    backgroundColor: null,
                                    fontSize: null,
                                    hyperlink: null,
                                  },
                                ],
                              },
                            ],
                          },
                        ],
                      },
                      {
                        cells: [
                          {
                            blocks: [
                              {
                                type: 'paragraph',
                                alignment: null,
                                runs: [
                                  {
                                    text: 'North America',
                                    bold: false,
                                    italic: false,
                                    underline: false,
                                    color: null,
                                    backgroundColor: null,
                                    fontSize: null,
                                    hyperlink: null,
                                  },
                                ],
                              },
                            ],
                          },
                          {
                            blocks: [
                              {
                                type: 'paragraph',
                                alignment: null,
                                runs: [
                                  {
                                    text: '$125K',
                                    bold: false,
                                    italic: false,
                                    underline: false,
                                    color: null,
                                    backgroundColor: null,
                                    fontSize: null,
                                    hyperlink: null,
                                  },
                                ],
                              },
                            ],
                          },
                        ],
                      },
                    ],
                  },
                ],
              },
              renderedPreview: null,
              capabilities: {
                canRenderStructured: true,
                canExtractText: true,
                needsExternalRuntime: false,
                structuredUnavailableReason: null,
              },
            };
          }
          if (String(args.path ?? '').endsWith('budget.xlsx')) {
            return {
              path: 'D:\\Vault\\sheets\\budget.xlsx',
              displayName: 'budget.xlsx',
              sourceId: 'src-office-docs',
              sourceName: 'Office Docs',
              extension: '.xlsx',
              mimeType: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
              kind: 'document',
              language: null,
              content: ['Name\tTotal', 'Q1\t3'].join('\n'),
              encoding: 'extracted-text',
              editable: false,
              sizeBytes: 64000,
              modifiedAt: nowIso,
              hash: 'sha256-budget',
              lineCount: 2,
              truncated: false,
              warning: null,
              structuredPreview: {
                type: 'workbook',
                truncated: false,
                limits: { maxSheets: 20, maxRows: 500, maxColumns: 60 },
                sheets: [
                  {
                    name: 'Summary',
                    index: 0,
                    rowCount: 3,
                    columnCount: 2,
                    previewRowCount: 3,
                    styles: { 1: { numberFormat: '0.0,,"M"' }, 2: { numberFormat: '#,##0,' } },
                    previewColumnCount: 2,
                    truncated: false,
                    mergedRanges: [{ startRow: 0, startColumn: 0, endRow: 0, endColumn: 1 }],
                    cells: [
                      { row: 2, column: 0, value: '123456789', dataType: 'number', style: 1 },
                      { row: 2, column: 1, value: '123456789', dataType: 'number', style: 2 },
                      { row: 0, column: 0, value: 'Name', dataType: 'string', formula: null },
                      { row: 0, column: 1, value: 'Total', dataType: 'string', formula: null },
                      { row: 1, column: 0, value: 'Q1', dataType: 'string', formula: null },
                      { row: 1, column: 1, value: '3', dataType: 'number', formula: '1+2' },
                    ],
                  },
                  {
                    name: 'Detail',
                    index: 1,
                    rowCount: 1,
                    columnCount: 1,
                    previewRowCount: 1,
                    previewColumnCount: 1,
                    truncated: false,
                    mergedRanges: [],
                    cells: [{ row: 0, column: 0, value: 'Detail row', dataType: 'string', formula: null }],
                  },
                ],
              },
              renderedPreview: null,
              capabilities: {
                canRenderStructured: true,
                canExtractText: true,
                needsExternalRuntime: false,
                structuredUnavailableReason: null,
              },
            };
          }
          if (String(args.path ?? '').endsWith('office-proposal.docx')) {
            return {
              path: 'D:\\Vault\\docs\\office-proposal.docx',
              displayName: 'office-proposal.docx',
              sourceId: 'src-office-docs',
              agentEditAllowed: true,
              sourceName: 'Office Docs',
              extension: '.docx',
              mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
              kind: 'document',
              language: null,
              content: [
                'Executive Summary',
                'The team needs a softer launch statement for enterprise buyers.',
                'Budget remains unchanged.',
              ].join('\n'),
              encoding: 'extracted-text',
              editable: false,
              sizeBytes: 114000,
              modifiedAt: nowIso,
              hash: 'sha256-office-proposal',
              lineCount: 3,
              truncated: false,
              warning: null,
              structuredPreview: null,
              renderedPreview: null,
              capabilities: {
                canRenderStructured: false,
                canExtractText: true,
                needsExternalRuntime: false,
                structuredUnavailableReason: null,
              },
            };
          }
          return {
            path: 'D:\\Vault\\notes\\agent-edit.md',
            displayName: 'agent-edit.md',
            sourceId: localStorage.getItem('e2e-unindexed-file') ? null : 'src-agent-edit',
            agentEditAllowed: !localStorage.getItem('e2e-restricted-file'),
            sourceName: 'Notes',
            extension: '.md',
            mimeType: 'text/markdown',
            kind: 'markdown',
            language: 'markdown',
            content: [
              '# Release Notes',
              '',
              'Alpha is ready.',
              'Beta needs a clearer action item before launch.',
              'Gamma is stable.',
              '',
              '[OpenAI](https://openai.com/file-preview)',
            ].join('\n'),
            encoding: 'utf-8',
            editable: true,
            sizeBytes: 128,
            modifiedAt: nowIso,
            hash: 'sha256-agent-edit',
            lineCount: 7,
            truncated: false,
            warning: null,
            structuredPreview: null,
            renderedPreview: null,
            capabilities: {
              canRenderStructured: false,
              canExtractText: true,
              needsExternalRuntime: false,
              structuredUnavailableReason: null,
            },
          };
        case 'create_conversation_cmd': {
          const id = 'conv-agent-edit-created';
          const conversation: Conversation = {
            id,
            title: 'Selected text edit',
            provider: String(args.provider ?? 'open_ai'),
            model: String(args.model ?? 'gpt-4.1'),
            systemPrompt: String(args.systemPrompt ?? ''),
            createdAt: nowIso,
            updatedAt: nowIso,
          };
          conversations[id] = conversation;
          messagesByConversation[id] = [];
          return clone(conversation);
        }
        case 'agent_chat_cmd': {
          const conversationId = String(args.conversationId ?? '');
          const message = String(args.message ?? '');
          window.__lastAgentPrompt = message;
          messagesByConversation[conversationId] = [
            ...(messagesByConversation[conversationId] ?? []),
            {
              id: nextId('m-user'),
              conversationId,
              role: 'user',
              content: message,
              toolCallId: null,
              toolCalls: [],
              artifacts: null,
              tokenCount: 0,
              createdAt: new Date().toISOString(),
              sortOrder: 0,
              thinking: null,
              imageAttachments: null,
            },
          ];
          return null;
        }
        default:
          return null;
      }
    };

    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke,
      transformCallback: (callback: (event: unknown) => void) => {
        const id = callbackSeq++;
        callbackMap.set(id, callback);
        return id;
      },
      unregisterCallback: (id: number) => {
        callbackMap.delete(id);
      },
      convertFileSrc: (filePath: string) => filePath,
    };

    (window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, eventId: number) => {
        listeners.delete(eventId);
      },
    };
  });
});

test('CRLF preview selects the requested line and preserves exact text in agent handoff',async({page})=>{
  await page.goto('/chat/conv-agent-edit');
  // Install the CRLF override after startup has mounted this conversation.
  // The selection assertion should measure the preview, not cold app loading.
  await page.getByRole('button', {name:/agent-edit\.md/i}).waitFor();
  await page.evaluate(()=>{
    const runtime=(window as any).__TAURI_INTERNALS__;
    const original=runtime.invoke;
    runtime.invoke=async(command:string,args:unknown)=>{
      const result=await original(command,args);
      return command==='preview_file_cmd' ? {...result,content:'---\r\ntitle: Fixture\r\n---\r\nfirst\r\nANCHOR\r\nlast',lineCount:6} : result;
    };
    (window as any).__emitAgentPreview('crlf-line','D:\\Vault\\notes\\agent-edit.md',5);
  });
  const text=page.getByTestId('file-preview-text-view');
  await text.waitFor();
  await expect.poll(()=>text.evaluate(node=>{const input=node as HTMLTextAreaElement;return input.value.slice(input.selectionStart,input.selectionEnd);})).toBe('ANCHOR');
  await expect.poll(()=>page.evaluate(()=>(window as any).__previewAcks[0]?.receipt?.displayMode)).toBe('text');
  await page.getByTestId('file-preview-agent-instruction').fill('Clarify the selected word.');
  await page.getByTestId('file-preview-agent-send').click();
  await expect.poll(()=>page.evaluate(()=>window.__lastAgentPrompt??'')).toContain('Line range: 5');
  expect(await page.evaluate(()=>window.__lastAgentPrompt??'')).toMatch(/\nANCHOR\n/);
});

test('windowed citation selections show and copy source line numbers', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  await page.evaluate(() => {
    const runtime = (window as any).__TAURI_INTERNALS__;
    const invoke = runtime.invoke;
    runtime.invoke = async (command: string, args: { startLine?: number }) => {
      const result = await invoke(command, args);
      if (command !== 'preview_file_cmd' || args.startLine !== 110001) return result;
      return { ...result, path: 'D:/Vault/notes/audit.log', displayName: 'audit.log', extension: '.log',
        kind: 'text', editable: false, agentEditAllowed: false, content: 'One\r\nTwo\r\nLater',
        firstLine: 110001, lineCount: 3, truncated: true, hash: 'a'.repeat(64) };
    };
    Object.defineProperty(navigator, 'clipboard', { value: {
      writeText: async (text: string) => { (window as any).__copiedRequest = text; },
    } });
  });
  await page.getByRole('button', { name: 'Late log passage' }).click();
  await expect(page.getByText(/lines 110001-110002/)).toBeVisible();
  await expect(page.getByTestId('file-preview-agent-send')).toBeDisabled();
  await page.getByTestId('file-preview-agent-copy').click();
  const prompt = await page.evaluate(() => (window as any).__copiedRequest);
  expect(prompt).toContain('line range: 110001-110002');
  expect(prompt).toContain('Preview character range: 0-8');
  expect(prompt).toContain('One\r\nTwo');
});

test('opens an agent-requested preview once and acknowledges the actual line selection',async({page})=>{
  await page.goto('/chat/conv-agent-edit');
  await page.evaluate(()=>{
    const emit=(window as unknown as {__emitAgentPreview:(id:string,path:string,line:number)=>void}).__emitAgentPreview;
    emit('preview-line','D:\\Vault\\notes\\agent-edit.md',4);emit('preview-line','D:\\Vault\\notes\\agent-edit.md',4);
  });
  const text=page.getByTestId('file-preview-text-view');
  await expect(text).toBeVisible();
  await expect.poll(()=>text.evaluate(node=>{const input=node as HTMLTextAreaElement;return input.value.slice(input.selectionStart,input.selectionEnd);})).toBe('Beta needs a clearer action item before launch.');
  await expect.poll(()=>page.evaluate(()=>(window as unknown as {__previewAcks:unknown[]}).__previewAcks.length)).toBe(1);
  expect(await page.evaluate(()=>(window as unknown as {__externalOpens:()=>number}).__externalOpens())).toBe(0);
});

for (const owner of ['conv-background', null]) {
test(`agent-requested preview preserves ${owner ?? 'unscoped'} ownership through reload`, async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  await expect(page.getByRole('button', { name: /agent-edit\.md/i })).toBeVisible();
  await page.evaluate(conversationId => {
    const emit = (window as unknown as { __emitAgentPreview: (id: string, path: string, line: number, resources: string[], owner: string | null) => void }).__emitAgentPreview;
    emit('background-scope', 'D:\\Vault\\notes\\agent-edit.md', 4, [], conversationId);
  }, owner);
  await expect(page.getByTestId('file-preview-text-view')).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__previewCalls)).toEqual([
    { path: 'D:\\Vault\\notes\\agent-edit.md', conversationId: owner },
  ]);
  await page.getByRole('button', { name: 'Reload', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__previewCalls)).toEqual([
    { path: 'D:\\Vault\\notes\\agent-edit.md', conversationId: owner },
    { path: 'D:\\Vault\\notes\\agent-edit.md', conversationId: owner },
  ]);
  await expect(page).toHaveURL(/\/chat\/conv-agent-edit$/);
});
}

test('blocks agent navigation when the preview contains unsaved edits',async({page})=>{
  await page.goto('/chat/conv-agent-edit');
  await page.getByRole('button',{name:/agent-edit\.md/i}).click();
  await page.getByTestId('file-preview-editor').fill('Unsaved human correction');
  await page.evaluate(()=>(window as unknown as {__emitAgentPreview:(id:string,path:string)=>void}).__emitAgentPreview('blocked','D:\\Vault\\web\\index.html'));
  await expect.poll(()=>page.evaluate(()=>(window as unknown as {__previewAcks:{error?:string}[]}).__previewAcks[0]?.error)).toContain('unsaved edits');
  await expect(page.getByTestId('file-preview-editor')).toHaveValue('Unsaved human correction');
  expect(await page.evaluate(()=>(window as unknown as {__externalOpens:()=>number}).__externalOpens())).toBe(0);
});

test('does not reopen a preview after the agent cancels a pending load',async({page})=>{
  await page.goto('/chat/conv-agent-edit');
  await page.evaluate(()=>{localStorage.setItem('e2e-delay-preview','1');(window as unknown as {__emitAgentPreview:(id:string,path:string)=>void}).__emitAgentPreview('cancelled','D:\\Vault\\notes\\agent-edit.md');});
  await expect(page.getByRole('dialog', { name: 'File Preview', exact: true })).toBeVisible();
  await page.evaluate(()=>{(window as unknown as {__cancelAgentPreview:(id:string)=>void}).__cancelAgentPreview('cancelled');(window as unknown as {__releasePreview:()=>void}).__releasePreview();});
  await expect(page.getByRole('dialog', { name: 'File Preview', exact: true })).toHaveCount(0);
  expect(await page.evaluate(()=>(window as unknown as {__previewAcks:unknown[]}).__previewAcks.length)).toBe(0);
});

test('opens an image inside Nexa and acknowledges only after decoding',async({page})=>{
  await page.goto('/chat/conv-agent-edit');
  await page.evaluate(()=>{
    localStorage.setItem('e2e-delay-image','1');
    (window as unknown as {__emitAgentPreview:(id:string,path:string)=>void}).__emitAgentPreview('image','/image.svg');
  });
  await expect.poll(()=>page.evaluate(()=>typeof (window as unknown as {__releasePreviewImage?:()=>void}).__releasePreviewImage)).toBe('function');
  expect(await page.evaluate(()=>(window as unknown as {__previewAcks:unknown[]}).__previewAcks.length)).toBe(0);
  await page.evaluate(()=>(window as unknown as {__releasePreviewImage:()=>void}).__releasePreviewImage());
  await expect(page.getByTestId('file-preview-media').getByRole('img')).toBeVisible();
  await expect.poll(()=>page.getByTestId('file-preview-media').getByRole('img').evaluate(image=>(image as HTMLImageElement).naturalWidth)).toBe(40);
  await expect.poll(()=>page.evaluate(()=>(window as unknown as {__previewAcks:{receipt?:{kind:string}}[]}).__previewAcks[0]?.receipt?.kind)).toBe('image');
  expect(await page.evaluate(()=>(window as unknown as {__externalOpens:()=>number}).__externalOpens())).toBe(0);
});

for (const mode of ['indexed', 'unindexed-open', 'unindexed-restricted']) {
const unindexed = mode !== 'indexed';
const restricted = mode === 'unindexed-restricted';
test(`${restricted ? 'explains existing agent access restrictions for' : 'sends an exact selected file range to the agent edit flow for'} ${mode} files`, async ({ page }) => {
  if (unindexed) await page.addInitScript(() => localStorage.setItem('e2e-unindexed-file', '1'));
  if (restricted) await page.addInitScript(() => localStorage.setItem('e2e-restricted-file', '1'));
  await page.goto('/chat/conv-agent-edit');

  await page.getByRole('button', { name: /agent-edit\.md/i }).click();
  await expect(page.getByRole('dialog', { name: 'File Preview', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Edit', exact: true }).click();

  const editor = page.getByTestId('file-preview-editor');
  await expect(editor).toHaveValue(/Beta needs a clearer action item before launch\./);

  await editor.evaluate((node) => {
    const textarea = node as HTMLTextAreaElement;
    const selected = 'Beta needs a clearer action item before launch.';
    const start = textarea.value.indexOf(selected);
    textarea.focus();
    textarea.setSelectionRange(start, start + selected.length);
    textarea.dispatchEvent(new Event('select', { bubbles: true }));
    textarea.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
  });

  await expect(page.getByTestId('file-preview-agent-panel')).toBeVisible();
  await expect(page.getByText(/Selected 47 chars/)).toBeVisible();
  if (restricted) {
    await expect(page.getByTestId('file-preview-agent-send')).toBeDisabled();
    await expect(page.getByText(/This file is outside the agent’s allowed directories/)).toBeVisible();
    await page.getByTestId('file-preview-agent-instruction').fill('Make this clearer.');
    await page.getByTestId('file-preview-agent-instruction').press('Enter');
    await expect(page.getByRole('dialog', { name: 'File Preview', exact: true })).toBeVisible();
    expect(await page.evaluate(() => window.__lastAgentPrompt ?? '')).toBe('');
    await expect(editor).toBeEditable();
    return;
  }

  await page
    .getByTestId('file-preview-agent-instruction')
    .fill('Make this a direct launch checklist item.');
  await page.getByTestId('file-preview-agent-send').click();

  await expect
    .poll(() => page.evaluate(() => window.__lastAgentPrompt ?? ''), {
      timeout: 10_000,
    })
    .toContain('Make this a direct launch checklist item.');

  const prompt = await page.evaluate(() => window.__lastAgentPrompt ?? '');
  expect(prompt).toContain('File: D:\\Vault\\notes\\agent-edit.md');
  expect(prompt).toContain('Line range: 4');
  expect(prompt).toContain('Beta needs a clearer action item before launch.');
  expect(prompt).toContain('Use read_file first');
  expect(prompt).toContain('Use edit_file to modify the file');

  await expect
    .poll(() => page.evaluate(() => window.__lastSourceIds ?? []))
    .toEqual(unindexed ? [] : ['src-agent-edit']);
});
}

test('renders dedicated SVG icons for code and document file badges', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');

  const pythonBadge = page.locator('[data-file-icon="python"]');
  const pdfBadge = page.locator('[data-file-icon="pdf"]');
  await expect(pythonBadge).toContainText('server.py');
  await expect(pdfBadge).toContainText('manual.pdf');
  await expect(page.locator('[data-file-icon="markdown"]')).toContainText('agent-edit.md');
  await expect(page.locator('[data-file-icon="word"]')).toHaveCount(2);
  await expect(page.locator('[data-file-icon="excel"]')).toContainText('budget.xlsx');
  await expect(pythonBadge.locator('svg')).toHaveCount(1);
  await expect(pdfBadge.locator('svg')).toHaveCount(1);
  await expect(pythonBadge).toHaveAttribute('data-file-treatment', 'brand-accent');
  await expect(pythonBadge.locator('[data-file-icon-accent="true"]')).toHaveCount(1);
  await expect(pythonBadge.locator('svg')).toHaveCSS('color', 'rgb(55, 118, 171)');
  await expect(pdfBadge).toHaveAttribute('data-file-treatment', 'mono');
});

test('opens file preview as a large panel and closes it from outside clicks', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');

  await page.getByRole('button', { name: /agent-edit\.md/i }).click();

  const previewPanel = page.getByRole('dialog', { name: 'File Preview', exact: true });
  await expect(previewPanel).toBeVisible();
  await expect
    .poll(async () => {
      const box = await previewPanel.boundingBox();
      return box?.width ?? 0;
    })
    .toBeGreaterThan(800);

  const titlebar = await page.getByTestId('app-titlebar').boundingBox();
  const panel = await previewPanel.boundingBox();
  expect(panel!.y).toBeGreaterThanOrEqual(titlebar!.y + titlebar!.height);
  const closeButton = previewPanel.getByRole('button', { name: 'Close', exact: true });
  await expect(closeButton).toBeInViewport();
  await closeButton.click({ trial: true });

  await page.getByTestId('file-preview-backdrop').click({ position: { x: 32, y: 120 } });
  await expect(previewPanel).toBeHidden();
});

test('opens the preview panel from the titlebar without a chat file link', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  const toggle = page.getByTestId('file-preview-toggle');
  await expect(toggle).toBeVisible();
  await toggle.click();
  const panel = page.getByRole('dialog', { name: 'File Preview', exact: true });
  await expect(panel).toBeVisible();
  await expect(panel.getByText('Open a file to preview its contents or edit text and code.')).toBeVisible();
  await panel.getByRole('button', { name: 'Open presentation' }).click();
  await expect(panel.getByRole('button', { name: 'Open spreadsheet' })).toBeEnabled();
  await expect(panel.getByRole('button', { name: 'Open file…', exact: true }).last()).toBeVisible();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await toggle.click();
  await expect(panel).toBeHidden();
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
});

test('chooses a file from the panel and reopens the current file with keyboard access', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  await page.evaluate(() => localStorage.setItem('e2e-picked-file', 'D:\\Vault\\notes\\agent-edit.md'));
  const toggle = page.getByTestId('file-preview-toggle');
  await toggle.click();
  const panel = page.getByRole('dialog', { name: 'File Preview', exact: true });
  await panel.getByRole('button', { name: 'Open file…', exact: true }).last().click();
  await expect(page.getByTestId('file-preview-editor')).toHaveValue(/Alpha is ready/);
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await expect(toggle).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('file-preview-editor')).toHaveValue(/Alpha is ready/);

  await page.getByTestId('file-preview-editor').fill('Keep my unsaved draft');
  await page.evaluate(() => localStorage.removeItem('e2e-picked-file'));
  await panel.getByRole('button', { name: 'Open file…', exact: true }).click();
  await expect(page.getByTestId('file-preview-editor')).toHaveValue('Keep my unsaved draft');
});

test('keeps preview controls below changing titlebar heights and inside narrow windows', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 480, height: 700 });
  await page.goto('/chat/conv-agent-edit');
  await page.getByRole('button', { name: /agent-edit\.md/i }).click();
  const panel = page.getByRole('dialog', { name: 'File Preview', exact: true });
  await expect(panel).toBeVisible();
  for (const titlebarHeight of ['2.25rem', '3rem']) {
    await page.evaluate(value => document.documentElement.style.setProperty('--theme-titlebar-height', value), titlebarHeight);
    const titlebar = await page.getByTestId('app-titlebar').boundingBox();
    await expect.poll(async () => (await panel.boundingBox())!.y).toBe(titlebar!.y + titlebar!.height);
    await expect.poll(() => panel.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1);
    await expect.poll(async () => (await panel.boundingBox())!.x).toBeGreaterThanOrEqual(0);
    await expect.poll(async () => {
      const box = await panel.boundingBox();
      return box!.x + box!.width;
    }).toBeLessThanOrEqual(480);
    await panel.getByRole('button', { name: 'Close', exact: true }).click({ trial: true });
    await expect(page.getByTestId('file-preview-toggle')).toBeInViewport();
  }
  await page.screenshot({ path: testInfo.outputPath('preview-narrow.png') });
});

test('a delayed file choice cannot reopen a panel the user has closed', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  await page.evaluate(() => {
    const runtime = (window as any).__TAURI_INTERNALS__;
    const original = runtime.invoke;
    runtime.invoke = (command: string, args: unknown) => command === 'plugin:dialog|open'
      ? new Promise(resolve => { (window as any).__finishFileChoice = resolve; })
      : original(command, args);
  });
  await page.getByTestId('file-preview-toggle').click();
  const panel = page.getByRole('dialog', { name: 'File Preview', exact: true });
  await panel.getByRole('button', { name: 'Open file…', exact: true }).last().click();
  await expect.poll(() => page.evaluate(() => typeof (window as any).__finishFileChoice)).toBe('function');
  await panel.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(panel).toBeHidden();
  await page.evaluate(() => (window as any).__finishFileChoice('D:\\Vault\\notes\\agent-edit.md'));
  await expect(page.getByTestId('file-preview-toggle')).toHaveAttribute('aria-expanded', 'false');
  await page.getByTestId('file-preview-toggle').click();
  await expect(panel.getByText('Open a file to preview its contents or edit text and code.')).toBeVisible();
});

test('keeps the file panel and unsaved draft when dismissing its image viewer', async ({ page }) => {
  await page.route('https://example.test/preview-diagram.png', route => route.fulfill({
    contentType: 'image/svg+xml',
    body: '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60"><rect width="80" height="60" fill="teal"/></svg>',
  }));
  await page.goto('/chat/conv-agent-edit');
  await page.getByRole('button', { name: /agent-edit\.md/i }).click();
  const panel = page.getByRole('dialog', { name: 'File Preview', exact: true });
  const draft = '![Preview diagram](https://example.test/preview-diagram.png)';
  await page.getByTestId('file-preview-editor').fill(draft);
  await panel.getByRole('button', { name: 'Preview', exact: true }).click();
  await panel.getByRole('button', { name: 'Preview: Preview diagram', exact: true }).click();
  const lightbox = page.getByTestId('image-lightbox');
  await expect(lightbox).toBeVisible();
  await page.keyboard.press('Tab');
  await expect.poll(() => lightbox.evaluate(element => element.contains(document.activeElement))).toBe(true);
  let discardPrompts = 0;
  page.on('dialog', async dialog => { discardPrompts++; await dialog.dismiss(); });
  await page.keyboard.press('Escape');
  await expect(lightbox).toBeHidden();
  await expect(panel).toBeVisible();
  expect(discardPrompts).toBe(0);
  await panel.getByRole('button', { name: 'Edit', exact: true }).click();
  await expect(page.getByTestId('file-preview-editor')).toHaveValue(draft);
});

test('opens HTML through the built-in browser and acknowledges the exact presented tab', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  await page.getByRole('button', { name: /index\.html/i }).click();
  await expect(page.getByRole('dialog', { name: 'File Preview', exact: true })).toBeHidden();
  await expect.poll(() => page.evaluate(() => (window as any).__htmlOpens.length)).toBe(1);
  await expect(page.getByTestId('file-preview-html-preview')).toHaveCount(0);
  await page.evaluate(() => { (window as any).__returnBrowserToAgent(); (window as any).__holdBrowserLoad(); (window as any).__emitAgentPreview('html-agent', 'D:\\Vault\\web\\index.html', null, ['D:\\Vault\\web\\assets\\main.js']); });
  await expect.poll(() => page.evaluate(() => (window as any).__htmlOpens.length)).toBe(2);
  expect(await page.evaluate(() => (window as any).__htmlOpens[0].resourcePaths)).toEqual([]);
  expect(await page.evaluate(() => (window as any).__htmlOpens[1].resourcePaths)).toEqual(['D:\\Vault\\web\\assets\\main.js']);
  await expect.poll(() => page.evaluate(() => (window as any).__previewAcks[0]?.receipt?.displayMode)).toBe('browser');
  expect(await page.evaluate(() => (window as any).__previewAcks[0].receipt.browser)).toEqual({ sessionId: 'browser-agent', tabId: 'tab-a-new', readiness: 'presented' });
  expect(await page.evaluate(() => (window as any).__externalOpens())).toBe(0);
});

test('keeps an agent HTML tab usable without waiting for background resources to finish', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  await page.evaluate(() => {
    (window as any).__holdBrowserLoad();
    (window as any).__emitAgentPreview('html-continuity', 'D:\\Vault\\web\\index.html', null, []);
  });
  await expect.poll(() => page.evaluate(() => (window as any).__htmlOpens.length)).toBe(1);
  await expect.poll(() => page.evaluate(() => (window as any).__previewAcks[0]?.receipt?.displayMode), {
    timeout: 2_000,
  }).toBe('browser');
  await expect(page.getByTestId('browser-dock')).toBeVisible();
  expect(await page.evaluate(() => (window as any).__browserSession().controlOwner.type)).toBe('agent');
  expect(await page.evaluate(() => (window as any).__browserSession().tabs[0].loading)).toBe(true);
  expect(await page.evaluate(() => (window as any).__externalOpens())).toBe(0);
});

test('closing during an agent HTML launch retires the committed tab without waiting for presentation', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  await page.evaluate(() => {
    const fixture = window as any;
    const invoke = fixture.__TAURI_INTERNALS__.invoke;
    fixture.__browserSteps = [];
    fixture.__TAURI_INTERNALS__.invoke = async (cmd: string, args: Record<string, unknown>) => {
      if (cmd === 'open_agent_html_preview_cmd') {
        await new Promise<void>(resolve => { fixture.__commitPreview = resolve; });
      }
      if (cmd === 'present_agent_html_preview_cmd') throw new Error('The hidden surface cannot be presented');
      if (cmd === 'browser_close_session_cmd') fixture.__browserSteps.push(args.sessionId);
      return invoke(cmd, args);
    };
    fixture.__emitAgentPreview('html-closing', 'D:\\Vault\\web\\index.html');
  });
  const dock = page.getByTestId('browser-dock');
  await expect(dock).toBeVisible();
  await dock.getByRole('button', { name: 'Close Browser Workspace', exact: true }).click();
  await expect(dock).toHaveCount(0);
  await page.evaluate(() => (window as any).__commitPreview());
  await expect.poll(() => page.evaluate(() => (window as any).__browserSteps)).toEqual(['browser-agent']);
  await expect.poll(() => page.evaluate(() => (window as any).__previewAcks[0]?.error)).toContain('closed');
  expect(await page.evaluate(() => (window as any).__browserSession())).toBeNull();
  await expect(dock).toHaveCount(0);
});

test('does not take browser control back from the user for an agent HTML preview', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');
  await page.getByRole('button', { name: /index\.html/i }).click();
  await expect(page.getByTestId('browser-dock')).toBeVisible();
  await page.evaluate(() => (window as any).__emitAgentPreview('html-takeover', 'D:\\Vault\\web\\index.html'));
  await expect.poll(() => page.evaluate(() => (window as any).__previewAcks[0]?.error)).toContain('control belongs to the user');
  expect(await page.evaluate(() => (window as any).__browserSession().controlOwner.type)).toBe('user');
  expect(await page.evaluate(() => (window as any).__htmlOpens.length)).toBe(1);
});

test('closes file preview only after a dirty web link is confirmed and routed', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');

  await page.getByRole('button', { name: /agent-edit\.md/i }).click();
  const previewPanel = page.getByRole('dialog', { name: 'File Preview', exact: true });
  await expect(previewPanel).toBeVisible();

  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  await page.getByTestId('file-preview-editor').fill('# Unsaved release notes\n\n[OpenAI](https://openai.com/file-preview)');
  await page.getByRole('button', { name: 'Preview', exact: true }).click();

  page.once('dialog', async (dialog) => {
    expect(dialog.type()).toBe('confirm');
    await dialog.dismiss();
  });
  await page.getByRole('link', { name: 'OpenAI' }).click();
  await expect(previewPanel).toBeVisible();
  await expect(page.getByTestId('browser-dock')).toHaveCount(0);

  page.once('dialog', async (dialog) => {
    expect(dialog.type()).toBe('confirm');
    await dialog.accept();
  });
  await page.getByRole('link', { name: 'OpenAI' }).click();
  await expect(previewPanel).toBeHidden();
  await expect(page.getByTestId('browser-dock')).toBeVisible();
});

test('renders structured DOCX without requesting layout rendering', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');

  await page.getByRole('button', { name: /structured-report\.docx/i }).click();
  await expect(page.getByRole('dialog', { name: 'File Preview', exact: true })).toBeVisible();
  await expect(page.getByTestId('file-preview-structured-document')).toBeVisible();
  await expect(page.getByTestId('file-preview-structured-document')).toContainText('Quarterly Report');
  await expect(page.getByTestId('file-preview-structured-document')).toContainText('North America');
  await expect(page.getByTestId('file-preview-rendered-content')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Layout', exact: true })).toHaveCount(0);
  const heading = page.locator('[data-docx-paragraph="1"]').first();
  await heading.evaluate(node => {
    const range = document.createRange();
    range.selectNodeContents(node);
    const selection = window.getSelection()!;
    selection.removeAllRanges();
    selection.addRange(range);
    node.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
  });
  await page.getByTestId('file-preview-agent-send').click();
  await expect.poll(() => page.evaluate(() => window.__lastAgentPrompt ?? '')).toContain('"paragraph":1');
  const request = await page.evaluate(() => window.__lastAgentPrompt ?? '');
  expect(request).toContain('word/document.xml');
  expect(request).toContain('SHA-256 ' + 'b'.repeat(64));
  expect(request).toContain('Quarterly Report');

});

test('renders structured XLSX sheets, formulas, and extracted text fallback', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');

  await page.getByRole('button', { name: /budget\.xlsx/i }).click();
  await expect(page.getByRole('dialog', { name: 'File Preview', exact: true })).toBeVisible();

  const workbook = page.getByTestId('file-preview-workbook');
  await expect(workbook).toBeVisible();
  await expect(workbook).toContainText('Summary');
  await expect(workbook).toContainText('Q1');
  await expect(workbook.locator('[data-cell-address="A3"]')).toHaveText('123.5M');
  await expect(workbook.locator('[data-cell-address="B3"]')).toHaveText('123,457');
  await expect(workbook).toContainText('fx');
  await expect(workbook).toContainText('3');

  await page.getByRole('button', { name: 'Detail', exact: true }).click();
  await expect(workbook).toContainText('Detail row');

  await page.getByRole('button', { name: 'Extracted Text', exact: true }).click();
  await expect(page.getByTestId('file-preview-text-view')).toHaveValue(/Name/);
  await expect(page.getByTestId('file-preview-text-view')).toHaveValue(/Q1/);
});

test('shows the agent panel for read-only extracted Office text and routes to the guarded Office editor', async ({ page }) => {
  await page.goto('/chat/conv-agent-edit');

  await page.getByRole('button', { name: /office-proposal\.docx/i }).click();
  await expect(page.getByRole('dialog', { name: 'File Preview', exact: true })).toBeVisible();
  await expect(page.getByText('Read-only')).toBeVisible();

  const readable = page.getByTestId('file-preview-readable-content');
  await expect(readable).toContainText('softer launch statement');
  await readable.evaluate((node) => {
    const codeNodes = Array.from(node.querySelectorAll('code'));
    const target = codeNodes.find((candidate) =>
      candidate.textContent?.includes('softer launch statement'),
    );
    if (!target?.firstChild) {
      throw new Error('target text node not found');
    }
    const text = target.textContent ?? '';
    const selected = 'The team needs a softer launch statement for enterprise buyers.';
    const start = text.indexOf(selected);
    const range = document.createRange();
    range.setStart(target.firstChild, start);
    range.setEnd(target.firstChild, start + selected.length);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    node.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
  });

  await expect(page.getByTestId('file-preview-agent-panel')).toBeVisible();
  await page
    .getByTestId('file-preview-agent-instruction')
    .fill('Make this more confident but still enterprise-safe.');
  await page.getByTestId('file-preview-agent-send').click();

  await expect
    .poll(() => page.evaluate(() => window.__lastAgentPrompt ?? ''), {
      timeout: 10_000,
    })
    .toContain('office_artifact');

  const prompt = await page.evaluate(() => window.__lastAgentPrompt ?? '');
  expect(prompt).toContain('File: D:\\Vault\\docs\\office-proposal.docx');
  expect(prompt).toMatch(/(lines?|range) 2/i);
  expect(prompt).toContain('The team needs a softer launch statement for enterprise buyers.');
  expect(prompt).toContain('preconditions.sourceSha256');
  expect(prompt).toContain('inspect');
  expect(prompt).not.toContain('run_shell');
  expect(prompt).not.toContain('edit_document');
  expect(prompt).not.toContain('Use edit_file to modify the file');

  await expect
    .poll(() => page.evaluate(() => window.__lastSourceIds ?? []))
    .toEqual(['src-office-docs']);
});
