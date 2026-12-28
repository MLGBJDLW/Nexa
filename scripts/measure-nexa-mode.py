"""Read-only, standard-library-only summary of local Nexa Mode measurements.

Batch share counts identifiable input proposals, including interrupted attempts.
Trigger rates cover turns with explicit host eligibility markers and a terminal
event. A trigger means the host proposed the typed batch, even on later denial.
Completion rates use structurally verified receipts. Task success after reset
or resume requires durable task state. Missing coverage has no success rate.
Inputs per inference pools receipt-confirmed gestures over successful agent_main
requests in covered turns. Local shortcuts in those turns also contribute.
Completion means a terminal completed run without recorded steering, a question
or an approval prompt. It cannot establish goal success across later turns.
Database steering timings use persisted event seconds, not microphone onset.

Optional lab fields on finish: successfulInferences, confirmedInputs and
additionalInputs (counts). A lab can supply steeringToActionStartMs measured
on one clock. No timing is inferred from ASR duration or tool round trips.
"""
import argparse
import collections
import json
import math
from pathlib import Path
import re
import sqlite3


def ratio(numerator, denominator):
    return {"numerator": numerator, "denominator": denominator,
            "value": round(numerator / denominator, 4) if denominator else None}


def batch_metrics(entries):
    def total(key):
        return sum(r.get(key) or 0 for r in entries)

    def category(prefix):
        eligible = [r for r in entries if r.get(prefix + "_eligible")]
        covered = [r for r in eligible if r.get("completed_without_further_input") is not None]
        triggered = [r for r in covered if r.get(prefix + "_triggered")]
        return {
            "eligibleTurns": len(eligible),
            "triggerCoverage": ratio(len(covered), len(eligible)),
            "triggerFraction": ratio(len(triggered), len(covered)),
            "triggeredTurnsWithReceipt": ratio(
                sum(bool(r.get(prefix + "_receipts")) for r in triggered), len(triggered)),
            "verifiedTriggeredTurnFraction": ratio(
                sum(bool(r.get("successful_" + prefix + "s")) for r in triggered), len(triggered)),
            "verifiedReceiptFraction": ratio(total("successful_" + prefix + "s"), total(prefix + "_receipts")),
        }

    def completion(key):
        restored = [r for r in entries if r.get(key)]
        covered = [r for r in restored if r.get("task_done") is not None]
        return {"observedTurns": len(restored), "coverage": ratio(len(covered), len(restored)),
                "successFraction": ratio(sum(r["task_done"] for r in covered), len(covered))}

    return {
        "classifiedReceiptFraction": ratio(total("classified_receipts"), total("batch_receipts")),
        "form": category("form"), "controlChain": category("chain"),
        "taskProgressCoverage": ratio(sum(r.get("task_done") is not None for r in entries), len(entries)),
        "checkpointRestore": completion("checkpoint_restored"),
        "crossRequestResume": completion("resumed_task"),
    }


def autonomy(entries):
    modeled = [r for r in entries if r.get("inputs_per_inference") is not None]
    proposed = [r for r in entries if r.get("input_proposals")]
    with_model = [r for r in proposed if r.get("inferences")]
    tracked = [r for r in entries if r.get("completed_without_further_input") is not None]
    return {
        "confirmedInputsPerInference": ratio(sum(r["confirmed_inputs"] or 0 for r in modeled),
                                             sum(r["inferences"] for r in modeled)),
        "turnsWithInferenceCoverage": len(modeled),
        "batchProposalFraction": ratio(sum(r["batch_proposals"] for r in proposed),
                                       sum(r["input_proposals"] for r in proposed)),
        "batchProposalFractionInInferenceTurns": ratio(sum(r["batch_proposals"] for r in with_model),
                                                       sum(r["input_proposals"] for r in with_model)),
        "turnsWithBatchFraction": ratio(sum(r["batch_proposals"] > 0 for r in proposed), len(proposed)),
        "completedWithoutFurtherInputFraction": ratio(
            sum(r["completed_without_further_input"] for r in tracked), len(tracked)),
        "verifiedBatches": batch_metrics(entries),
    }


