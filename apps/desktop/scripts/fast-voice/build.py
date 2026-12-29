"""Build the optional Mandarin streaming recognizer alongside a desktop binary.

Provide an extracted sherpa_onnx wheel/package and Zipformer directory. This
script does not download anything or modify the system Python environment.
"""
import argparse
import hashlib
import pathlib
import shutil
import subprocess
import struct
import sys

P = pathlib.Path
parser = argparse.ArgumentParser()
parser.add_argument("--sherpa", type=P, required=True, help="sherpa_onnx package with include/ and lib/")
parser.add_argument("--models", type=P, required=True)
parser.add_argument("--desktop-dir", type=P, required=True)
parser.add_argument("--cc", default="gcc" if sys.platform == "win32" else "cc")
args = parser.parse_args()
out = args.desktop_dir.resolve(strict=True) / "fast-voice-zh"
out.mkdir(exist_ok=True)
lib = args.sherpa / "lib"
windows = sys.platform == "win32"
mac = sys.platform == "darwin"
source = P(__file__).with_name("recognizer.c")
worker = out / ("nexa-voice.exe" if windows else "nexa-voice")

# The recognizer is deliberately independent of the host's ONNX Runtime.
if windows:
    libs = ["onnxruntime.dll", "sherpa-onnx-c-api.dll"]
    link = [lib / "sherpa-onnx-c-api.lib"]
else:
    glob = "*.dylib" if mac else "*.so*"
    libs = [p.name for p in lib.glob(glob) if "onnxruntime" in p.name or "sherpa-onnx-c-api" in p.name]
    link = ["-L", lib, "-lsherpa-onnx-c-api", "-Wl,-rpath," + ("@loader_path" if mac else "$ORIGIN")]
for name in libs:
    shutil.copy2(lib / name, out / name)

for name, target in (
    ("encoder-epoch-99-avg-1.int8.onnx", "encoder.onnx"),
    ("decoder-epoch-99-avg-1.onnx", "decoder.onnx"),
    ("joiner-epoch-99-avg-1.int8.onnx", "joiner.onnx"),
    ("tokens.txt", "tokens.txt"),
    ("README.md", "MODEL.md"),
):
    shutil.copy2(args.models / name, out / target)
for license_file in args.sherpa.parent.glob("sherpa_onnx-*.dist-info/licenses/LICENSE"):
    shutil.copy2(license_file, out / "LICENSE-sherpa-onnx")
subprocess.run([args.cc, "-O2", "-Wall", "-I", args.sherpa / "include", source, *link, "-o", worker], check=True)
for rate in (16000, 24000):
    # Two synthetic silent utterances. A stale or repeated end marker must
    # never finalize another stream. No recording device is opened.
    packet = lambda epoch, n=0: struct.pack("<II", epoch, n) + bytes(n * 2)
    samples = packet(1, rate // 4) + packet(1) + packet(2, rate // 4) + packet(1) + packet(2) * 2
    check = subprocess.run([worker, str(rate)], cwd=out, input=samples, capture_output=True,
                           check=True, timeout=30)
    if check.stdout.splitlines() != [b"ready\tfinal-v1", b"1\tfinal\t", b"2\tfinal\t"]:
        raise RuntimeError(f"Recognizer initialization or turn binding failed for {rate} Hz")
print("Verified", worker, hashlib.sha256(worker.read_bytes()).hexdigest())
