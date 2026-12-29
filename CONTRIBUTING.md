# Contributing to Nexa

Start with the [documentation index](docs/README.md) and
[architecture](docs/runtime/ARCHITECTURE.md). Changes should preserve source scope,
provider identity, durable task state, and user control at the runtime boundary
that owns the behavior.

## Prerequisites

- Git and **Node.js 24**, matching the repository's CI runtime. Install both
  lockfiles with `npm ci`; the root and desktop are separate npm packages.
- Rust stable selected by [rust-toolchain.toml](rust-toolchain.toml). The workspace
  minimum Rust version is declared in [Cargo.toml](Cargo.toml).
- Platform dependencies from the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/):
  Windows needs Microsoft C++ Build Tools with Desktop development with C++, an
  MSVC Rust toolchain, and WebView2; macOS needs Xcode or its command-line tools;
  Linux needs the distribution's WebKitGTK 4.1 and associated development libraries.
- Windows and Android bundle SQLCipher with a source build of OpenSSL.
  Use native Perl on Windows (for example Strawberry Perl) and have
  `cl.exe`, `link.exe`, `nmake.exe` and the Windows SDK available in the same
  x64 developer shell. Linux Android builds require Perl, Make and the NDK.
  For Android cross-compilation on Windows, [the ARM64 script](scripts/build-android-arm64.ps1)
  selects Git's Unix Perl for OpenSSL. Pass `-PerlLibrary` pointing at a full
  Perl installation's lib directory when the Git installation lacks modules.
- Optional feature runtimes depend on the work: FFmpeg/ffprobe and speech models
  for media ingestion, model files for OCR/local embeddings, and Office runtimes
  for native document acceptance.

For the exact Linux CI package set, see [ci.yml](.github/workflows/ci.yml).
The application bundle's macOS minimum is declared in
[tauri.conf.json](apps/desktop/src-tauri/tauri.conf.json).

## Run control tests on Windows

From the repository root, run `pwsh -NoProfile -File scripts/test-control-windows.ps1`.
Use `-Full` to run the complete core, desktop and remote suites in one Cargo
invocation. The script locates an x64 Visual Studio developer environment
or the extracted MSVC toolset under `target/vctools` and an xwin SDK.
It checks the linker and native Perl, runs the locked MSVC build and
requires positive test counts. Results go to `target/control-validation`.
Use `-EnvironmentOnly` in the current PowerShell process to prepare other
Cargo commands. Git Perl is appropriate for Android's Unix target only.
The optional Windows overlay smoke requires an interactive desktop.

## Development

From the repository root:

```bash
npm ci
npm ci --prefix apps/desktop
```

Then choose one command from `apps/desktop`:

| Command | Result |
| --- | --- |
| `npm run tauri -- dev` | Starts the native desktop app and Vite; the wrapper selects an available development port |
| `npm run dev` | Starts only the web frontend; native operations require the Tauri host or test mocks |
| `npm run build` | Checks i18n and TypeScript, then builds the desktop and phone frontend assets |
| `npm run tauri -- build` | Builds the native application and the platform's configured bundle |

Build resources are a separate requirement for a release-equivalent Office
bundle. Source resource directories contain placeholders. The
[release workflow](.github/workflows/release.yml) prepares:

- The reviewed PptxGenJS/Node closure with root `npm run office:pptxgenjs:bundle`.
- The pinned .NET Open XML validator as a self-contained binary for the target
  runtime identifier under `apps/desktop/src-tauri/resources/openxml-validator`.
- The reviewed files from `integrations/office-addin` under the corresponding
  Tauri resource directory.

Follow those platform-specific preparation steps before claiming a local
installer has the same Office resources as an official release. See the
[Office add-in guide](integrations/office-addin/README.md) for pairing and
trusted deployment; a normal desktop build does not provision Office trust.

## Verification

### Local disk usage

Development and test profiles disable Cargo incremental graphs and retain only
line-table debug information. To opt into faster incremental rebuilds for one
session, set `CARGO_INCREMENTAL=1`; full debugger information can be restored
with `CARGO_PROFILE_DEV_DEBUG=2`.

