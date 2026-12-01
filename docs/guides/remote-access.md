# Phone access

[Documentation](../README.md) / [Category overview](README.md)

## Work with a paired phone

QR pairing links carry a short-lived pairing secret in the URL fragment. A valid link
can still pair after the retry limit for manually entered six-digit codes has been reached.
Automatic public access keeps one verified tunnel running. If the address of a browser
page has retired, open a current link from Connect. Native paired clients can switch among
the available addresses in the connection manifest.

In desktop **Connect**, enable **Share desktop projects, sources, and selected files with this phone** when creating the pairing code. Select the same option on the phone. The grant belongs to that device and can be revoked in **Connect**.

- **Send a collection or project.** Open the desktop collection or project, select a paired phone, and choose **Copy to phone**. A project uses its selected knowledge sources. With the default scope, it includes sources registered in its workspace folders. On the phone, open **Working sets**, choose that computer, and accept the offered pack. The computer must be reachable until the transfer finishes. The desktop verifies a private snapshot against the cited original before sending any bytes. The phone verifies the received copy before publishing the pack.
- **Read a saved pack.** In **Working sets**, choose **This phone** to search saved passages and see each source location. Tap the document title to preview an available original. Pack originals live in private storage. Removing the last pack that uses an original removes access to it. Files you import separately remain available in **Files**.
- **Refresh after a privacy change.** Adding a path exclusion or enabling, tightening, or changing an active redaction rule withdraws existing offline packs on this phone. Their passages and search entries disappear, and open originals close. Select the paired computer and save the collection again to import evidence allowed by the current rules. If a replacement contains no permitted passages, the phone keeps any existing pack that still satisfies its rules.
- **Read protected evidence.** A permitted passage can remain readable with its source location even when an Office document or PDF contains material the phone cannot safely inspect in full. Expand **Original protected by privacy rules** for the reason. The phone's knowledge tool searches the same permitted passages.
- **Upgrade an older pack.** Packs saved before private original storage (database version 166) did not record the source directory. With any path exclusions, including the default `.ssh` and `.git` exclusions, save these packs again from the paired computer. On a phone with no path exclusions, compatible passages and verifiable originals can migrate under its current content rules. Existing Inbox files from that version stay in **Files**, as do files imported separately.
- **Choose conversation scope.** In a paired chat, open the source selector to see the effective desktop sources, choose explicit sources, or restore the project default. The pin button changes the pin shared with the desktop sidebar.
- **Transfer a file or conversation.** In the phone's **Working sets**, select a phone file and a desktop project with a workspace folder. **Copy to computer** writes the document to the project's Inbox and runs incremental ingestion. The conversation controls copy visible messages and attachments to a new conversation on the receiving device, using its configured model connection. Messages and attachments travel in chunks, and the receiving device publishes the conversation only when every chunk passes verification.
- **Transfer a personal asset.** Select an individual user skill, theme or redaction rule. Review incoming assets on the receiver before accepting. Managed theme backgrounds use the same chunked transfer as documents and retain their content identifier. New skills arrive disabled. An existing asset with different content is preserved and a conflict is reported.

## Paired screens

In desktop **Connect**, expand a connected device's **Screen** controls. On Windows,
the primary display is preselected. Select **Share with this device** to show the
whole display, including the desktop and changes between applications. You can also
choose another monitor or an application window. On hosts that offer a system screen
picker, choose a surface in the OS dialog. The paired phone or browser opens the
selected source in its Screen tab. Full-display and system-picker shares are view-only.
For mouse and keyboard control, select a Windows application window and enable
control before sharing. The desktop's global sharing banner remains available
across navigation and provides Stop. Disconnect, revocation and app restart remove
the grant, including pending starts. Current desktop hosts advertise screen viewing
to both the mobile app and paired browser. The host's selected source determines
whether pointer and keyboard input can be enabled. Changing the source clears the
viewer's control selection. Stop applies to the share displayed by that viewer.

The same panel offers **View phone screen** for an Android phone that enabled this
computer's phone control. The viewer supports tap, focused text entry, scrolling,
Back and Home. Stop, collapse and disconnect cancel the viewer and pending input.
Desktop window controls also provide Focus, Enter, Tab and Escape. The viewer
shows when input was delivered and when the device verified a text change. If a
connection drops mid-action, inspect a fresh screen before deciding what to do.
Reconnecting clears the previous screen and control selection.

Changed screens refresh about a second after each completed capture. Current
peers reuse the last image on a static screen and gradually poll less often,
up to three seconds apart. Each response still carries current input evidence.
Android skips JPEG encoding for unchanged pixels. Hidden viewers suspend polling.
Both directions support fit and native-size zoom. Older Windows hosts and
clients continue to use full frames.

