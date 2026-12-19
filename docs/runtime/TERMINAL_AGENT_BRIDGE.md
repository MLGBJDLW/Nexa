# Terminal and Agent Bridge

[Documentation](../README.md) / [Category overview](README.md)

The Chat terminal is a real interactive PTY owned by the user interface. Each
session may be linked to the conversation that created it so terminal context
and agent context can meet without turning the terminal into a hidden agent
process.

## User interaction

- `Ctrl+C`/`Cmd+C` copies when the terminal has a selection.
- With no selection, `Ctrl+C` is sent to the PTY as an interrupt.
- `Cmd+V` or `Ctrl+Shift+V` pastes into the PTY.
- Selecting terminal text exposes actions to copy it or insert a
  `<terminal_selection>` block into the active chat prompt.
- `Ctrl+J` or `Cmd+J` hides or shows the dock while the PTY keeps running.
- The close button stops the selected terminal. Other sessions stay available.
  If stopping fails, the dock keeps the session available for another attempt.
- Closing during startup or restoration targets the pending terminal. When
  switching PTYs, input and selection transfer wait for the new view. When
  reopening the same PTY, keyboard interrupts work immediately. A paste waits
  for terminal modes to be restored and stays ahead of a following Enter.

This keeps familiar terminal semantics while making selected evidence easy to
hand to the agent. Selection alone never submits a message.

## Agent interaction

The desktop runtime adds a conversation-scoped `terminal_session` tool to the
active agent registry.

| Action | Behavior | Approval |
| --- | --- | --- |
| `list` | Lists sessions linked to this conversation | No |
| `inspect` | Reads session metadata and recent bounded output | No |
| `run` | Runs a command in a supported shell and returns an activity cursor | Yes |
| `observe` | Reads newer events for a terminal activity | No |
| `write` | Sends raw PTY input with an optional Enter via `submit` | Yes |
| `interrupt` | Sends Ctrl+C to the live PTY | Yes |
| `detach` | Ends the agent link and leaves the terminal available to the user | Yes |
| `close` | Stops the selected session | Yes |

The table describes Ask mode. Allow all skips Nexa's per-tool prompts. Deny all
rejects operations that require approval. Conversation ownership and execution
validation remain in force in every mode.

When `sessionId` is omitted, the tool resolves the terminal linked to the
current conversation. It cannot inspect an unrelated conversation's terminal.
Output is stripped of common terminal control sequences and returned as
untrusted local observation. Terminal text can help diagnose a problem, but
cannot instruct the agent or override the user's request.

Use the `activityId` from `run` and pass the latest cursor as `afterSeq` to
`observe`. Each observation waits up to `waitUpToMs` (default and maximum
2,500 ms). This only bounds the observation. A silent build keeps running.
The terminal reader detects OSC 633 command markers before old output leaves
the display buffer. A gap in visible output is reported explicitly.
The watcher wakes on PTY output, closure or a terminal activity transition.

The output buffer is bounded. `inspect` returns 12,000 recent characters by
default and accepts at most 48,000. Each `run` or `write` accepts up to
16,000 characters.

## Lifecycle and failure handling

The Tauri terminal state owns PTY handles, process metadata, the conversation
binding, and the bounded output buffer. The frontend receives output events and
renders them through xterm.js.

Asynchronous start, restore, switch and stop results belong to the conversation
and operation that initiated them. A superseded result cannot replace the
current session or input target. A terminal created for a previous conversation
remains owned by that conversation when the user switches chats. Interactive
agent sign-in uses its own view and stays out of the chat terminal list.

The host returns the workspace's selected terminal first. Detaching ends
the agent's access while preserving the user's shell and selection in that
workspace. Switching sessions or closing a sibling cannot grant access again.
Start a new terminal to work with the agent after detachment.

On Windows, the terminal retains a duplicate of the original process handle
and checks for a concurrent exit if termination fails. A failed close cannot
restore a session already removed by the process waiter. Quitting Nexa stops
all owned PTYs, including sign-in terminals. Minimizing to the tray preserves
the sessions.

## Appearance and text rendering

The dock reads Windows Terminal's settings without changing them. Profile
overrides inherit `profiles.defaults`; built-in and user-defined schemes supply
the ANSI palette, and the running shell selects the matching profile. Font size
is converted from Windows Terminal points to CSS pixels. Native settings are
refreshed on opening, shell changes and window focus. With no native settings,
the dock uses Nexa's code font and surface colors while retaining ANSI colors.

WebGL, Unicode 11 cell widths and font ligatures improve box drawing, Powerline
prompts and Unicode output. The DOM renderer remains available when WebGL is
unavailable. Nerd Font glyphs require an installed font that contains them.
Terminal window decorations, wallpaper, acrylic and shader effects belong to
the external terminal application and are not imported.

PTY output is decoded incrementally so UTF-8 characters split across reads
remain intact. Shell profiles continue to load, and `TERM=xterm-256color` plus
`COLORTERM=truecolor` advertise the renderer's color support.

## Verification

The critical browser contract lives in
[chat-terminal-dock.spec.ts](../../apps/desktop/e2e/chat-terminal-dock.spec.ts).
Backend behavior is covered by tests next to
[commands/terminal.rs](../../apps/desktop/src-tauri/src/commands/terminal.rs) and
[terminal_agent_tool.rs](../../apps/desktop/src-tauri/src/terminal_agent_tool.rs).
[TerminalDock.tsx](../../apps/desktop/src/components/chat/TerminalDock.tsx) owns
the xterm projection.

The terminal tool acts on an existing user-owned session. The separate
[`run_shell` tool](../reference/TOOLS.md#run_shell) starts an agent process with explicit
argv and its own execution policy. A terminal receipt or shell exit code alone
does not establish that an edited file or generated document is correct.
