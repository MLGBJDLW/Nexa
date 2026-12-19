# Local HTML preview

[Documentation](../README.md) / [Category overview](README.md)

For live HTML or structured views inside a conversation, see
[Generative chat UI](GENERATIVE_CHAT_UI.md). This guide covers file artifacts
and their explicitly approved supporting resources.

Local HTML opens in Nexa's Browser Workspace with JavaScript and relative
resources. Opening the main file does not grant access to its entire directory.
The titlebar's File Preview button also opens a file picker for previewing local
documents or editing text and code. HTML files selected there open in Browser
Workspace.

## Open an artifact

Use `open_in_nexa` and list the local scripts, styles, data, fonts, and media
needed by the page in `assets`:

```json
{
  "path": "D:/Projects/demo/index.html",
  "assets": [
    "D:/Projects/demo/assets/main.js",
    "D:/Projects/demo/assets/style.css",
    "D:/Projects/demo/data/chart.json"
  ]
}
```

The page can use relative addresses such as `assets/main.js` and
`data/chart.json`. Paths are checked against the active file-access policy.
Every asset must be under the HTML file's parent directory, and at most 256
assets can be listed.

ES modules, Web Components, SVG/CSS, and workers created from same-origin or
blob URLs can render in this preview. Modules and worker scripts that load
other files still need those dependencies in the asset list. The preview's
network and file-access restrictions remain in effect.

Build the allowlist from dependencies you created or inspected. Page scripts,
HTML tags, and dynamic requests cannot extend it. A request embedded in an
untrusted page is not authority to add a private file.

## Access and lifecycle

- Only the main HTML and explicitly approved files are served. Unlisted nearby
  files such as `credentials.json` remain inaccessible.
- Clicking an HTML file directly grants that file alone. Inline scripts and
  styles work; use an explicit asset list or a self-contained HTML artifact
  when supporting resources are required.
- Different asset allowlists produce separate preview instances.
- Closing the owning Browser Workspace revokes that local serving grant.

The tab's **×** closes that tab. Closing the last tab releases its browser
session. The workspace's **×** closes all tabs in that workspace, including
any still opening. Collapsing the panel keeps the session available.

On Windows, [WebView2 uses multiple processes](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/process-model)
for a single view. The app shell and other open views can keep shared processes
alive. WebView2 may release the preview's files shortly after the view closes.
Nexa retries temporary profile cleanup without clearing ordinary sign-in data.

For agent requests, the result includes `browser.sessionId`, `browser.tabId`,
and `readiness: "presented"`. Opening completes when that exact tab is shown;
it does not wait for every background resource to finish. Continue with
`browser_session` using `action: "observe"` and those IDs to obtain current DOM
evidence and a native screenshot, then use its observation ID for interaction.
The tab retains Agent ownership. A real user takeover still requires the user
to hand control back. Presentation failures preserve a created tab and report
its identity so it can be shown and observed again.

On Windows, backend-registered local HTML previews use temporary storage, even
when they are the first tab. Their per-tab network policy remains independent;
external links use the ordinary browser-opening path instead of turning the
preview into an isolated login tab. Ordinary pages keep the existing profile
root and its sign-in data. The current WebView2 integration cannot open two
ordinary tabs in the same profile with different network-policy proxies, so it
returns a specific error and keeps the existing tab instead of silently creating
a second sign-in profile. Continue ordinary browsing in that existing tab.

The tool result confirms that the preview opened. It does not certify that the
page is correct, that its data is trustworthy, or that every interaction was
tested. The same tool opens supported documents/media in the preview panel and
does not launch an external application as a fallback for unsupported formats.

## Troubleshooting and verification

If a relative resource fails, check its resolved location and the explicit asset
list. Do not broaden the grant to the whole directory. Inspect the artifact's
rendered result and relevant interactions before claiming visual correctness.

Implementation: [tool schema](../../crates/core/prompts/tools/open_in_nexa.json),
[tool policy](../../crates/core/src/tools/open_in_nexa_tool.rs), and
[desktop preview host](../../apps/desktop/src-tauri/src/preview_tool.rs).
The browser regression set is maintained in [CI](../../.github/workflows/ci.yml).
See [Tool reference](../reference/TOOLS.md) for the surrounding file and browser boundaries.