On Android, the saved route gets the first health probe. If it stalls, other
configured routes are checked concurrently. The mobile app verifies the
computer identity before sending a paired request and displays the connected
route's LAN, tunnel or SSH designation.

The Android status notification provides Stop throughout an authorized control
session. After input, the non-intercepting edge indicator stays attached through
verification. A local task owns it until the task ends. For a paired viewer,
the indicator closes after a short idle interval. Evidence capture temporarily
hides the indicator and floating controls.

Native desktop window sharing/control currently requires Windows. Other desktop
hosts can share through the system screen picker where supported and can view an
authorized Android phone. Android screenshots require Android 11+, accessibility
permission and an unobstructed non-sensitive app. iOS arbitrary cross-app control
is not supported. See [Live](LIVE.md) and [Mobile app](MOBILE_APP.md) for capture and
storage behavior.

Phone access connects a browser to the Nexa desktop runtime. The computer owns
conversations, model credentials, tools, and Live sessions. Keep Nexa running
and the computer awake; this is not a separately hosted cloud agent.

## Pair a phone

1. Open **Phone access** near the bottom of the desktop sidebar.
2. Select **Enable and show QR code**. The default options enable encrypted
   local-network access and automatic public access.
3. Scan the QR code in the phone's browser. Confirm that the link belongs to
   this Nexa installation, then complete pairing.
4. Open an existing conversation or send a message. The desktop page shows the
   saved device and whether it is online.
5. Use **Add another device** for another pairing, or **Revoke access** to remove
   a device's authority.

Pairing codes expire after three minutes, are single-use, and permit a bounded
number of failed attempts. Create a new code from the desktop after expiry or
lockout. Pair only your own devices: a paired device can read conversations and
authorized file previews, start agent work, answer questions, and approve
individual pending actions.

**Stop remote access** stops listeners and managed public routes. Exiting Nexa
does the same. Preparation can be cancelled. Nexa does not automatically edit
the firewall, install an operating-system service, or enable an SSH server.

## Select a route

Stop remote access before changing saved connection options, then start it again.

| Route | Requirements and behavior |
| --- | --- |
| Encrypted LAN | Default port 8791 over TLS. The phone must reach the computer and trust this installation's certificate. |
| Automatic public access | Tries localhost.run and Pinggy, with Cloudflare as an additional route. Readiness is checked end to end; selection is based on reachability, not UI language or assumed geography. |
| Explicit public provider | Advanced options can pin localhost.run, Pinggy, or Cloudflare instead of automatic selection. |
| Fixed HTTPS origin | Configure your own tunnel/reverse proxy to `http://127.0.0.1:8790`, then enter its HTTPS origin without a path, query, or credentials. |
| Existing SSH server | Use a phone SSH client to forward phone `127.0.0.1:8790` to computer `127.0.0.1:8790`, then open `http://127.0.0.1:8790` on the phone. Account, server, and network access must already exist. |

A managed SSH tunnel is an outbound helper connection, distinct from exposing
your own SSH server. localhost.run and Pinggy need an available OpenSSH client.
Nexa uses isolated SSH configuration and managed known-host state rather than
offering the user's personal keys or SSH agent.

The managed Cloudflare helper is downloaded from a pinned official release and
verified against its bundled SHA-256 metadata. Automatic helper download is
implemented for Windows x64 and Linux x64/ARM64; use another supported route or
a fixed HTTPS origin where that helper is unavailable. A verified cached helper
can start without re-querying the release API.

Free public routes can expire, change addresses, or be unavailable. Nexa probes
HTTPS identity, POST requests, RPC admission, and the WebSocket upgrade before
advertising a managed route as ready, and retries failed managed connections.
A helper printing a URL is insufficient. After a long offline period or a lost
temporary address, scan a fresh pairing link from the desktop.

