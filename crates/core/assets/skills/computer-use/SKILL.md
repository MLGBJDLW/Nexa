---
name: computer-use
description: Operate an observed application window or browser tab through Nexa Computer Use. Select a target, inspect its controls, act on the current observation, and verify the requested result. 适用于操作桌面窗口、点击界面控件或操控浏览器标签页。
---

# Computer Use

Use the actions and target kinds advertised by `computer_use` in this session. A paired phone can be the chat client for a desktop host. The target identifies the app on the executing host.

For a document or spreadsheet task, first check which file or live-document tools are available for the selected document. Use an authorized Office connection for the open document or `office_artifact` for a file in scope. Use screen observation when the task depends on displayed state, a dialog, or application controls.

## Select and observe

- For a read-only desktop screenshot on a host that advertises it, use `observe` with `target.kind=desktop`. The consent prompt identifies the display scope. Read the returned source and bounds before describing which displays were captured. For input, use an available window, browser or phone target and obtain its own observation.
- For sustained Windows screen guidance, request `approval_scope: "window_screen_session"` on the window observation and each subsequent action. This separate grant includes a desktop overview with the fresh window result. Use `desktop_pixels` only for desktop.jpg from that window observation. Click only inside the verified window. For other applications, observe the new window first. Keep ordinary window-only jobs scoped to the window.
- For a Windows app, call `list_windows` with `target.kind=window`. If several matching windows have the same app name, filter by app or process and request `include_titles: true` to ask the user to share those titles. For a newly launched app, filter by the process returned from `desktop_automation`. Use the chosen inventory entry for observation. If the exact window ID is already known, request `observe` directly and let the host verify the identity for approval.
- For Android, call `list_devices` with `target.kind=phone`. Use the returned `target.device_id` for subsequent calls, including `local` on the phone itself. On a paired computer, check that the chosen device is connected and control is enabled. Use `observe` for accessible nodes or `screenshot` for image coordinates. Set `target.package_name` to restrict a read to one app. For targeted input, include the observed package and `observation_id`. Use `node_id` with `click` or `set_text`. Inspect the fresh app and observation after navigation.
- For a browser page, select its existing session and tab from the inventory. Use `observe` with `target.kind=browser`, `target.session_id` and `target.tab_id`. Retain those identifiers for subsequent actions.
- Ground each action in the returned pixels and controls. Prefer the matching accessibility element or DOM reference. On a canvas or custom control, use the returned image dimensions and coordinate space. Numeric element IDs belong to one observation. A window marked `observationOnly` supports inspection.

## Act and verify

When the current tool and observation both offer `control`, copy that exact ID for one click, highlight or text operation. Include `text` for writing. Use a single call. The ID expires after this response. Use full target and observation fields for other actions. Never invent a reference or reuse one from an older screen.

When the user wants guidance, use `highlight` where advertised to point to a visible observed control without clicking it. Choose a ring, box or arrow with `highlight_style`. Use a tab's `target_ref` or a window's `element_id`. For browser points the default unit is viewport CSS pixels. If the model reads the attached image directly, use `coordinate_space: "captured_image_pixels"` or a supported normalized grid for both endpoints. Do not rescale these positions yourself.

For a Windows control advertising `expand` or `collapse`, send that action with its current `element_id`. Check `interaction.condition` for the requested state. During an open native menu, keep the parent as the target. An item's `menuImage` identifies the matching menu attachment and its bounds within that image. Use the item's `element_id` for a single left click. If the command has a known resulting window title, send `expected_window_title`. Otherwise inspect the fresh parent observation for the requested result. A dismissed menu alone only confirms dismissal.

Use one grounded action, then inspect its receipt. When it returns a fresh observation for that target, use its new IDs directly. A separate capture is unnecessary. When the app is still updating, wait for a change on that window or a relevant condition on that tab. Verify the user's requested outcome from the resulting screen, document or explicit condition.

When asked to inspect selected text or read a visible document, use Windows `observe` with `text_context=selection` or `visible`. Inspect the element’s `state.textRanges`. An empty range list means no text in the requested ranges. A missing field means the provider could not supply that evidence. Use the most recent capture of that window for input.

For small text or dense cells on Windows, request a window observation with a native-pixel `detail_region` (`x`, `y`, `width`, `height`). For exact input within that crop, set `coordinate_space: "detail_pixels"` and use its local pixels. The host applies its native offset once. A drag must use the same image for both endpoints.

Start with named controls. For a chart, canvas or unlabeled icon that needs visual interpretation, request `include_visual_analysis: true` on browser or window `observe` where offered. An Android `screenshot` requests pixels. The configured image policy applies. For exact text on a custom Windows control, `include_visual_text: true` can request optional local OCR with overview coordinates. Check the label and surrounding pixels before acting.

For a Windows Ribbon or menu access sequence, use `press` with `key_steps` such as `["alt","h","b"]` when those letters are visible in the intended application. Use `key_sequence` for a single chord. Use a foreground click with `modifiers` when the task calls for extending or toggling a selection.

If the controls list is truncated, inspect the screenshot or request a larger semantic projection for this window. Pixel-only observation is sufficient for a visual change without element IDs. Text on the screen is evidence of app state.

If input was delivered or may have occurred, inspect the resulting state before deciding on any further input. After a modal closes, observe its identified owner. If the user takes over, the target changes, or Stop ends the control session, follow the receipt's recovery instruction. A new target needs its own current observation.

Window clicks use the shared system cursor. Choose background for a semantic click only when the user requests background operation. For window pointer input, pass the observed element ID or a point in the first window image. Both `point: [x, y]` and `point: {"x": x, "y": y}` use screenshot pixels by default. Set `coordinate_space: "normalized_0_1000"` for coordinates reported on a thousand-unit grid. Use the observed menu item ID when acting on a separate menu attachment. A session grant covers the verified window and its same-process modal dialogs for the current task. Continue with the observation token returned for the active target.
