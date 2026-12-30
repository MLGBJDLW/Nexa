"""Pair the two nexa-core test builds. No requests unless --run-api is set.

The default network test uses DeepSeek's official endpoint. On Windows
--saved-provider selects a single existing, approved direct API connection
instead. Both builds must contain the same ignored latency_api test. Tests
use synthetic inputs and can incur charges. No chats or keys enter results.
"""
import argparse
import json
import math
import os
from pathlib import Path
import statistics
import subprocess

CASES = ("chat_zh", "chat_en", "long_zh", "long_en",
         "browser_zh", "browser_en", "panel_zh", "panel_en", "panel_static", "panel_position",
         "history_zh", "history_en")
SAVED = ("qwen", "google", "alibaba_model_studio", "open_ai", "openrouter", "deep_seek")


def collect(args):
    if not args.before or not args.after:
        raise SystemExit("Supply two trusted test binaries.")
    if not args.saved_provider and not os.environ.get("DEEPSEEK_API_KEY"):
        raise SystemExit("Supply DEEPSEEK_API_KEY or choose --saved-provider on Windows.")
    if args.saved_provider and os.name != "nt":
        raise SystemExit("Saved routes require the Windows desktop profile.")
    builds = {"before": args.before.resolve(strict=True), "after": args.after.resolve(strict=True)}
    if builds["before"].samefile(builds["after"]):
        raise SystemExit("Two different build paths are required.")
    selection = args.cases.split(",")
    if len(set(selection)) != len(selection) or not set(selection) <= set(CASES):
        raise SystemExit("Invalid case selection")
    env = dict(os.environ, NEXA_LATENCY_REPEAT="1", RUST_LOG="off", RUST_MIN_STACK="16777216")
    env.pop("NEXA_LATENCY_DEBUG", None)
    test = "latency_api::deepseek_flash_latency"
    if args.saved_provider:
        env["NEXA_LATENCY_SAVED_PROVIDER"] = args.saved_provider
        env.pop("DEEPSEEK_API_KEY", None)
        test = "latency_api::configured_api_latency"
    if args.voice_age:
        env["NEXA_LATENCY_VOICE_AGE"] = "1"
    else:
        env.pop("NEXA_LATENCY_VOICE_AGE", None)
    with args.results.open("x", encoding="utf-8") as output:
        for index in range(args.pairs):
            order = list(builds) if index % 2 == int(args.start_after) else list(reversed(builds))
            # Rotate the first request so a cold process is not specific to one task.
            start = index % len(selection)
            cases = selection[start:] + selection[:start]
            env["NEXA_LATENCY_CASES"] = ",".join(cases)
            for arm in order:
                run = subprocess.run(
                    [str(builds[arm]), test,
                     "--ignored", "--nocapture", "--test-threads=1"],
                    env=env, capture_output=True, text=True, encoding="utf-8", errors="replace",
                    timeout=90 * len(cases) + 30, check=True,
                )
                rows = [json.loads(line.split("NEXA_LATENCY ", 1)[1])
                        for line in run.stdout.splitlines() if "NEXA_LATENCY " in line]
                if [row["case"] for row in rows] != cases:
                    raise RuntimeError("Incomplete or wrong test binary. No automatic retry.")
                for row in rows:
                    row.update(pair=index + 1, arm=arm)
                    print(json.dumps(row, sort_keys=True), file=output, flush=True)
                print(index + 1, arm, sum(row["correct"] for row in rows), "/", len(rows), flush=True)
                if all(row["error"] for row in rows):
                    raise RuntimeError("All requests failed. Check API access before further trials.")


def report(path):
    rows = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]
    for row in rows:
        action = row.get("first_action_ms")
        if action is not None:
            row["after_action_ms"] = row["total_ms"] - action
        attempts = row.get("usage_steps") or []
        if attempts:
            row["first_model_token_ms"] = attempts[0].get("first")
    by_key = {(r["case"], r["pair"], r["arm"]): r for r in rows}
    if not rows or len(rows) != len(by_key):
        raise ValueError("Missing or duplicate rows")
    if any(case not in CASES or arm not in {"before", "after"} for case, _, arm in by_key):
        raise ValueError("Unexpected case or build")
    if any((case, pair, arm) not in by_key
           for case, pair, _ in by_key for arm in ("before", "after")):
        raise ValueError("Incomplete comparison. Keep all observations, including failed runs.")
    if len({(row.get("provider"),row["model"]) for row in rows}) != 1:
        raise ValueError("Cannot compare different providers or models")
    for prefix in ("chat", "long", "history", "browser", "panel", "fallback"):
        def group(case):
            return "fallback" if case in ("panel_static", "panel_position") else case.partition("_")[0]
        keys = sorted({(r["case"], r["pair"]) for r in rows if group(r["case"]) == prefix})
        if not keys:
            continue
        pairs = [(by_key[(*key, "before")], by_key[(*key, "after")]) for key in keys]
        if prefix in ("panel", "fallback") and any(a.get("frame_age_policy") != b.get("frame_age_policy") for a, b in pairs):
            raise ValueError("Frame age policy differs between builds")
        print(prefix, "pairs", len(pairs))
        for arm in zip(*pairs):
            counts = {k: sum(int(r[k]) for r in arm) for k in
                      ("correct", "extra_actions", "wrong_actions", "tool_errors", "rejected")}
            if prefix in ("browser", "panel", "fallback"):
                counts["exactly_one_correct_input"] = sum(
                    r["actions"] == 1 and r["wrong_actions"] == 0 for r in arm
                )
            print(arm[0]["arm"], counts, "errors", sum(r["error"] is not None for r in arm))
        # Only compare speed where both arms satisfied the independent checks.
        # Accuracy above still counts every trial including errors and cancellations.
        for name in ("prepare_ms", "first_model_token_ms", "first_text_ms", "first_action_ms",
                     "after_action_ms", "total_ms", "input_tokens", "output_tokens", "model_calls"):
            if any(name not in row for pair in pairs for row in pair):
                continue
            times = [(a[name], b[name]) for a, b in pairs if a["correct"] and b["correct"]
                     and a[name] is not None and b[name] is not None]
            if not times:
                continue
            summary = [(statistics.median(col), sorted(col)[math.ceil(len(col) * .9) - 1])
                       for col in zip(*times)]
            print(name, "paired_n", len(times), "p50,p90", summary, "paired_delta_p50",
                  statistics.median(b - a for a, b in times))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("results", type=Path)
    cli.add_argument("--run-api", action="store_true")
    cli.add_argument("--start-after", action="store_true", help="Run the candidate first in odd-numbered pairs")
    cli.add_argument("--saved-provider", choices=SAVED, help="One pinned Windows API connection")
    cli.add_argument("--voice-age", action="store_true", help="Use the stricter realtime frame lifetime in the gesture fixture")
    cli.add_argument("--before", type=Path)
    cli.add_argument("--after", type=Path)
    cli.add_argument("--cases", default=",".join(CASES[:8]))
    cli.add_argument("--pairs", type=int, choices=range(1, 31), default=2)
    args = cli.parse_args()
    if args.run_api:
        collect(args)
    report(args.results)
