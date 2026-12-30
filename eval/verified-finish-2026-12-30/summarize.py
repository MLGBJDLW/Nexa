"""Recompute the API comparisons offline. Raw rows contain only synthetic task metrics."""
import json
import math
from collections import Counter
from pathlib import Path
from statistics import median

ROOT = Path(__file__).resolve().parent
PROVIDERS = ("google", "alibaba_model_studio", "qwen", "open_ai", "openrouter", "deep_seek")


def pairs(file, tasks, repeats, providers=PROVIDERS):
    by_key = {}
    for line in (ROOT / file).read_text(encoding="utf-8").splitlines():
        row = json.loads(line)
        key = row["provider"], row["case"], row["pair"], row["arm"]
        if key in by_key:
            raise ValueError(f"Duplicate pair member {key}")
        if row["first_action_ms"] is not None:
            row["finish_ms"] = row["total_ms"] - row["first_action_ms"]
        if row.get("usage_steps"):
            row["first_model_ms"] = row["usage_steps"][0].get("first")
        by_key[key] = row
    result = []
    for provider in providers:
        for task in tasks:
            for rep in range(1, repeats + 1):
                a, b = (by_key.pop((provider, task, rep, arm)) for arm in ("before", "after"))
                if a["model"] != b["model"] or a["frame_age_policy"] != b["frame_age_policy"]:
                    raise ValueError("Different model or frame age")
                result.append((a, b))
    if by_key:
        raise ValueError("Unexpected rows")
    return result


def stats(samples):
    both = [(a, b) for a, b in samples if a["correct"] and b["correct"]]
    out = {"n": len(samples), "both": len(both)}
    for arm in zip(*samples):
        counts = {k: sum(int(row[k]) for row in arm) for k in (
            "correct", "wrong_actions", "extra_actions", "actions", "gate_blocks",
            "tool_errors", "rejected", "green_mentioned", "observed_after_action")}
        counts["calls"] = dict(Counter(row["model_calls"] for row in arm))
        counts["one_correct_action"] = sum(
            r["actions"] == 1 and not r["wrong_actions"] for r in arm
        )
        out[arm[0]["arm"]] = counts
    for k in ("prepare_ms", "first_model_ms", "first_text_ms", "first_action_ms",
              "finish_ms", "total_ms", "input_tokens", "output_tokens", "model_calls"):
        matched = [(a[k], b[k]) for a, b in both if a.get(k) is not None and b.get(k) is not None]
        if not matched:
            continue
        columns = list(zip(*matched))
        out[k] = {"n": len(matched), "p50": [median(x) for x in columns],
                  "p90": [sorted(x)[math.ceil(.9 * len(x)) - 1] for x in columns],
                  "total": [sum(x) for x in columns],
                  "median_change": median(y - x for x, y in matched),
                  "faster": sum(y < x for x, y in matched)}
    return out


def main():
    matrix = pairs("matrix.jsonl", [f"{s}_{lang}" for s in ("chat", "long", "panel", "browser")
                                    for lang in ("zh", "en")], 2)
    dialog = pairs("history.jsonl", ["history_zh", "history_en"], 1)
    retry = pairs("history-retry.jsonl", ["history_zh", "history_en"], 1, ["openrouter"])
    short = pairs("short.jsonl", ["chat_zh", "chat_en"], 2)
    extra = pairs("tail.jsonl", ["chat_zh", "chat_en"], 3, ["alibaba_model_studio", "open_ai"])
    controls = pairs("fallback.jsonl", ["panel_static", "panel_position"], 1, ["deep_seek", "qwen"])
    confirmed = pairs("panel.jsonl", ["panel_en", "panel_zh"], 2)
    groups = {key: [(a, b) for a, b in matrix if a["case"].startswith(key + "_")]
              for key in ("chat", "long", "browser", "panel")}
    groups["panel_initial"] = groups.pop("panel")
    groups["chat_initial"] = groups["chat"]
    groups.update(history=dialog, panel=confirmed, chat_repeat=short, history_retry=retry, fallback=controls)
    groups["chat"] = groups["chat_initial"] + short
    # Targeted retest is intentionally not part of the balanced vendor mix.
    groups["slow_routes"] = extra
    groups["all_chat"] = groups["chat"] + groups["long"] + dialog + retry
    groups["control"] = confirmed + groups["browser"]
    summary = {}
    for group, sample in groups.items():
        summary[group] = {"all": stats(sample)}
        for provider in PROVIDERS:
            selection = [(a, b) for a, b in sample if a["provider"] == provider]
            if selection:
                summary[group][provider] = stats(selection)
    print(json.dumps(summary, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
