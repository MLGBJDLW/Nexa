"""Inspect or fill blank cells in an XLSX by a unique business key."""
import hashlib
import io
import json
import posixpath
import sys
import zipfile
from bisect import bisect_left, bisect_right
from xml.dom import minidom

MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def children(element, name):
    return [n for n in element.childNodes if n.nodeType == n.ELEMENT_NODE and n.localName == name]


def text(element):
    return "".join(n.data for n in element.childNodes if n.nodeType in (n.TEXT_NODE, n.CDATA_SECTION_NODE))


def rich_text(element):
    return "".join(text(t) for t in children(element, "t")) + "".join(
        text(t) for r in children(element, "r") for t in children(r, "t"))


def column_num(ref):
    i = 0
    for char in ref:
        if not "A" <= char <= "Z":
            break
        i = i * 26 + ord(char) - 64
    return i


def cell_value(cell, strings):
    if not cell:
        return ""
    if children(cell, "f"):
        return None  # A formula, including one displaying a blank, is owned by the workbook.
    if cell.getAttribute("t") == "inlineStr":
        return "".join(rich_text(item) for item in children(cell, "is"))
    values = children(cell, "v")
    value = text(values[0]) if values else ""
    if cell.getAttribute("t") == "s":
        return strings[int(value)]
    return value


def read_xml(book, name):
    data = book.read(name)
    if b"<!DOCTYPE" in data.upper() or b"<!ENTITY" in data.upper():
        raise ValueError("Unsupported XML declarations in workbook")
    return minidom.parseString(data)


def coordinates(cell):
    return int("".join(c for c in cell if c.isdigit())), column_num(cell)


def rectangle(reference):
    bounds = reference.replace("$", "").split(":")
    return coordinates(bounds[0]) + coordinates(bounds[-1])


def calculated_ranges(document):
    return [rectangle(formula.getAttribute("ref"))
            for formula in document.getElementsByTagNameNS(MAIN, "f")
            if formula.getAttribute("t") in ("array", "dataTable") and formula.hasAttribute("ref")]


def clear_formula_caches(document):
    ranges = calculated_ranges(document)
    by_row = {}
    formula_cells = set()
    for cell in document.getElementsByTagNameNS(MAIN, "c"):
        if children(cell, "f"):
            formula_cells.add(cell)
        if ranges:
            row, col = coordinates(cell.getAttribute("r"))
            by_row.setdefault(row, {})[col] = cell
    # A multi-cell formula stores its formula only on its anchor.
    # Find cached follower cells without enumerating empty cells in large ranges.
    rows = sorted(by_row)
    columns = {row: sorted(cells) for row, cells in by_row.items()}
    for top, left, bottom, right in ranges:
        for row in rows[bisect_left(rows, top):bisect_right(rows, bottom)]:
            cols = columns[row]
            formula_cells.update(by_row[row][col] for col in cols[bisect_left(cols, left):bisect_right(cols, right)])
    changed = False
    for cell in formula_cells:
        for cached in children(cell, "v"):
            cell.removeChild(cached)
            changed = True
    return changed


def request_calculation(workbook):
    root = workbook.documentElement
    existing = children(root, "calcPr")
    if existing:
        calc = existing[0]
    else:
        calc = workbook.createElementNS(MAIN, (root.prefix + ":" if root.prefix else "") + "calcPr")
        # The OOXML workbook sequence places calcPr before these optional sections.
        later = {"oleSize", "customWorkbookViews", "pivotCaches", "smartTagPr", "smartTagTypes",
                 "webPublishing", "fileRecoveryPr", "webPublishObjects", "extLst"}
        root.insertBefore(calc, next((n for n in root.childNodes if n.nodeType == n.ELEMENT_NODE and n.localName in later), None))
    calc.setAttribute("calcMode", "auto")
    calc.setAttribute("fullCalcOnLoad", "1")
    calc.setAttribute("forceFullCalc", "1")


