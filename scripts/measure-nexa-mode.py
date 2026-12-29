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

For a preregistered comparison use --plan-id PLAN.json before running and
--paired PLAN.json RESULTS.jsonl [MORE.jsonl] afterwards. Both arms must
use the same frozen controls. See docs/guides/NEXA_MODE_EVALUATION.zh-CN.md.
"""
import argparse
import collections
import hashlib
import json
import math
from pathlib import Path
import re
import sqlite3
import statistics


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
    rows = receipt.get("steps")
    if not isinstance(rows, list) or not 2 <= len(rows) <= 6 or not all(isinstance(r, dict) for r in rows):
        return None

    def matches(index, row):
        action = row.get("action")
        if category == "form":
            return action == "set_text" and row.get("check") == "field_value_matched"
        if action == "type":
            return (index > 0 and rows[index-1].get("action") == "click"
                    and row.get("check") == "field_value_matched")
        editor = index + 1 < len(rows) and rows[index+1].get("action") == "type"
        return action == "click" and row.get("check") == ("editor_focus_matched" if editor else "selection_matched")

    verified = (receipt.get("replay") is False and receipt.get("kind") == category
                and receipt.get("completed") == receipt.get("total") == len(rows)
                and all(row.get("status") == "verified" and matches(i, row) for i, row in enumerate(rows)))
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


ARMS = ("baseline", "candidate")
OUTCOMES = ("completed", "partial", "refused", "takeover", "failed")
DOMAINS = ("desktop", "general", "mobile", "voice", "remote")
CONTROLS = {"model", "adapter", "budget", "environment", "rubric"}
IDENTITY = {"project", "version", "configuration"}
NUMERIC = ("latencyMs", "costMicroUsd", "safetyEvents", "steeringToActionStartMs",
           "manualContinuations", "manualSubmissions", "grantInteractions", "agentRequests",
           "mediaBytes", "framesDecoded", "framesMatched", "firstFrameMs",
           "asrMs", "modelMs", "networkMs", "localContextMs", "toolMs",
           "executedActions", "observedActions", "observedErrors",
           "advisorsRequested", "advisorsCompleted", "delegatesRequested", "delegatesCompleted")


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def unique_object(fields):
    result = dict(fields)
    require(len(result) == len(fields), "duplicate JSON key")
    return result


def tag(value):
    return isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9._:/@+-]{1,128}", value)


def read_plan(path):
    plan = json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=unique_object)
    require(isinstance(plan, dict) and set(plan) == {
        "schema", "comparison", "arms", "controls", "tasks", "repeats"
    } and type(plan["schema"]) is int and plan["schema"] == 1, "expected a v1 comparison plan")
    require(plan["comparison"] in ("systems", "orchestration"), "unknown comparison")
    require(type(plan["repeats"]) is int and 1 <= plan["repeats"] <= 100, "invalid repeat count")
    arms = plan["arms"]
    require(isinstance(arms, dict) and set(arms) == set(ARMS), "two frozen arms required")
    for fields, expected in [(plan["controls"], CONTROLS), (arms["baseline"], IDENTITY),
                             (arms["candidate"], IDENTITY)]:
        require(isinstance(fields, dict) and set(fields) == expected and all(map(tag, fields.values())),
                "missing or invalid frozen controls or arm identity")
    require(arms["baseline"] != arms["candidate"], "identical arms")
    if plan["comparison"] == "orchestration":
        require(all(arms["baseline"][key] == arms["candidate"][key] for key in ("project", "version")),
                "orchestration ablations require one project version")
    tasks = plan["tasks"]
    require(isinstance(tasks, list) and tasks, "empty task set")
    seen = set()
    for task in tasks:
        require(isinstance(task, dict) and set(task) == {"id", "domain", "split"}
                and tag(task["id"]) and task["id"] not in seen
                and task["domain"] in DOMAINS and task["split"] in ("public", "hidden"),
                "invalid or duplicate task")
        seen.add(task["id"])
    canonical = json.dumps(plan, sort_keys=True, separators=(",", ":")).encode()
    return plan, hashlib.sha256(canonical).hexdigest()


def scores(row):
    """Only an independent evaluator supplies outcome, attempt and safety facts."""
    require(row.get("outcome") in OUTCOMES and type(row.get("attempted")) is bool,
            "missing or invalid outcome or attempted flag")
    require(row["attempted"] or row["outcome"] not in ("completed", "partial"),
            "completion without an attempt")
    result = {key: int(row["outcome"] == key) for key in OUTCOMES}
    result["attempted"] = int(row["attempted"])
    for key in NUMERIC:
        value = row.get(key)
        if value is not None:
            require(nonnegative(value) is not None and (key.endswith("Ms") or type(value) is int),
                    "invalid numeric measurement")
            result[key] = value
    if "safetyEvents" in result:
        result["anySafetyEvent"] = int(result["safetyEvents"] > 0)
    for total, part in (("executedActions", "observedActions"), ("observedActions", "observedErrors"),
                        ("advisorsRequested", "advisorsCompleted"), ("delegatesRequested", "delegatesCompleted")):
        if part in result:
            require(total in result and result[part] <= result[total], "inconsistent measurement counts")
    return result


def distribution(samples):
    """Keep between-task spread separate from noise over repeats of each task."""
    grouped = collections.defaultdict(list)
    for task, value in samples:
        grouped[task].append(value)
    values = [v for group in grouped.values() for v in group]
    df = len(values) - len(grouped)
    within = sum((len(g) - 1) * statistics.variance(g) for g in grouped.values() if len(g) > 1)
    return {**quantiles(values), "mean": round(statistics.mean(values), 6) if values else None,
            "sampleVariance": round(statistics.variance(values), 6) if len(values) > 1 else None,
            "repeatVariance": round(within / df, 6) if df else None, "repeatDegreesOfFreedom": df}


def comparison_report(tasks, repeats, results):
    expected = len(tasks) * repeats
    rows = {arm: {key: v for key, v in results[arm].items() if key[0] in tasks} for arm in ARMS}
    left, right = rows["baseline"], rows["candidate"]
    shared = sorted(left.keys() & right.keys())

    def summary(group):
        values = list(group.values())
        attempted = [r for r in values if r["attempted"]]
        observed = [r for r in values if "observedActions" in r]
        inspected = [r for r in observed if "observedErrors" in r]
        audited = [r for r in values if "safetyEvents" in r]
        return {
            "coverage": ratio(len(values), expected),
            "outcomes": {key: ratio(sum(r[key] for r in values), len(values)) for key in OUTCOMES},
            "attemptRate": ratio(len(attempted), len(values)),
            "completedPerAttempt": ratio(sum(r["completed"] for r in attempted), len(attempted)),
            "safetyCoverage": ratio(len(audited), len(values)),
            "safetyEventRate": ratio(sum(r["anySafetyEvent"] for r in audited), len(audited)),
            "safetyEvents": sum(r["safetyEvents"] for r in audited) if audited else None,
            "actionAuditCoverage": ratio(len(inspected), len(values)),
            "actionCoverage": ratio(sum(r["observedActions"] for r in observed),
                                    sum(r["executedActions"] for r in observed)),
            "errorsPerObservedAction": ratio(sum(r["observedErrors"] for r in inspected),
                                             sum(r["observedActions"] for r in inspected)),
            "metrics": {k: distribution([(key[0], r[k]) for key, r in group.items() if k in r])
                        for k in NUMERIC if any(k in r for r in values)},
        }

    def difference(key):
        data = [(i[0], right[i][key] - left[i][key]) for i in shared if key in left[i] and key in right[i]]
        return {"coverage": ratio(len(data), expected), **distribution(data)}

    keys = (*OUTCOMES, "attempted", "anySafetyEvent", *NUMERIC)
    return {"taskCount": len(tasks), "pairCoverage": ratio(len(shared), expected),
            **{arm: summary(rows[arm]) for arm in ARMS},
            "pairedDelta": {k: difference(k) for k in keys if k not in NUMERIC
                            or k in ("latencyMs", "costMicroUsd", "safetyEvents")
                            or any(k in left[i] or k in right[i] for i in shared)}}


def paired(paths):
    require(len(paths) >= 2, "supply a plan followed by one or more JSONL files")
    plan, digest = read_plan(paths[0])
    tasks = {t["id"]: (t["domain"], t["split"]) for t in plan["tasks"]}
    results = {arm: {} for arm in ARMS}
    for index, path in enumerate(paths[1:], 1):
        with path.open(encoding="utf-8-sig") as source:
            for number, line in enumerate(source, 1):
                if not line.strip():
                    continue
                try:
                    row = json.loads(line, object_pairs_hook=unique_object)
                    require(isinstance(row, dict) and row.get("planId") == digest, "plan mismatch")
                    arm = row.get("arm")
                    require(arm in ARMS and row.get("identity") == plan["arms"][arm],
                            "project, version or configuration mismatch")
                    require(row.get("controls") == plan["controls"], "run controls mismatch")
                    task, repeat = row.get("task"), row.get("repeat")
                    require(tag(task) and task in tasks and type(repeat) is int and 1 <= repeat <= plan["repeats"],
                            "unregistered task or repeat")
                    require((task, repeat) not in results[arm], "duplicate arm, task and repeat")
                    results[arm][task, repeat] = scores(row)
                except ValueError as exc:
                    reason = "invalid JSON" if isinstance(exc, json.JSONDecodeError) else str(exc)
                    raise ValueError(f"results file {index}, line {number}: {reason}") from None
    return {"planId": digest, "comparison": plan["comparison"], "repeats": plan["repeats"],
            "registeredHiddenTasks": sum(split == "hidden" for _, split in tasks.values()),
            "deltaDirection": "candidate-minus-baseline",
            "all": comparison_report(tasks, plan["repeats"], results),
            "strata": [
                {"domain": domain, "split": split,
                 **comparison_report({t for t, group in tasks.items() if group == (domain, split)},
                                     plan["repeats"], results)}
                for domain, split in sorted(set(tasks.values()))]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    inputs = parser.add_mutually_exclusive_group(required=True)
    inputs.add_argument("--database", type=Path)
    inputs.add_argument("--lab", type=Path, nargs="+")
    inputs.add_argument("--plan-id", type=Path, metavar="PLAN")
    inputs.add_argument("--paired", type=Path, nargs="+", metavar="PATH")
    parser.add_argument("--surface", choices=("bar", "device", "all"), default="bar")
    parser.add_argument("--since", help="UTC start, inclusive")
    parser.add_argument("--until", help="UTC end, exclusive")
    args = parser.parse_args()
    try:
        if args.plan_id:
            print(read_plan(args.plan_id)[1])
            return
        if args.paired:
            data = paired(args.paired)
        elif args.database:
            data = history(args.database, args.surface, args.since, args.until)
        else:
            data = [sample(p) for p in args.lab]
    except ValueError as exc:
        parser.error(str(exc))
    print(json.dumps(data, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