def quantiles(items):
    """Use nearest-rank percentiles, preserving the number of valid samples."""
    values = sorted(x for x in items if isinstance(x, (int, float)) and math.isfinite(x))
    if not values:
        return {"n": 0, "p50": None, "p90": None}
    return {"n": len(values), **{f"p{p}": values[math.ceil(len(values) * p / 100) - 1] for p in (50, 90)}}


def history(path, surface, since, until):
    db = sqlite3.connect(path.resolve(strict=True).as_uri() + "?mode=ro", uri=True, timeout=2)
    try:
        db.execute("PRAGMA query_only=ON")
        db.row_factory = sqlite3.Row
        sql = Path(__file__).with_name("fast-mode-latency.sql").read_text(encoding="utf-8")
        if not db.execute("SELECT 1 FROM sqlite_schema WHERE type='view' AND name='control_task_progress'").fetchone():
            sql = sql.replace("SELECT run_id, resumed, state FROM control_task_progress",
                              "SELECT NULL AS run_id, NULL AS resumed, NULL AS state WHERE 0")
        rows = [dict(row) for row in db.execute(sql, dict(surface=surface, since=since, until=until))]
    finally:
        db.close()
    result = {"samples": len(rows), "status": dict(collections.Counter(row["status"] for row in rows))}
    keys = ("elapsed_s", "requests", "model_ms", "mean_ttft_ms", "capture_ms", "first_delivery_s",
            "first_readback_s", "tool_ms", "output_tokens", "tool_sample_output_tokens", "average_frame_age_ms")
    for cohort, entries in [("all", rows), ("completed", [r for r in rows if r["status"] == "completed"])]:
        report = {key: quantiles(r.get(key) for r in entries) for key in keys}
        cache = [r for r in entries if r["cache_read_tokens"] is not None and r["cache_miss_tokens"] is not None]
        hits = sum(r["cache_read_tokens"] for r in cache)
        total = hits + sum(r["cache_miss_tokens"] for r in cache)
        report["cache"] = {"covered": len(cache), "tokenHitFraction": round(hits / total, 4) if total else None}
        for key in ("batches", "planned_actions", "verified_actions", "interrupted_batches", "uncertain_receipts"):
            report[key] = sum(r.get(key) or 0 for r in entries)
        report["autonomy"] = {
            **autonomy(entries),
            "steeringEvents": sum(r["corrections"] or 0 for r in entries),
            "steeringToActionStartEventSeconds": quantiles(
                delay for r in entries for delay in json.loads(r["steering_to_action_start_s"] or "[]")),
        }
        result[cohort] = report
    return result


def nonnegative(value):
    return value if type(value) in (int, float) and 0 <= value <= 2**53 else None


def counters(event, names):
    """Allow only known, numeric measurements, including on malformed lab input."""
    if not isinstance(event, dict):
        return {}
    return {key: value for key in names if (value := nonnegative(event.get(key))) is not None}


def native_batch(line):
    """Read only the isolated WPF fixture's status and timing facts."""
    match = re.fullmatch(r"case=(form|control_chain) elapsed_ms=(\d{1,10}) code=null receipt=(\{.*\})", line)
    if not match:
        return None
    category, elapsed, raw = match.groups()
    try:
        receipt = json.loads(raw)
    except json.JSONDecodeError:
        return None
    expected = {
        "form": [("set_text", "field_value_matched")] * 2,
        "control_chain": [("click", "selection_matched"), ("click", "editor_focus_matched"),
                          ("type", "field_value_matched")],
    }[category]
    rows = receipt.get("steps")
    if not isinstance(rows, list) or len(rows) != len(expected) or not all(isinstance(r, dict) for r in rows):
        return None
    verified = (receipt.get("replay") is False and receipt.get("kind") == category
                and receipt.get("completed") == receipt.get("total") == len(expected)
                and all(row.get("status") == "verified" and (row.get("action"), row.get("check")) == proof
                        for row, proof in zip(rows, expected)))
    return {"kind": category, "receiptVerified": verified, "observeAndBatchMs": int(elapsed),
            "batchMs": nonnegative(receipt.get("elapsedMs")),
            "stepMs": [nonnegative(row.get("elapsedMs")) for row in rows]}


