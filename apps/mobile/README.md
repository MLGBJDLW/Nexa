# Nexa Mobile

Native Android application, independently versioned from Nexa Desktop. Its release tag prefix is `nexa-mobile-v`.

See the [mobile application guide](../../docs/guides/MOBILE_APP.md) for setup,
execution targets, permissions, acceptance boundaries and release instructions.
The existing browser companion remains available through
[Phone access](../../docs/guides/remote-access.md).

Start [Meeting assistant](../../docs/guides/LIVE.md#standalone-android-meetings)
from setup or the phone drawer. Audio-only capture can continue across screen
lock with notifications enabled. The phone can record offline, resume an
explicitly approved transcription, or run live translation and speaker labeling
through its own connections.

Pair with Desktop 0.18 or later to share saved cloud model connections and API
keys in both directions. Phone settings can also add independent connections.
Each device keeps its own selected model, tools, history and workspace.

In **Phone settings → Duplex voice models**, select a provider and choose
**Dedicated voice key**. Select the official endpoint, enter your key and tap
**Add**. Choose the model and voice, then tap **Save**. **Test Connection**
opens a provider session only when you request it, without recording audio or
including your chat history. These credentials stay in the phone's encrypted
voice account store and do not appear among model connections shared with a
computer. After removing a selected voice account, save a new selection before
using duplex voice again.

Tap the model beside the message box to change the next turn. Tap **Default
Model** to restore the device's default connection and reasoning settings. In
**This phone**, **Set as Default** also saves the selection for new phone chats.
The default model picker in phone settings makes the same local choice without
editing the shared connection. Use **Edit** to change the shared profile.

In **Web search**, select a saved DeepSeek account once to prioritize Search
& Fetch in Nexa Router. The linked account is marked after saving.

After a reply, tap the composer once to enter the next message, including text
composed with a phonetic keyboard. Opening a new conversation from the header
or drawer also puts the keyboard in the new draft. Undo stays within that draft.
On Android 12 and later, pressing Back at the chat root puts Nexa in the
background so a local task can keep running while you use another app.

Chat history keeps older pages and expanded replies when it refreshes, while
applying updated attachment and steering-message metadata. Earlier turns remain
stable as new output streams, so long conversations avoid repeatedly processing
the same saved replies. New prose rises into view in small batches and follows
the device's reduced-motion preference. The browser companion uses the same renderer.

Interactive reply previews stay visible when their activity details are
collapsed. With an official DeepSeek Flash connection, Auto web search streams
hosted searches and URL reads in the phone chat. Nexa Router uses the search
providers configured in phone settings.

On screens with many Android accessibility nodes, model context keeps complete
nodes and their original IDs. Focused and actionable controls are shown first.
The observation identifies the current package and reports how many nodes were
omitted from model context.

Desktop 0.19 or later can also operate the phone after **Allow this computer to
control this phone** is enabled in phone settings. The existing foreground-task
notification provides Stop. Reconnection retains an enabled session but never
replays uncertain input; restarting the phone app requires enabling control again.

In **Computer chat**, open **Device screen** to view a display or application
window shared from the paired desktop. Windows users can share the primary
display in one click or select another monitor. Display sharing is view-only.

In a local or paired chat, leave the message box empty and tap **Start voice
chat** in the send button's place. Allow microphone access if Android asks.
Typing a message or attaching a file brings back **Send**. During a call,
**Mute microphone** lets you keep listening and **End voice chat** hangs up.
You can interrupt a spoken reply by speaking.

The phone uses your saved voice preference first. If that connection is
unavailable, it tries the current chat account, then another saved account
that supports realtime voice. Local chat uses credentials stored on Android.
Computer chat uses credentials stored on the paired desktop. To choose a
specific voice account for Computer chat, open **Settings → Providers →
Duplex voice models** on that computer.

In Computer chat, requests for tools and background work go to the current chat, where
you can review approvals and results. Leaving the app or switching computers
stops the call. For continuous camera or screen observation, choose **Live
observation** from the conversation menu. Paired voice calls require a desktop
version that supports duplex chat.

```sh
npm ci --prefix apps/desktop
npm ci --prefix apps/mobile
npm run build --prefix apps/mobile
npm run tauri --prefix apps/mobile -- android build --apk --target aarch64
```

Use JDK 21, Android SDK 36, NDK `27.2.12479018`, and the Rust Android targets.
Set `ANDROID_HOME` and `NDK_HOME`. Windows native Android builds require Developer
Mode for Tauri's library symlinks; release CI runs on Linux. The mobile Cargo
workspace and lockfile keep desktop-only feature dependencies out of the APK.

To compile the native debug library separately on Windows, use an x64 MSVC
developer PowerShell session with Git for Windows and the Android NDK. The
[ARM64 build helper](../../scripts/build-android-arm64.ps1) uses the NDK
compiler and make, plus Git's Unix Perl for the Android OpenSSL build. If
Git omits Perl modules, supply a full Perl distribution's library directory.
The helper stages the missing modules in the Cargo target directory. It
does not package an APK, install the app or change global settings.

```powershell
# From the repository root, after the mobile frontend build
./scripts/build-android-arm64.ps1 -PerlLibrary C:/Strawberry/perl/lib
```