Run `npm run cache:status` to preview local cache usage. After stopping native
builds, development servers, and test browsers, `npm run cache:prune` removes
the oldest known development cache groups to stay within 20 GiB and expires
groups untouched for 14 days. Override these limits with
`-- --max-gib=10 --max-age-days=7`. The command handles workspace Cargo debug
profiles, Vite/Ruff caches, Playwright reports and test results; it refuses
symlinks/junctions and never removes release bundles, downloaded model data,
package dependencies, or caches outside this checkout. Cargo targets identified
by `.rustc_info.json` within the first two levels of `target`, `.artifacts`, and
`.codex_tmp` share the same quota; only their debug profiles are pruned. Mobile
Cargo debug profiles, Gradle intermediates, copied native debug libraries, and
debug APK outputs use this same owner. Stop Gradle before pruning; release APKs
and signing material are excluded.

Local Tauri dev/build wrappers run this maintenance before launching the native
toolchain. Cleanup is skipped in CI and while a compiler, Nexa, Vite, or
Playwright is active; an inspection or cleanup error also skips deletion without
blocking startup. Direct Cargo commands still require the explicit prune command.
Keep release verification reports and hashes, then remove downloaded verification
copies after acceptance instead of retaining a new installer set for every tag.

Run checks that exercise the changed boundary. A documentation-only change can
be verified without starting models, a desktop session, or native Office.

From the repository root:

```bash
npm run docs:check
git diff --check
```

For frontend changes, from `apps/desktop`:

```bash
npm test
npm run build
```

For browser behavior, install the test browser once and run the affected specs
from `apps/desktop`:

```bash
npx playwright install chromium
npm run e2e -- e2e/chat-terminal-dock.spec.ts
```

On Linux, Playwright may also need its system dependencies. On Windows, an
installed Edge can be selected in PowerShell:

```powershell
$env:NEXA_PLAYWRIGHT_CHANNEL = 'msedge'
npm run e2e -- e2e/remote-phone.spec.ts e2e/remote-setup.spec.ts
```

Playwright starts the frontend on port 4173. These tests use mocked desktop
boundaries where appropriate; they do not prove native device or provider
acceptance. The critical CI selections are defined in
[playwright.ci.config.ts](apps/desktop/playwright.ci.config.ts). Run
`npx playwright test --config playwright.ci.config.ts` from `apps/desktop` to
execute the same browser gate locally. Its named projects retain the selected
specs and filters while sharing one server and diagnostic report.

