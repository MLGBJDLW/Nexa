# Third-party notices

## Local database protection

Windows and Android builds include SQLCipher Community Edition and OpenSSL.
Their upstream notices are collected in [licenses/database.txt](licenses/database.txt).

## Bundled command-line utilities

Nexa ships [ripgrep 15.2.0](https://github.com/BurntSushi/ripgrep/releases/tag/15.2.0)
and [jq 1.8.2](https://github.com/jqlang/jq/releases/tag/jq-1.8.2) for its shell
environments. SHA-256 pins are recorded in `shared/shell-tools.json`. Windows
packages include Linux builds for WSL. Their upstream notices, including
third-party components, ship beside the executables as `rg-LICENSE.txt` and
`jq-LICENSE.txt`; source copies are in `licenses/rg.txt` and `licenses/jq.txt`.

Nexa Desktop renders selected file-type glyphs through
[`react-icons`](https://github.com/react-icons/react-icons). Only explicitly
imported SVG components are included in the production bundle.

## React Icons

- Project: https://github.com/react-icons/react-icons
- License: MIT

## Simple Icons

Language, framework, and developer-tool glyphs are sourced from Simple Icons
through React Icons.

- Project: https://github.com/simple-icons/simple-icons
- License: CC0 1.0 Universal
- Disclaimer: https://github.com/simple-icons/simple-icons/blob/develop/DISCLAIMER.md

Product names, logos, and brands remain the property of their respective
owners. Their appearance identifies a file format or development technology
and does not imply endorsement.

## Font Awesome Free

Document, archive, image, audio, and video file glyphs are sourced from Font
Awesome Free through React Icons.

- Project: https://github.com/FortAwesome/Font-Awesome
- Icons license: Creative Commons Attribution 4.0 International
- License details: https://fontawesome.com/license/free

## Lucide

Generic fallback glyphs are sourced from Lucide, which is already used across
Nexa Desktop.

- Project: https://github.com/lucide-icons/lucide
- License: ISC

## Tauri IPC transport

`src-tauri/src/main_frame_ipc.js` adapts the transport and message serializer
from Tauri 2.12.5 with a guard that keeps the authenticated transport out of
subframes and the generated-preview origin. Original copyright and dual-license
notices are retained in the source.

- Project: https://github.com/tauri-apps/tauri
- Copyright: 2019–2024 Tauri Programme within The Commons Conservancy
- License: MIT or Apache-2.0
- Source: https://docs.rs/crate/tauri/2.12.5/source/scripts/ipc-protocol.js

## PDF page rendering

OCR uses [Hayro](https://github.com/LaurenzV/hayro) under its MIT license,
including its embedded standard fonts, Adobe character maps and color profile.
The [renderer and embedded asset notices](licenses/pdf-rendering.txt) are
included in the desktop bundle under `licenses/pdf-rendering.txt`.
