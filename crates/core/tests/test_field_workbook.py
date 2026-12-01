"""The independent reader verifies the exported file as a real Excel workbook."""
import sys
import tempfile
import unittest
from pathlib import Path
from openpyxl import Workbook, load_workbook

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))
from field_workbook import process


class FieldWorkbookTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.source = Path(self.tmp.name) / "設備.xlsx"
        self.draft = Path(self.tmp.name) / "draft.xlsx"
        self.create([("A", None), ("B", None), ("C", "=42")])
        self.args = {"sheet": "台账", "keyColumn": "设备", "fieldColumn": "铭牌"}

    def create(self, records):
        workbook = Workbook()
        sheet = workbook.active
        sheet.title = "台账"
        sheet.append(["设备", "铭牌", "说明"])
        for key, value in records:
            sheet.append([key, value, "Original"])
        sheet.column_dimensions["A"].width = 26
        workbook.create_sheet("他表")["A1"] = "=2+2"
        workbook.save(self.source)

    def run_action(self, action, **args):
        return process(self.source, dict(self.args, action=action, **args))

    def test_reordered_workbook_preserved_and_input_is_literal(self):
        self.assertEqual(self.run_action("gaps")["keys"], ["A", "B"])
        self.create([("C","=42"),("B",None),("A",None)])
        before = self.source.read_bytes()
        answer = [{"key":"A","value":"=not-a-formula"}]
        result = process(self.source, dict(self.args, action="export", answers=answer), self.draft)
        self.assertEqual(result["changed"], 1)
        wb = load_workbook(self.draft)
        self.assertEqual(wb["台账"]["B4"].value, "=not-a-formula")
        self.assertEqual(wb["台账"]["B4"].data_type, "s")
        self.assertIsNone(wb["台账"]["B3"].value)
        self.assertEqual(wb["他表"]["A1"].value, "=2+2")
        self.assertEqual(wb["台账"].column_dimensions["A"].width, 26)
        self.assertEqual(self.source.read_bytes(), before)

    def test_conflicts_duplicates_and_changed_source_at_export(self):
        self.create([("A","different"),("D","same"),("B",None),("B",None)])
        keys = ["A","D","B","missing"]
        answers = [{"key": k, "value":"same"} for k in keys]
        review = self.run_action("review", answers=answers)["review"]
        self.assertEqual([r["status"] for r in review], ["conflict","duplicate","conflict","conflict"])
        with self.assertRaises(ValueError):
            self.run_action("gaps")
        with self.assertRaises(ValueError):
            process(self.source, dict(self.args, action="export", answers=[answers[0]]), self.draft)
        self.assertFalse(self.draft.exists())