Browser CI uses the [official Playwright container](https://playwright.dev/docs/docker)
with preinstalled browsers and system dependencies. Its version and digest are
pinned; update the image together with the locked Playwright dependency.
The release-workflow contract check rejects a version mismatch. Local browser
installation commands above remain applicable outside that container.

CI runs documentation-only changes through repository and release metadata
checks. Frontend source, asset, and test changes additionally run frontend and
browser checks. Changes confined to Rust source run Rust, task-evaluation,
Linux and Windows checks; unchanged browser mocks and Office scripts do not run.
Mixed boundaries, shared contracts, manifests, workflow changes and unknown paths
run the complete suite. Dependency audits run for full-scope changes, nightly,
and every release, so unrelated source-only PRs do not depend on live advisory
services. Release candidates always receive
full CI for their immutable tag. The final gate rejects failed or unexpectedly
skipped required jobs.

Mobile keeps its own version and `nexa-mobile-v*` release workflow. Mobile-only
commits are excluded from desktop Release Please version bumps. Mobile PR source
checks follow the frontend import graph: shared components are checked for both
clients, while desktop-only pages skip the mobile build. Shared Rust/protocol,
catalog and dependency changes retain mobile validation. Release checks always
run for their own versioned candidate.

The pinned `cargo-audit` executable has a separate versioned cache; shared
registry caches do not include build tools. The frontend job audits the root
lockfile without installing its unrelated Office and image build tools.

For a transient release failure, rerun the failed jobs in the existing Actions
run first: successful jobs remain reusable for that immutable candidate. Use the
existing draft-release resume input when a new run is necessary. A retry never
changes the tag or bypasses validation, signatures or artifact completeness.

Browser CI uses two workers while preserving serial order within each spec;
local runs use one worker by default. Routine timeline tests compare 100 and
512 turns. The existing nightly workflow runs the two 10,000-turn stress tests,
which can also be selected with
`cargo test -p nexa-core --lib timeline_stress_ -- --ignored`.
`npm run build` already checks TypeScript, so a separate typecheck is optional
when a full build is being run.

Long audio replay tests advance Tokio's virtual clock while preserving the full
audio and packet cadence. Keep replay time and elapsed-time checks on the same
clock; do not reintroduce minutes of wall-clock silence or shorten the coverage.

For Rust changes, from the repository root:

```bash
cargo fmt --all -- --check
cargo clippy -p nexa-core -- -D warnings
cargo test -p nexa-core
cargo clippy -p nexa-remote --all-targets -- -D warnings
cargo test -p nexa-remote
cargo check -p nexa-desktop
```

Useful focused checks also include root `npm run catalog:audit`,
`npm run catalog:audit:test`, `npm run release:workflow:test`, and
`npm run office:addin:test`. Inspect [package.json](package.json) and
[the desktop scripts](apps/desktop/package.json) for the current command set.

Keep verification claims specific: compile checks, browser mocks, live provider
authentication, real microphone/camera behavior, public tunnel reachability,
and native Word/Excel/PowerPoint acceptance are different evidence. Ignored
tests that use an account, public tunnel, or native application require an
intentional environment setup and are not ordinary CI coverage.

## Cargo feature boundaries

| Feature | `nexa-core` default | `nexa-desktop` default | Purpose |
| --- | --- | --- | --- |
| `local-embeddings` | Yes | Yes | ONNX/tokenizer-backed local embeddings |
| `ocr` | Yes | Yes | ONNX-backed OCR |
| `video` | No | Yes | Media analysis and local speech dependencies; runtime assets are still required |
| `onnx-runtime` | Through OCR/embeddings | Through core | Shared optional ONNX dependencies |
| `custom-protocol` | Not applicable | Yes | Tauri application asset protocol |
| `host-tools` | Yes | Always enabled on the core dependency | Browser, native control and document implementation group |
| `headless-browser` | Through host-tools | Through core | Chromium-backed browser sessions and rendered fetches |
| `desktop-control` | Through host-tools | Through core | Native Windows observation/input and capture dependencies |
| `document-processing` | Through host-tools or OCR | Through core | PDF and spreadsheet parsers/previews |

The manifests are authoritative:
[core](crates/core/Cargo.toml), [desktop](apps/desktop/src-tauri/Cargo.toml).
When changing feature boundaries, check the standalone combinations used in CI:

```bash
cargo check -p nexa-core --no-default-features
cargo check -p nexa-core --no-default-features --features local-embeddings
cargo check -p nexa-core --no-default-features --features ocr
cargo check -p nexa-core --no-default-features --features video
cargo check -p nexa-core --no-default-features --features host-tools
cargo test -p nexa-model-catalog
node scripts/check-cargo-boundaries.mjs
```

Use `cargo test -p nexa-core --no-default-features --features host-tools` when
testing all ordinary host tools without the optional local OCR/embedding models.
The lightweight `nexa-model-catalog` crate can be checked independently of core.
The [task evaluation guide](docs/development/AGENT_TASK_EVALUATION.md) documents reproducible
runtime tasks, opt-in model calls and version comparisons.

## Tool registration and failure isolation

Every callable tool, including tools added only by the desktop host, must have
an explicit capability declaration in [plugins.rs](crates/core/src/plugins.rs).
Register the implementation and its declaration in the same change. Do not
infer execution authority from a display label or a fallback capability owner.
Use [PackageRuntimeAssembler](crates/core/src/package_host.rs) for the final
registry so package enablement, component gates and connector policy apply to
the tools sent to the model and to the tools dispatched by the host.

A desktop outage exposed this boundary: `generate_video` was registered during
session initialization but absent from the package declarations. Strict batch
assembly rejected that tool, and the desktop fallback silently replaced the
entire registry with an empty one. Every provider using that desktop registry
then received no tools.
The foundation-only registry tests missed the host-added implementation.

The desktop runtime now quarantines undeclared tools from an otherwise valid package
snapshot and reports their names. Independently authorized tools remain usable;
disabled packages and unknown tools remain unavailable. Strict assembly remains
available for contract checks. An unreadable or invalid package snapshot stops
initialization with a visible error unless a validated projection for the exact
same generation is available. Never recover by passing the unfiltered registry,
silently sending an empty catalog, or weakening approval/workspace policy.

Tool changes must exercise the assembled host boundary, including dynamically
added tools. Cover an enabled tool, its disabled package, an undeclared sibling,
and invalid configuration. Check that ordinary tools survive quarantine, that
excluded tools cannot be dispatched, and that initialization errors reach chat.
Extend the existing package/session tests; a separate CI workflow is unnecessary.
Useful focused checks are `cargo test -p nexa-core --no-default-features
--features host-tools --lib runtime_assembler` and `cargo test -p nexa-desktop --no-default-features --bin
nexa-desktop desktop_agent_session::tests::`.

Provider protocol printed as answer text is a separate failure. Recover through
the structured tool-call channel with the existing progress guard; never execute
DSML/XML copied out of prose or count it as a completed action.

The boundary follows patterns reviewed in these upstream implementations:

- [Pi's agent loop](https://github.com/earendil-works/pi/blob/main/packages/agent/src/agent-loop.ts)
  validates arguments and returns a per-call error for unknown tools.
- [Codex's tool registry](https://github.com/openai/codex/blob/main/codex-rs/core/src/tools/registry.rs)
  reports unsupported calls through the model-facing error path.
- [Hermes's registry](https://github.com/NousResearch/hermes-agent/blob/main/tools/registry.py)
  keeps schema, handler and availability together and isolates failed discovery.
- [DeepSeek Harness tools](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/core/tools/README.md)
  reuse a resolved tool set for visibility and execution while preserving policy.
- [Zed's tool definitions](https://github.com/zed-industries/zed/blob/main/crates/agent/src/tools.rs)
  document the additional profile and feature gates needed after registration.

Automatic Markdown image reads are a separate trust boundary from explicit file
opening. Resolve them only within the current workspace, permitted sources or
generated image cache; reject network/device paths before filesystem access and
do not follow symlinks or junctions from model-provided paths. Browser capture
tests do not prove Android camera access: the native FileProvider must expose
Wry's app-owned Pictures directory, and file export must retain native sharing.

## Documentation and translations

- Use English for public technical documentation. Keep
  [README.zh-CN.md](README.zh-CN.md) aligned with the English README's
  capabilities, setup, and limitations.
- Update the smallest relevant contract when behavior changes. Distinguish
  implemented behavior, deployment requirements, and proposed formats.
- Put maintained documents in the appropriate category under [docs/README.md](docs/README.md)
  and link them from that category's README. Link code,
  schemas, manifests, and focused tests instead of copying volatile inventories.
- Keep dated investigations, source dumps, and temporary plans in Issues/PRs or
  the ignored `docs/local/` and `docs/research/` work areas.
- UI translations use namespace JSON files and generated TypeScript. Follow
  [I18N_GUIDELINES.md](docs/development/I18N_GUIDELINES.md), including all shipped locales.
- Run `npm run docs:check` after changing links, headings, or the documentation
  index. This checks local references and navigation, not external service uptime
  or the truth of a technical claim.

## Pull requests

Start from an up-to-date `master` and use a descriptive `feature/` or `fix/`
branch. Preserve unrelated local changes. Keep commits separated by behavior
and use Conventional Commit subjects, for example
`docs(remote): explain pairing and automatic routes` or
`fix(streaming): preserve terminal event ordering`.

Describe the user-visible result, the relevant runtime boundary, and the checks
performed. Review feedback and CI must refer to the final pushed commit. A
passing build does not replace review or native acceptance. Release notes and
versions are managed by the release workflow; do not rewrite historical
[CHANGELOG.md](CHANGELOG.md) entries for a documentation refresh.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Root `npm run build` is missing | Run frontend commands from `apps/desktop` |
| `link.exe` is missing | Install/repair the Windows C++ workload and MSVC toolchain; a GNU core check does not prove the native desktop build |
| GTK/WebKit pkg-config failure | Install the platform development packages from the Tauri prerequisites and compare with the Linux CI job |
| i18n generated files are stale | Edit namespace JSON, then run `npm run i18n:generate` and `npm run i18n:check` from `apps/desktop` |
| Playwright cannot find Chromium | Install its browser, or select installed Edge on Windows |
| Model, OCR, or Office runtime is unavailable | Check that feature's settings and downloaded/bundled assets; record the missing runtime separately from a code failure |

For bug reports, include the Nexa version, platform, relevant connection type,
reproduction steps, expected/actual behavior, and redacted logs. Keep keys,
pairing codes, private source contents, and access tokens out of public reports.
