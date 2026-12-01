"""The independent reader verifies the exported file as a real Excel workbook."""
import sys
import tempfile
import unittest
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
        process(self.source,dict(self.args,action="export",answers=[{"key":"B","value":"ABC"}]),self.draft)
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
        process(self.source, dict(self.args, action="export", answers=answer), self.draft)
        self.assertIsNone(load_workbook(self.draft, data_only=True)["台账"]["B5"].value)