Cloudflare describes Quick Tunnels as a testing/development service with no
uptime guarantee. Use your own fixed route when a stable address is required.
See [Cloudflare's Quick Tunnel limits](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/do-more-with-tunnels/trycloudflare/).

Public providers carry remote traffic. Pairing protects access to Nexa; it does
not remove the tunnel provider from the transport path.

## LAN certificate and phone permissions

On the phone, open connection settings and choose **Download LAN certificate**.
Install the public certificate as trusted on that phone. On iOS, also enable
full trust in Certificate Trust Settings. Allow local-network access if the
browser requests it. These are user-managed trust decisions; Nexa does not
install the certificate for you.

Each installation has its own certificate authority. The private signing key
stays on the computer; the phone downloads only the public certificate.
Without LAN trust, automatic selection can retain a reachable public HTTPS
route rather than downgrading to plaintext LAN traffic.

Windows may request firewall permission for the selected private network.
Different Wi-Fi isolation, firewall, VPN, or proxy rules can prevent LAN access.
The phone microphone/camera also needs a trusted secure context and browser/OS
permission. See [Voice and Live](LIVE.md).

## Chat, previews, and appearance

The phone can browse and page through desktop conversations, send/stop work,
answer supplemental questions, and allow or deny a single pending approval.
Requests use the same desktop launch and approval paths; model keys are not
sent to the browser companion. The [native mobile app](MOBILE_APP.md#model-connection-synchronization)
can share portable model connections and API keys through a separate pairing
grant introduced in Desktop 0.18. Existing browser tokens do not receive that grant.

Model connections and model choices come from the desktop resolver. Refresh
available models or enter a custom ID where supported. Dictation uses the
desktop's configured streaming speech recognition. Recognized draft text is
preserved if capture disconnects. A short route interruption pauses capture and
recovers the same dictation session from an owner-scoped transcript snapshot;
a terminal microphone or speech-provider failure is shown explicitly and lets
the user restart dictation.

Phone appearance can follow the desktop or use its own selection. Authorized
theme assets and file previews are served through the authenticated remote
surface. A preview's successful opening is not document validation.

Chat submissions keep a request ID across retries to avoid launching the same
task twice during a network change. Event sequence numbers support incremental
recovery. Long history is paginated, and reconnect does not require sending the
complete trace or original image data as one payload.

While visible and connected, the phone reconciles the current run with the
desktop every three seconds and on return to the foreground. Durable replay
pages include a frozen sequence watermark, so omitted transient previews do
not leave the phone waiting for a nonexistent event. Only the canonical final
message for that run replaces its streamed answer. Replies, reasoning, and
tool activity retain their sequence; completed activity can be expanded after
the final answer. The composer has an opaque reading surface under custom
themes.

## Live

The phone has separate Chat and Live entries. Live uses the same backend as the
desktop, with browser-provided microphone, camera, and screen input where
available. Network switching pauses capture; session leases bound recovery.
Stopping preserves text observations and summaries instead of raw audio/video.

See [Voice and Live](LIVE.md) for supported connection modes, input ordering,
capture cleanup, and record limits.

## Troubleshooting

| Symptom | Next step |
| --- | --- |
| Pairing expired or failed too often | Generate a new code on the desktop |
| Computer identity mismatch | Stop using that link and scan the QR shown by the intended desktop |
| No public route is ready | Inspect provider diagnostics; check OpenSSH/helper download and network access, or configure a fixed origin |
| LAN does not connect | Check certificate trust, browser local-network permission, private-network firewall access, and Wi-Fi isolation |
| Microphone unavailable | Use trusted HTTPS/localhost and grant microphone access; configure desktop speech recognition for dictation |
| Reconnection never completes | Confirm Nexa is still running; check the latest route on the desktop and rescan if the saved temporary addresses are gone |
| Device was revoked | Pair again only if the desktop user intends to restore access |

## Standalone search and speech accounts

Open **Remote access → Devices** on the computer or **Phone settings → Paired connection sync** on the phone. Under the paired device, expand **Share search and speech accounts**. Select the individual Web search, dictation, or read-aloud accounts and choose **Offer selected accounts**. On the other device, refresh the same panel, check the service and endpoint under **Received offers**, select the accounts, and accept them. Selections start empty on both devices. Accepting replaces the corresponding account configuration and preserves device-specific preferences.

Offers expire after ten minutes and can be withdrawn from **Sent offers**. The native connection manager transfers credentials over the authenticated pairing and saves them using the receiving device's encrypted settings storage. The workspace asset transfer has a separate protocol.

## Implementation and verification

- [Remote crate](../../crates/remote/src/lib.rs): authenticated transport and host interface.
- [Public-route manager](../../crates/remote/src/public_access.rs) and
  [helper lifecycle](../../crates/remote/src/tunnel.rs).
- [Desktop bridge](../../apps/desktop/src-tauri/src/remote.rs) and
  [phone client](../../apps/desktop/src/features/remote/remoteClient.ts).
- [Protocol tests](../../crates/remote/tests/remote_protocol.rs),
  [setup regressions](../../apps/desktop/e2e/remote-setup.spec.ts), and
  [phone regressions](../../apps/desktop/e2e/remote-phone.spec.ts).

Run `cargo test -p nexa-remote` from the root and the relevant Playwright specs
from `apps/desktop`. Public-tunnel smoke tests are explicitly ignored by default;
physical phone permissions and real network/provider availability require
separate acceptance.
