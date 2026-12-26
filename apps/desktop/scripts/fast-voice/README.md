# Optional Mandarin recognizer for Nexa Mode

This small process reads mono PCM16 from Nexa over anonymous pipes. It runs
independently of the main process's ONNX Runtime version. The desktop starts
it only in Nexa Mode voice control. It never opens the microphone, accesses the
screen, calls a cloud API or writes audio to disk. The selected realtime
connection still receives microphone audio and approved images.

Build the desktop first. Provide an extracted [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx)
package with C headers, import library and runtime, plus the extracted
[Chinese 14M streaming model](https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-streaming-zipformer-zh-14M-2023-02-23.tar.bz2).
The Windows build used sherpa-onnx 2.0.4, GCC x64, the int8 encoder and
joiner, and the full decoder. The archive used here has SHA-256
`2cbd71b640d9c37d3784f29367333a4577b0398b62e9deeed418170b081cba8b`.
Keep the model and dependency licenses with bundled files.

```powershell
python apps/desktop/scripts/fast-voice/build.py --sherpa <package-root>/sherpa_onnx --models <extracted-model> --desktop-dir <directory-containing-nexa>
```

The helper writes `fast-voice-zh` next to the application binary and checks
the worker's startup handshake. Use the corresponding architecture and
platform libraries for each native build. The Linux and macOS branches
require a native packaging and runtime check. macOS application signing
must follow staging. If the helper is absent, the desktop continues with
the selected realtime provider and its own transcript.

The decoder returns partial words for each speech turn. It can revoke a
pending action on a stop request. It never selects a target, authorizes an
input or modifies a model coordinate. No wake word is required.