def sample(path):
    """Summarize lab runs without copying transcripts, ids, tool arguments or images."""
    rows, probes, sessions, attempts, delays, fixtures = [], [], [], [], [], []
    asr = None
    batch_steps = proposals = batches = 0
    input_actions = {"verified_sequence", "click", "move", "scroll", "press", "type", "drag",
                     "open_app", "open_url", "switch_app", "tap", "set_text", "scroll_forward",
                     "scroll_backward", "back", "home", "recents"}
    for line in path.read_text(encoding="utf-8-sig").splitlines():
        if line.startswith("case="):
            if (record := native_batch(line)) is not None:
                fixtures.append(record)
            continue
        if line.startswith("LIVE_MEDIA_SERIES "):
            probe = json.loads(line.removeprefix("LIVE_MEDIA_SERIES "))
            if isinstance(probe, dict) and probe.get("unit") == "us" and isinstance(probe.get("durations"), list):
                data = [nonnegative(v) for v in probe["durations"]]
                probes.append({"queueMs": quantiles(x / 1000 for x in data if x is not None),
                               **counters(probe, ["pcmMs", "submitted", "replaced"])})
            continue
        if not line.startswith("{"):
            continue
        event = json.loads(line)
        if not isinstance(event, dict):
            continue
        if "start" in event:
            asr = None
            batch_steps = proposals = batches = 0
        if "asrMs" in event:
            asr = nonnegative(event["asrMs"])
        if isinstance(event.get("action"), str) and event["action"] in input_actions:
            proposals += 1
            if event["action"] == "verified_sequence":
                batches += 1
                if event.get("ok") is True:
                    batch_steps += nonnegative(event.get("completed")) or 0
        if (delay := nonnegative(event.get("steeringToActionStartMs"))) is not None:
            delays.append(delay)
        if isinstance(event.get("metrics"), dict):
            m = event["metrics"]
            sessions.append({
                **counters(m, ["framesReceived", "framesSubmitted", "framesReplaced", "audioMs"]),
                **counters(m.get("transport"), ["lastFrameQueueMs", "lastCommitAckMs", "lastResponseAckMs",
                           "audioCommits", "responseRequests", "responseStarts", "unexpectedCommits",
                           "prefetchedFrames", "prefetchedResponses", "lastCaptureToIngressMs", "lastFrameWriteMs"]),
                "verified": event.get("verified") if type(event.get("verified")) is bool else None,
            })
        if "finish" in event:
            elapsed = nonnegative(event.get("ms"))
            counts = {k: v for k, v in counters(event, [
                "successfulInferences", "confirmedInputs", "additionalInputs"]).items() if type(v) is int}
            calls = counts.get("successfulInferences")
            inputs = counts.get("confirmedInputs")
            attempts.append({
                "input_proposals": proposals, "batch_proposals": batches,
                "inferences": calls, "confirmed_inputs": inputs,
                "inputs_per_inference": inputs / calls if calls and inputs is not None else None,
                "completed_without_further_input": (
                    event["done"] and counts["additionalInputs"] == 0
                    if "additionalInputs" in counts and type(event.get("done")) is bool else None),
            })
            rows.append({"ok": event.get("done") is True, "steps": nonnegative(event.get("steps")),
                         "ms": elapsed, "asrMs": asr, "batchSteps": batch_steps,
                         "speechAndControlMs": asr + elapsed if None not in (asr, elapsed) else None})
            asr = None
            batch_steps = proposals = batches = 0
    return {"attempts": len(rows), "verified": sum(int(r["ok"]) for r in rows),
            "verifiedMs": quantiles(r["ms"] for r in rows if r["ok"]), "rows": rows,
            "probes": probes, "sessions": sessions, "nativeBatches": fixtures,
            "autonomy": {**autonomy(attempts), "steeringToActionStartMs": quantiles(delays)}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    inputs = parser.add_mutually_exclusive_group(required=True)
    inputs.add_argument("--database", type=Path)
    inputs.add_argument("--lab", type=Path, nargs="+")
    parser.add_argument("--surface", choices=("bar", "device", "all"), default="bar")
    parser.add_argument("--since", help="UTC start, inclusive")
    parser.add_argument("--until", help="UTC end, exclusive")
    args = parser.parse_args()
    data = history(args.database, args.surface, args.since, args.until) if args.database else [sample(p) for p in args.lab]
    print(json.dumps(data, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
