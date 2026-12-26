"""Build the optional Mandarin partial recognizer alongside a desktop binary.

Provide an extracted sherpa_onnx wheel/package and Zipformer directory. This
script does not download anything or modify the system Python environment.
"""
import argparse
import hashlib
import pathlib
import shutil
import subprocess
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
check = subprocess.run([worker, "16000"], cwd=out, input=b"", capture_output=True, check=True, timeout=30)
if check.stdout.strip() != b"ready":
    raise RuntimeError("Recognizer startup failed")
print("Verified", worker, hashlib.sha256(worker.read_bytes()).hexdigest())
