"""Summarize saved synthetic trials. Never opens Nexa or an API connection."""
import json
from pathlib import Path
from statistics import median

ROOT = Path(__file__).resolve().parent
SOURCES = ("qwen", "alibaba_model_studio", "google", "open_ai", "deep_seek", "openrouter")


def pairs(source):
    samples = {}
    for line in (ROOT / f"{source}.jsonl").read_text(encoding="utf-8").splitlines():
        r = json.loads(line)
        key = r["provider"], r["model"], r["case"], r["pair"]
        if source in SOURCES and source != key[0]:
            raise ValueError("Unexpected provider")
        arm = samples.setdefault(key, {})
        if r["arm"] in arm:
            raise ValueError("Duplicate sample")
        arm[r["arm"]] = r
    for (provider, model, case, _), arm in samples.items():
        if set(arm) != {"before", "after"}:
            raise ValueError("Unpaired result")
        a, b = arm["before"], arm["after"]
        if case.startswith("panel_") and a.get("frame_age_policy") != b.get("frame_age_policy"):
            raise ValueError("Frame age policy changed")
        yield case, a, b


def show(name, trials):
    both = [(a, b) for a, b in trials if a["correct"] and b["correct"]]
    print(name, "pairs", len(trials), "both passed", len(both))
    for arm in zip(*trials):
        print(arm[0]["arm"], {key: sum(row[key] for row in arm) for key in (
            "correct", "wrong_actions", "extra_actions", "tool_errors", "gate_blocks")})
    for field in ("first_action_ms", "first_text_ms", "total_ms", "input_tokens", "model_calls"):
        values = [(a[field], b[field]) for a, b in both
                  if a[field] is not None and b[field] is not None]
        if not values:
            continue
        old, new = zip(*values)
        print(field, "n", len(values), "medians", median(old), median(new),
              "paired delta", median(b - a for a, b in values),
              "lower", sum(b < a for a, b in values), "totals", sum(old), sum(new))
    measured = [row for _, row in trials if row.get("usage_steps")
                and all(x["ms"] is not None and x["first"] is not None for x in row["usage_steps"])]
    if measured:
        elapsed = sum(row["total_ms"] for row in measured)
        model = sum(x["ms"] for row in measured for x in row["usage_steps"])
        first = sum(x["first"] for row in measured for x in row["usage_steps"])
        print("after measured", len(measured), "model/elapsed", f"{model/elapsed:.1%}",
              "first/model", f"{first/model:.1%}")
        if all(len(row["usage_steps"]) >= 2 for row in measured):
            print("last model step ms median", median(row["usage_steps"][-1]["ms"] for row in measured))


if __name__ == "__main__":
    all_pairs = [sample for provider in SOURCES for sample in pairs(provider)]
    for name, prefixes in [("Nexa Mode", ("panel_",)), ("Computer Use", ("browser_",)),
                           ("Chat", ("chat_", "long_"))]:
        show(name, [(a, b) for case, a, b in all_pairs if case.startswith(prefixes)])
    for name in ("browser-repeat", "screen-stress", "chat-repeat"):
        if (ROOT / f"{name}.jsonl").is_file():
            show(name, [(a, b) for _, a, b in pairs(name)])