def process(source, request, output=None):
    limit = 32 * 1024 * 1024
    with open(source, "rb") as stream:
        snapshot = stream.read(limit + 1)
    if len(snapshot) > limit:
        raise ValueError("Workbook exceeds 32 MiB")
    workbook_hash = hashlib.sha256(snapshot).hexdigest()
    if output and request.get("workbookHash") != workbook_hash:
        raise ValueError("FIELD_WORKBOOK_CHANGED: Review the changed workbook before exporting.")
    with zipfile.ZipFile(io.BytesIO(snapshot)) as book:
        entries = book.infolist()
        if len(entries) > 8192 or sum(part.file_size for part in entries) > 96 * 1024 * 1024:
            raise ValueError("Workbook is too large to inspect")
        wb = read_xml(book, "xl/workbook.xml")
        rels = read_xml(book, "xl/_rels/workbook.xml.rels")
        paths = {rel.getAttribute("Id"): rel.getAttribute("Target") for rel in rels.documentElement.childNodes
                 if rel.nodeType == rel.ELEMENT_NODE and rel.getAttribute("TargetMode") != "External"}
        sheets = {sheet.getAttribute("name"): paths[sheet.getAttributeNS(REL, "id")]
                  for sheet in wb.getElementsByTagNameNS(MAIN, "sheet") if sheet.getAttributeNS(REL, "id") in paths}
        sheet = request.get("sheet") or next(iter(sheets))
        target = sheets[sheet]
        part = target.lstrip("/") if target.startswith("/") else posixpath.normpath(posixpath.join("xl", target))
        xml = read_xml(book, part)
        prefix = xml.documentElement.prefix
        def element(name):
            return xml.createElementNS(MAIN, (prefix + ":" if prefix else "") + name)
        if xml.documentElement.localName != "worksheet":
            raise ValueError("Choose a worksheet")
        sheet_data = xml.getElementsByTagNameNS(MAIN, "sheetData")[0]
        rows = children(sheet_data, "row")
        strings = []
        if "xl/sharedStrings.xml" in book.namelist():
            strings = [rich_text(s) for s in read_xml(book, "xl/sharedStrings.xml").getElementsByTagNameNS(MAIN, "si")]
        def cells(row):
            return {column_num(c.getAttribute("r")): c for c in children(row, "c")}
        if not rows:
            raise ValueError("Worksheet has no header row")
        headers = {col: cell_value(c, strings) for col, c in cells(rows[0]).items()}
        labels = [name for name in headers.values() if name]
        if len(set(labels)) != len(labels):
            raise ValueError("Use unique column headers")
        if request["action"] == "inspect":
            return {"sheets": list(sheets), "sheet": sheet, "columns": labels}
        if request["keyColumn"] == request["fieldColumn"]:
            raise ValueError("Choose different columns")
        key_col, value_col = [next(col for col, label in headers.items() if label == request[k])
                              for k in ("keyColumn", "fieldColumn")]
        head_ref = cells(rows[0])[value_col].getAttribute("r")
        col_letters = "".join(c for c in head_ref if "A" <= c <= "Z")
        found, duplicates = {}, set()
        for row in rows[1:]:
            by_col = cells(row)
            key = cell_value(by_col.get(key_col), strings)
            if not key:
                continue
            if key in found:
                duplicates.add(key)
            found[key] = (row, by_col, cell_value(by_col.get(value_col), strings))
        owned_ranges = calculated_ranges(xml)
        owned_ranges.extend(rectangle(area.getAttribute("ref")) for area in xml.getElementsByTagNameNS(MAIN, "mergeCell"))
        blocked_rows = [(top, bottom) for top, left, bottom, right in owned_ranges if left <= value_col <= right]
        def writable(row):
            index = int(row.getAttribute("r"))
            return not any(first <= index <= last for first, last in blocked_rows)
        if request["action"] == "gaps":
            if duplicates:
                raise ValueError("Business keys repeat in this sheet")
            keys = [k for k,(r,_,v) in found.items() if v == "" and writable(r)]
            if len(keys) > 500 or any(len(k) > 256 for k in keys):
                raise ValueError("Maximum 500 missing records and 256 characters per key")
            return {"keys": keys}
        review = []
        changes = 0
        for answer in request["answers"]:
            key, value = answer["key"], answer["value"]
            row, by_col, current = found.get(key, (None, {}, None))
            if row is None or key in duplicates or not writable(row):
                status = "conflict"
            elif current == value:
                status = "duplicate"
            elif current == "":
                status = "ready"
            else:
                status = "conflict"
            review.append({"key": key, "current": current, "status": status})
            if output and status != "ready":
                raise ValueError("Workbook changed. Review current rows again.")
            if not output:
                continue
            if xml.getElementsByTagNameNS(MAIN, "sheetProtection"):
                raise ValueError("Worksheet is protected")
            if not isinstance(value, str) or not value.strip() or len(value) > 2048 or any(ord(c) < 32 and c not in "\t\n\r" for c in value):
                raise ValueError("Invalid answer text")
            cell = by_col.get(value_col)
            if cell is None:
                cell = element("c")
                cell.setAttribute("r", col_letters + row.getAttribute("r"))
                after = next((c for col,c in sorted(by_col.items()) if col > value_col), None)
                row.insertBefore(cell, after)
            for old in list(cell.childNodes):
                cell.removeChild(old)
            cell.setAttribute("t", "inlineStr")
            inline = element("is")
            run = element("t")
            run.setAttribute("xml:space", "preserve")
            run.appendChild(xml.createTextNode(value))
            inline.appendChild(run)
            cell.appendChild(inline)
            changes += 1
        if output:
            if not changes:
                raise ValueError("Choose answers to export")
            request_calculation(wb)
            clear_formula_caches(xml)
            sheet_paths = {p.lstrip("/") if p.startswith("/") else posixpath.normpath(posixpath.join("xl",p)) for p in sheets.values()}
            with zipfile.ZipFile(output, "w") as result:
                for entry in entries:
                    if entry.filename == "xl/workbook.xml":
                        data = wb.toxml(encoding="utf-8")
                    elif entry.filename == part:
                        data = xml.toxml(encoding="utf-8")
                    elif entry.filename in sheet_paths:
                        other = read_xml(book, entry.filename)
                        data = other.toxml(encoding="utf-8") if clear_formula_caches(other) else book.read(entry)
                    else:
                        data = book.read(entry)
                    result.writestr(entry, data)
        return {"review": review, "changed": changes, "workbookHash": workbook_hash}


if __name__ == "__main__":
    try:
        args = json.load(sys.stdin)
        print(json.dumps(process(args["source"], args, args.get("output"))))
    except Exception as error:
        sys.exit(str(error) or type(error).__name__)
