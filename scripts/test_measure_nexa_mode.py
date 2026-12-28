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


if __name__ == "__main__":
    unittest.main()
