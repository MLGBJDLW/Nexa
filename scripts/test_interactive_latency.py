"""Exercise the latency report on a synthetic, read-only Nexa database."""
import json
import re
import sqlite3
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent


class InteractiveLatency(unittest.TestCase):
    def setUp(self):
        schema = (SCRIPTS.parent / "crates/core/src/migrations/v168_fresh.sql").read_text("utf-8")
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.row_factory = sqlite3.Row
        self.db.execute("PRAGMA foreign_keys=OFF")
        for name in ("messages", "agent_task_runs", "agent_run_events", "agent_task_run_events"):
            self.db.execute(re.search(rf"CREATE TABLE {name} \(.*?\);", schema, re.S)[0])

    def add_run(self, idx):
        run, turn = f"private-r{idx}", f"private-t{idx}"
        conv = "fast-control-private" if idx == 0 else "private"
        marker = "fastComputerUse" if idx < 2 else None
        self.db.execute(
            "INSERT INTO messages(id,conversation_id,role,display_artifact_kind) VALUES (?,?,'user',?)",
            (turn, conv, marker),
        )
        self.db.execute(
            """INSERT INTO agent_task_runs
               (id,conversation_id,turn_id,user_message_id,status,started_at,finished_at,provider,model)
               VALUES (?,?,?,?,'completed','2026-01-01','2026-01-02',?,?)""",
            (run, conv, turn, turn, f"private-provider{idx % 2}", "private-model"),
        )
        if idx == 5:
            return

        events = [("status", "{bad")]
        timings = [
            ("model_request_start_ms", 70), ("first_decoded_event_ms", 318),
            ("first_visible_token_ms", 332), ("first_answer_text_ms", 908),
            ("first_answer_text_ms", 1250),
        ]
        if idx < 3:
            timings.extend([
                ("first_control_receipt_ms", 361), ("first_input_receipt_ms", 461),
                ("first_verified_effect_ms", 512),
            ])
        for stage, ms in timings:
            data = dict(kind="turnLaunchMetric", stage=stage, elapsedMs=ms)
            events.append(("status", json.dumps(data)))
        if idx < 4:
            name = "computer_use" if idx < 3 else "read_file"
            events.append(("toolStarted", json.dumps(dict(run=dict(toolName=name)))))
        for seq, (kind, payload) in enumerate(events, 1):
            self.db.execute(
                """INSERT INTO agent_run_events
                   (run_id,turn_id,event_seq,version,kind,phase,visibility,payload_json)
                   VALUES (?,?,?,2,?,'routing','internal',?)""",
                (run, turn, seq, kind, payload),
            )

        for stage, key, ms in [
            ("frontend_first_answer_paint_ms", turn, 1022),
            ("frontend_first_paint_ms", turn, 380),
            ("frontend_first_paint_ms", "private-other-turn", 5),
        ]:
            payload = json.dumps(dict(kind="turnLaunchMetric", turnId=key, elapsedMs=ms))
            self.db.execute(
                """INSERT INTO agent_task_run_events(id,run_id,event_type,label,payload_json)
                   VALUES (?,?,'telemetry',?,?)""",
                (run + key + stage, run, stage, payload),
            )

    def test_measures_only_matched_turns(self):
        for idx in range(6):
            self.add_run(idx)
        self.db.execute("PRAGMA query_only=ON")
        query = (SCRIPTS / "interactive-latency.sql").read_text("utf-8")
        rows = [dict(r) for r in self.db.execute(query)]
        self.assertEqual([r["surface"] for r in rows], [
            "unknown", "no_tool_observed", "other_tools", "control_tool", "nexa_device", "nexa_bar",
        ])
        self.assertIsNone(rows[0]["launch_to_request_ms"])
        for row in rows[1:]:
            self.assertEqual(row["request_to_decoded_ms"], 248)
            self.assertEqual(row["frontend_first_visible_ms"], 380)
            self.assertEqual(row["launch_to_first_answer_event_ms"], 908)
            self.assertEqual(row["frontend_first_answer_paint_ms"], 1022)
        self.assertNotIn("private", str(rows))
        self.assertEqual(len({r["provider_group"] for r in rows}), 2)
        self.assertEqual(len({r["model_group"] for r in rows}), 2)
        self.assertIsNone(rows[1]["first_input_receipt_ms"])
        self.assertEqual(rows[-1]["first_control_receipt_ms"], 361)
        self.assertEqual(rows[-1]["first_input_receipt_ms"], 461)
        self.assertEqual(rows[-1]["first_verified_effect_ms"], 512)


if __name__ == "__main__":
    unittest.main()
