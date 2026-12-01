"""The independent reader verifies the exported file as a real Excel workbook."""
import hashlib
import io
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile
from xml.etree import ElementTree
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

    def export_answers(self, answers, workbook_hash=None):
        if workbook_hash is None:
            workbook_hash = self.run_action("review", answers=answers)["workbookHash"]
        return process(self.source, dict(self.args, action="export", answers=answers,
                                        workbookHash=workbook_hash), self.draft)

    def test_replacement_with_identical_key_and_blank_target_requires_new_review(self):
        answers = [{"key": "A", "value": "SX-212"}]
        reviewed = self.run_action("review", answers=answers)
        workbook = load_workbook(self.source)
        workbook["台账"]["C2"] = "Replacement"
        workbook.save(self.source)
        replaced = self.source.read_bytes()
        with self.assertRaisesRegex(ValueError, "FIELD_WORKBOOK_CHANGED"):
            self.export_answers(answers, reviewed["workbookHash"])
        self.assertFalse(self.draft.exists())
        self.assertEqual(self.source.read_bytes(), replaced)
        self.export_answers(answers)
        result = load_workbook(self.draft)["台账"]
        self.assertEqual((result["B2"].value, result["C2"].value), ("SX-212", "Replacement"))

    def test_replacement_after_hashing_uses_the_reviewed_bytes_for_output(self):
        answers = [{"key": "A", "value": "SX-212"}]
        reviewed = self.run_action("review", answers=answers)
        replacement = load_workbook(self.source)
        replacement["台账"]["C2"] = "Replaced after digest"
        replacement_bytes = io.BytesIO()
        replacement.save(replacement_bytes)
        sha256 = hashlib.sha256

        def replace_after_hashing(snapshot):
            result = sha256(snapshot)
            self.source.write_bytes(replacement_bytes.getvalue())
            return result

        with patch("field_workbook.hashlib.sha256", side_effect=replace_after_hashing):
            self.export_answers(answers, reviewed["workbookHash"])
        source = load_workbook(self.source)["台账"]
        draft = load_workbook(self.draft)["台账"]
        self.assertEqual((source["B2"].value, source["C2"].value), (None, "Replaced after digest"))
        self.assertEqual((draft["B2"].value, draft["C2"].value), ("SX-212", "Original"))

    def test_reordered_workbook_preserved_and_input_is_literal(self):
        self.assertEqual(self.run_action("gaps")["keys"], ["A", "B"])
        self.create([("C","=42"),("B",None),("A",None)])
        before = self.source.read_bytes()
        answer = [{"key":"A","value":"=not-a-formula"}]
        result = self.export_answers(answer)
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
            self.export_answers([answers[0]])
        self.assertFalse(self.draft.exists())

    def test_manual_calculation_and_actual_cross_sheet_cached_values(self):
        wb=load_workbook(self.source)
        wb.calculation.calcMode="manual"
        wb["他表"]["A1"]='=COUNTA(台账!B2:B4)'
        wb.save(self.source)
        # openpyxl deliberately omits caches. Inject the old real XML number.
        with zipfile.ZipFile(self.source) as archive:
            parts=[(item,archive.read(item)) for item in archive.infolist()]
        with zipfile.ZipFile(self.source,"w") as archive:
            for item,data in parts:
                if item.filename in ("xl/worksheets/sheet1.xml","xl/worksheets/sheet2.xml"):
                    namespace = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
                    root = ElementTree.fromstring(data)
                    for cell in root.iter(namespace+"c"):
                        if cell.find(namespace+"f") is not None:
                            cache=cell.find(namespace+"v")
                            if cache is None:
                                cache=ElementTree.SubElement(cell,namespace+"v")
                            cache.text="1"
                    data = ElementTree.tostring(root, encoding="utf-8")
                archive.writestr(item,data)
        self.assertEqual(load_workbook(self.source,data_only=True)["他表"]["A1"].value,1)
        self.export_answers([{"key": "B", "value": "ABC"}])
        draft=load_workbook(self.draft)
        self.assertEqual(draft.calculation.calcMode,"auto")
        self.assertTrue(draft.calculation.forceFullCalc and draft.calculation.fullCalcOnLoad)
        self.assertEqual(draft["他表"]["A1"].value,'=COUNTA(台账!B2:B4)')
        self.assertIsNone(load_workbook(self.draft,data_only=True)["他表"]["A1"].value)
        self.assertIsNone(load_workbook(self.draft,data_only=True)["台账"]["B4"].value)

    def test_array_formula_followers_are_protected_and_their_cache_is_invalidated(self):
        self.create([("A", None), ("B", None), ("C", "=10"), ("D", 10), ("E", None)])
        with zipfile.ZipFile(self.source) as archive:
            parts = [(item, archive.read(item)) for item in archive.infolist()]
        with zipfile.ZipFile(self.source, "w") as archive:
            for item, data in parts:
                if item.filename == "xl/worksheets/sheet1.xml":
                    root = ElementTree.fromstring(data)
                    ns = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
                    formula = root.find(f".//{ns}c[@r='B4']/{ns}f")
                    formula.set("t", "array")
                    formula.set("ref", "B4:B6")
                    data = ElementTree.tostring(root, encoding="utf-8")
                archive.writestr(item, data)
        self.assertEqual(self.run_action("gaps")["keys"], ["A", "B"])
        self.assertEqual(load_workbook(self.source, data_only=True)["台账"]["B5"].value, 10)
        answer = [{"key": "A", "value": "read"}]
        self.export_answers(answer)
        self.assertIsNone(load_workbook(self.draft, data_only=True)["台账"]["B5"].value)
