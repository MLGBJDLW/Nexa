"""Regression tests for the offline summary. Only synthetic, temporary data."""
import json
from pathlib import Path
import runpy
import sqlite3
import tempfile
import unittest


HERE = Path(__file__).resolve().parent
MEASURE = runpy.run_path(str(HERE / "measure-nexa-mode.py"))
START = "2026-12-28 12:00:00"
SECRET = "not-for-export"


class ModeMeasurements(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "synthetic.db"
        self.db = sqlite3.connect(self.path, isolation_level=None)
        self.addCleanup(self.db.close)
        schema = (HERE.parent / "crates/core/src/migrations/v168_fresh.sql").read_text(encoding="utf-8")
        # Use production table definitions without the app's FTS extensions.
        for name in ("conversations", "messages", "conversation_turns", "agent_task_runs",
                     "agent_run_events", "ai_usage_records"):
            start = schema.index(f"CREATE TABLE {name} (")
            self.db.execute(schema[start:schema.index(";", start)])
        self.db.execute("INSERT INTO conversations(id,provider,model) VALUES('fast-control-test','p','m')")

    def turn(self, name, requests=(), status="completed"):
        self.current = name
        self.seq = 0
        self.db.execute("""INSERT INTO messages(id,conversation_id,role,content,display_artifact_kind)
                           VALUES(?,'fast-control-test','user',?,'fastComputerUse')""", (name, SECRET))
        self.db.execute("""INSERT INTO conversation_turns(id,conversation_id,user_message_id)
                           VALUES(?,'fast-control-test',?)""", (name, name))
        self.db.execute("""INSERT INTO agent_task_runs(id,conversation_id,turn_id,user_message_id,status,
                           started_at,finished_at) VALUES(?,'fast-control-test',?,?,?,?,datetime(?,'+30 seconds'))""",
                        (name, name, name, status, START, START))
        for i, outcome in enumerate(requests):
            self.db.execute("""INSERT INTO ai_usage_records(id,invocation_id,turn_id,occurred_at,request_status)
                               VALUES(?,?,?,?,?)""", (f"{name}-{i}", f"i-{name}-{i}", name, START, outcome))

    def event(self, kind, seconds=0, display="status", **run):
        self.seq += 1
        self.db.execute("""INSERT INTO agent_run_events(run_id,turn_id,event_seq,version,kind,phase,
                           display_kind,payload_json,created_at)
                           VALUES(?,?,?,2,?,'responding',?,?,datetime(?,?))""",
                        (self.current, self.current, self.seq, kind, display,
                         json.dumps({"run": run, "content": SECRET}), START, f"+{seconds} seconds"))

    def start(self, key, action="click", seconds=0):
        self.event("toolStarted", seconds, callId=key, toolName="computer_use",
                   arguments=json.dumps({"action": action, "text": SECRET}))

    def stage(self, code):
        self.seq += 1
        self.db.execute("""INSERT INTO agent_run_events(run_id,turn_id,event_seq,version,kind,phase,
                           display_kind,payload_json,created_at,visibility)
                           VALUES(?,?,?,2,'status','responding','status',?,?,'developer')""",
                        (self.current, self.current, self.seq,
                         json.dumps({"code": code, "content": SECRET}), START))

    def finish(self, key, seconds=0, error=False, **artifacts):
        self.event("toolCompleted", seconds, callId=key, toolName="computer_use", isError=error,
                   artifacts=artifacts or {"data": {"evidence": {"delivery": "delivered", "uncertain": False}}})

    def report(self):
        before = self.path.read_bytes()
        result = MEASURE["history"](self.path, "all", None, None)
        self.assertEqual(before, self.path.read_bytes())
        self.assertNotIn(SECRET, json.dumps(result))
        return result["all"]["autonomy"]

    def test_cache_coverage_requires_a_denominator_and_counts_drafts_without_dispatch(self):
        self.turn("unknown", ["success"])
        self.turn("metered", ["success", "success", "success"])
        self.db.execute("UPDATE ai_usage_records SET cache_read_tokens=75, cache_miss_tokens=25 WHERE id='metered-0'")
        self.db.execute("UPDATE ai_usage_records SET cache_miss_tokens=50 WHERE id='metered-1'")
        self.stage("tool_calls_truncated_by_output_limit")
        self.stage("incomplete_tool_calls_rejected")
        report = MEASURE["history"](self.path, "all", None, None)
        self.assertEqual(report["all"]["cache"], {"covered": 1, "tokenHitFraction": 0.5})
        self.db.row_factory = sqlite3.Row
        sql = (HERE / "fast-mode-latency.sql").read_text(encoding="utf-8")
        self.db.execute("CREATE VIEW control_task_progress AS SELECT NULL run_id,0 resumed,NULL state WHERE 0")
        rows = self.db.execute(sql, dict(surface="all", since=None, until=None)).fetchall()
        row = next(r for r in rows if r["cache_samples"])
        self.assertEqual([row[k] for k in ("cache_samples", "cache_hits", "truncated_tool_drafts",
                                           "invalid_tool_drafts", "tools", "estimated_cost_micro_usd")],
                         [2, 1, 1, 1, 0, None])

    def test_trigger_is_a_proposal_and_only_confirmed_inputs_count(self):
        self.turn("a", ["success", "success", "error"])
        self.start("look", "observe")
        self.finish("look", data={"status": "inspection"})
        self.start("form", "verified_sequence")
        self.finish("form", error=True, code="verified_sequence_stopped",
                    sequence={"total": 2, "completed": 1, "steps": [
                        {"action": "set_text", "status": "verified"},
                        {"action": "set_text", "status": "unverified"}]})
        self.start("scroll", "verified_sequence")
        self.finish("scroll", result={"actionPerformed": True, "actionOutcomeUnknown": False},
                    sequence={"total": 3, "completed": 3, "steps": [
                        {"action": "scroll_forward", "status": "verified"},
                        {"action": "scroll_forward", "status": "verified"},
                        {"action": "screenshot", "status": "verified"}]})
        self.start("failed", "verified_sequence")
        self.finish("failed", error=True, code="invalid_tool_request")
        self.event("done")
        self.turn("b", ["success"])
        self.start("phone", "tap")
        self.finish("phone", result={"actionPerformed": True, "actionOutcomeUnknown": False})
        self.start("uncertain")
        self.finish("uncertain", data={"evidence": {"delivery": "delivered", "uncertain": True}})
        self.event("done")
        self.turn("local")
        self.start("native")
        self.finish("native")
        self.event("done")
        stats = self.report()
        self.assertEqual(stats["batchProposalFraction"], {"numerator": 3, "denominator": 6, "value": 0.5})
        self.assertEqual(stats["batchProposalFractionInInferenceTurns"]["value"], 0.6)
        self.assertEqual(stats["turnsWithBatchFraction"]["value"], 0.3333)
        self.assertEqual(stats["confirmedInputsPerInference"], {"numerator": 4, "denominator": 3, "value": 1.3333})
        self.assertEqual(stats["turnsWithInferenceCoverage"], 2)

    def test_only_first_confirmed_action_after_each_unsuperseded_steering(self):
        self.turn("steered")
        self.start("old")
        self.event("status", 1, "steering")
        self.finish("old", 2)
        self.event("status", 3, "steering")
        self.start("read", "observe", 4)
        self.finish("read", 5, data={"status": "inspection"})
        self.start("next", seconds=6)
        self.finish("next", 8)
        self.start("later", seconds=9)
        self.finish("later", 10)
        self.event("status", 11, "steering")
        self.start("same-second", seconds=11)
        self.finish("same-second", 12)
        self.event("status", 14, "steering")
        self.event("done")
        self.turn("clean")
        self.event("done")
        self.turn("approval")
        self.event("approvalRequested")
        self.event("done")
        self.turn("failure", status="failed")
        self.event("error")
        self.turn("unobserved")
        stats = self.report()
        self.assertEqual(stats["steeringEvents"], 4)
        self.assertEqual(stats["steeringToActionStartEventSeconds"], {"n": 2, "p50": 0, "p90": 3})
        self.assertEqual(stats["completedWithoutFurtherInputFraction"],
                         {"numerator": 1, "denominator": 4, "value": 0.25})
        self.assertIsNone(stats["confirmedInputsPerInference"]["value"])

    def test_trigger_denominators_use_only_observed_eligible_turns(self):
        click = {"action":"click","status":"verified","check":"selection_matched"}
        focus = {"action":"click","status":"verified","check":"editor_focus_matched"}
        text = {"action":"type","status":"verified","check":"field_value_matched"}
        self.turn("chain", ["success"])
        self.stage("verified_chain_eligible")
        self.stage("verified_chain_eligible")
        self.stage("verified_chain_proposed")
        self.start("a","verified_sequence")
        self.finish("a", sequence={"kind":"control_chain","total":3,"completed":3,
                                    "steps":[click,focus,text],"replay":False})
        self.event("done")
        self.turn("unconfirmed")
        self.stage("verified_chain_eligible")
        self.stage("verified_chain_proposed")
        self.start("b","verified_sequence")
        self.finish("b",sequence={"kind":"control_chain","total":2,"completed":2,
                                   "steps":[click,text],"replay":False})
        self.event("done")
        self.turn("no-match")
        self.stage("verified_chain_eligible")
        self.event("done")
        self.turn("missing-terminal")
        self.stage("verified_chain_eligible")
        self.turn("denied",status="cancelled")
        self.stage("verified_form_eligible")
        self.stage("verified_form_proposed")
        self.event("error")
        self.turn("legacy")
        self.start("c","verified_sequence")
        field = {"action":"set_text","status":"verified","check":"field_value_matched"}
        self.finish("c",sequence={"total":2,"completed":2,"steps":[field,field],"replay":False})
        self.start("d","verified_sequence")
        self.finish("d",sequence={"total":2,"completed":2})
        self.event("done")
        stats = self.report()
        self.assertEqual(stats["confirmedInputsPerInference"]["numerator"], 3)
        batches = stats["verifiedBatches"]
        self.assertEqual(batches["classifiedReceiptFraction"]["value"],.75)
        self.assertEqual(batches["form"]["triggerFraction"]["value"],1)
        self.assertEqual(batches["form"]["triggeredTurnsWithReceipt"]["value"],0)
        self.assertEqual(batches["form"]["verifiedReceiptFraction"]["value"],1)
        self.assertEqual(batches["form"]["verifiedTriggeredTurnFraction"]["value"],0)
        chain = batches["controlChain"]
        self.assertEqual(chain["triggerCoverage"]["value"],.75)
        self.assertEqual(chain["triggerFraction"], {"numerator":2,"denominator":3,"value":.6667})
        self.assertEqual(chain["verifiedReceiptFraction"]["value"],.5)
        self.assertEqual(chain["verifiedTriggeredTurnFraction"]["value"],.5)

    def test_reset_and_resume_use_durable_progress_only(self):
        self.turn("one")
        self.stage("control_checkpoint_restored")
        self.event("done")
        old = self.report()["verifiedBatches"]
        self.assertIsNone(old["checkpointRestore"]["successFraction"]["value"])
        self.assertEqual(old["taskProgressCoverage"]["numerator"],0)
        for script in ["v192_control_resume.sql","v193_control_progress.sql"]:
            self.db.executescript((HERE.parent / "crates/core/src/migrations"/script).read_text(encoding="utf-8"))
        for name in ["two","three","expired"]:
            self.turn(name)
            if name != "three":
                self.stage("control_checkpoint_restored")
            self.event("done")
        for name,pending,resumed in [("one",0,1),("two",1,1),("three",1,0)]:
            self.db.execute("""INSERT INTO control_resume_notes(conversation_id,turn_id,sealed_note,
                expires_at,pending,resumed) VALUES('fast-control-test',?,?,unixepoch()+3600,?,?)""",
                            (name, SECRET, pending, resumed))
        stats = self.report()["verifiedBatches"]
        self.assertEqual(stats["checkpointRestore"]["coverage"]["denominator"],3)
        self.assertEqual(stats["checkpointRestore"]["successFraction"]["value"],.5)
        self.assertEqual(stats["crossRequestResume"]["successFraction"]["value"],.5)
        self.assertEqual(stats["taskProgressCoverage"]["value"],.75)

    def test_prefetch_uses_a_numeric_allowlist(self):
        path = self.path.with_suffix(".jsonl")
        path.write_text(json.dumps({"metrics":{"transport":{
            "prefetchedFrames":8,"prefetchedResponses":3,"lastCaptureToIngressMs":4,
            "lastFrameWriteMs":11,"secret":SECRET,"lastResponseAckMs":SECRET}}}), encoding="utf-8")
        session = MEASURE["sample"](path)["sessions"][0]
        self.assertEqual(session, {"prefetchedFrames":8,"prefetchedResponses":3,
                                   "lastCaptureToIngressMs":4,"lastFrameWriteMs":11,"verified":None})

    def test_wpf_sample_is_not_an_inference_or_an_eligibility_marker(self):
        path = self.path.with_suffix(".log")
        receipt = {"kind":"form","total":2,"completed":2,"replay":False,"elapsedMs":140,
                   "steps":[{"action":"set_text","status":"verified","check":"field_value_matched",
                             "text":SECRET,"elapsedMs":60}]*2}
        path.write_text("case=form elapsed_ms=320 code=null receipt=" + json.dumps(receipt), encoding="utf-8")
        report = MEASURE["sample"](path)
        self.assertNotIn(SECRET, json.dumps(report))
        self.assertEqual(report["nativeBatches"], [{"kind":"form","receiptVerified":True,
            "observeAndBatchMs":320,"batchMs":140,"stepMs":[60,60]}])
        self.assertIsNone(report["autonomy"]["verifiedBatches"]["form"]["triggerFraction"]["value"])

    def test_six_named_steps_require_all_six_checks_in_both_reports(self):
        path = self.path.with_suffix(".log")
        focus = {"action":"click", "status":"verified", "check":"editor_focus_matched"}
        text = {"action":"type", "status":"verified", "check":"field_value_matched"}
        receipt = {"kind":"control_chain","total":6,"completed":6,"replay":False,
                   "steps":[focus,text]*3}
        lines = []
        for name in ("good", "wrong-check", "over-limit"):
            self.turn(name)
            if name == "wrong-check":
                receipt["steps"][4] = dict(focus, check="selection_matched")
            if name == "over-limit":
                receipt.update(total=8,completed=8,steps=[focus,text]*4)
            lines.append("case=control_chain elapsed_ms=500 code=null receipt=" + json.dumps(receipt))
            self.start(name,"verified_sequence")
            self.finish(name, sequence=receipt)
            self.event("done")
        path.write_text("\n".join(lines), encoding="utf-8")
        samples = MEASURE["sample"](path)["nativeBatches"]
        self.assertEqual([r["receiptVerified"] for r in samples], [True,False])
        self.assertEqual(self.report()["verifiedBatches"]["controlChain"]["verifiedReceiptFraction"],
                         {"numerator":1, "denominator":3, "value":.3333})

    def test_legacy_batch_without_per_step_proof_has_unknown_input_count(self):
        self.turn("legacy", ["success"])
        self.start("batch", "verified_sequence")
        self.finish("batch", sequence={"total": 2, "completed": 2})
        self.event("toolCompleted", toolName="request_user_input", isError=False)
        self.event("done")
        stats = self.report()
        self.assertEqual(stats["batchProposalFraction"]["value"], 1)
        self.assertIsNone(stats["confirmedInputsPerInference"]["value"])
        self.assertEqual(stats["completedWithoutFurtherInputFraction"]["value"], 0)

    def test_lab_does_not_infer_inference_or_input_counts_from_steps(self):
        path = self.path.with_suffix(".jsonl")
        records = [{"start": SECRET}, {"asrMs": 150}, {"action": "observe"},
                   {"action": "verified_sequence", "ok": False, "completed": 1},
                   {"finish": SECRET, "steps": 3, "ms": 350, "done": True}]
        path.write_text("\n".join(map(json.dumps, records)), encoding="utf-8")
        lab = MEASURE["sample"](path)
        self.assertNotIn(SECRET, json.dumps(lab))
        self.assertEqual(lab["autonomy"]["batchProposalFraction"]["value"], 1)
        self.assertIsNone(lab["autonomy"]["completedWithoutFurtherInputFraction"]["value"])
        self.assertIsNone(lab["autonomy"]["confirmedInputsPerInference"]["value"])
        self.assertEqual(lab["autonomy"]["steeringToActionStartMs"]["n"], 0)
        records += [{"start": SECRET}, {"steeringToActionStartMs": 117}, {"action": "click"},
                    {"finish": SECRET, "done": True, "successfulInferences": 1,
                     "confirmedInputs": 2, "additionalInputs": 0}]
        path.write_text("\n".join(map(json.dumps, records)), encoding="utf-8")
        stats = MEASURE["sample"](path)["autonomy"]
        self.assertEqual(stats["confirmedInputsPerInference"]["value"], 2)
        self.assertEqual(stats["batchProposalFraction"]["value"], 0.5)
        self.assertEqual(stats["steeringToActionStartMs"]["p50"], 117)
        self.assertEqual(stats["completedWithoutFurtherInputFraction"]["denominator"], 1)


class PairedEvaluation(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.plan = Path(temp.name) / "plan.json"
        self.runs = Path(temp.name) / "results.jsonl"
        self.spec = {
            "schema": 1, "comparison":"orchestration", "repeats":2,
            "arms": {arm:{"project":"synthetic","version":"fixture", "configuration":arm}
                     for arm in ("baseline","candidate")},
            "controls":{"model":SECRET,"adapter":"test","budget":"1","environment":"fixture","rubric":"v1"},
            "tasks":[{"id":SECRET, "domain":"desktop","split":"hidden"},
                     {"id":"general", "domain":"general","split":"public"}]}
        self.freeze()

    def freeze(self):
        self.plan.write_text(json.dumps(self.spec), encoding="utf-8")
        self.digest = MEASURE["read_plan"](self.plan)[1]

    def row(self, arm, repeat, outcome="completed", **fields):
        return {"planId": self.digest, "arm":arm, "identity":self.spec["arms"][arm],
                "controls":self.spec["controls"], "task":SECRET, "repeat":repeat,
                "outcome":outcome, "attempted":True, "transcript":SECRET, **fields}

    def compare(self, *records):
        self.runs.write_text("\n".join(map(json.dumps,records)), encoding="utf-8")
        before = self.runs.read_bytes()
        report = MEASURE["paired"]([self.plan,self.runs])
        self.assertEqual(before, self.runs.read_bytes())
        self.assertNotIn(SECRET, json.dumps(report,allow_nan=False))
        return report

    def test_paired_differences_keep_denominators_domains_and_repeat_variance(self):
        report = self.compare(
            self.row("baseline",1,"failed",latencyMs=10, costMicroUsd=500,
                     safetyEvents=1,executedActions=10,observedActions=3,observedErrors=1),
            self.row("candidate",2,"partial",latencyMs=26, safetyEvents=0),
            self.row("candidate",1,latencyMs=12, costMicroUsd=450, safetyEvents=0,
                     advisorsRequested=4,advisorsCompleted=3,executedActions=10,observedActions=10,observedErrors=2),
            self.row("baseline",2,"refused",attempted=False,latencyMs=20),
            self.row("baseline",1,"takeover",task="general",latencyMs=5000))
        all_rows = report["all"]
        self.assertEqual(all_rows["pairCoverage"], {"numerator":2, "denominator":4, "value":.5})
        self.assertEqual(all_rows["baseline"]["attemptRate"]["value"],.6667)
        self.assertEqual(all_rows["baseline"]["outcomes"]["takeover"]["numerator"],1)
        self.assertEqual(all_rows["baseline"]["actionCoverage"]["value"],.3)
        self.assertEqual(all_rows["candidate"]["errorsPerObservedAction"]["value"],.2)
        self.assertEqual(all_rows["candidate"]["metrics"]["advisorsCompleted"]["mean"],3)
        delta = all_rows["pairedDelta"]
        self.assertEqual(delta["latencyMs"]["mean"],4)
        self.assertEqual(delta["latencyMs"]["sampleVariance"],8)
        self.assertEqual(delta["latencyMs"]["repeatVariance"],8)
        self.assertEqual(delta["costMicroUsd"]["mean"],-50)
        self.assertEqual(delta["completed"]["mean"],.5)
        self.assertEqual(delta["anySafetyEvent"]["mean"],-1)
        self.assertEqual(delta["anySafetyEvent"]["coverage"]["value"],.25)
        self.assertIsNone(delta["anySafetyEvent"]["sampleVariance"])
        hidden, public = report["strata"]
        self.assertEqual((hidden["domain"],hidden["split"]), ("desktop","hidden"))
        self.assertEqual(hidden["pairCoverage"]["value"],1)
        self.assertEqual(public["pairCoverage"]["value"],0)
        self.assertIsNone(public["pairedDelta"]["completed"]["mean"])
        self.assertIsNone(public["baseline"]["safetyEventRate"]["value"])

    def test_invalid_rows_are_not_silently_dropped_or_echoed(self):
        good = self.row("candidate",1)
        for change in [
            {"planId":SECRET}, {"identity":dict(good["identity"],version="v3")},
            {"identity":self.spec["arms"]["baseline"]}, {"task":"unexpected"}, {"repeat":3},
            {"attempted":False}, {"outcome":"unknown"}, {"repeat":True},
            {"safetyEvents":True}, {"safetyEvents":.25}, {"costMicroUsd":-1},
            {"latencyMs":float("nan")}, {"latencyMs":float("inf")},
            {"advisorsRequested":2,"advisorsCompleted":3},
            {"observedErrors":1}, {"executedActions":0,"observedActions":1},
            *({"controls":dict(good["controls"],**{k:"changed"})} for k in good["controls"])
        ]:
            with self.assertRaises(ValueError) as ctx:
                self.compare({**good,**change})
            self.assertNotIn(SECRET,str(ctx.exception))
        with self.assertRaisesRegex(ValueError,"duplicate"):
            self.compare(good,good)

    def test_systems_pin_each_version_and_plan_revisions_cannot_mix(self):
        old = self.digest
        self.spec["arms"]["candidate"]["version"] = "v2"
        with self.assertRaisesRegex(ValueError,"one project version"):
            self.freeze()
        self.spec["comparison"] = "systems"
        self.spec["arms"]["candidate"]["project"] = "second"
        self.freeze()
        self.assertNotEqual(old,self.digest)
        report = self.compare(self.row("candidate",1),self.row("baseline",1))
        self.assertEqual(report["all"]["pairCoverage"]["numerator"],1)
        self.spec["tasks"].append(self.spec["tasks"][0])
        with self.assertRaisesRegex(ValueError,"duplicate task"):
            self.freeze()


if __name__ == "__main__":
    unittest.main()
