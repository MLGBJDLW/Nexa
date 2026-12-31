#!/usr/bin/env python3
"""Loss-minimizing typed XLSX edits using direct worksheet OOXML patches."""

from __future__ import annotations

import argparse
from collections.abc import Iterator
from copy import copy, deepcopy
from io import BytesIO
import json
import math
import os
import posixpath
import re
import shutil
import sys
import tempfile
import zipfile
from pathlib import Path
from typing import Any
from xml.etree import ElementTree as ET
from xml.sax.saxutils import quoteattr


MAIN_NS = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
REL_NS = "http://schemas.openxmlformats.org/package/2006/relationships"
DOC_REL_NS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
XML_NS = "http://www.w3.org/XML/1998/namespace"
CT_NS = "http://schemas.openxmlformats.org/package/2006/content-types"
CHART_NS = "http://schemas.openxmlformats.org/drawingml/2006/chart"
DRAWING_NS = "http://schemas.openxmlformats.org/drawingml/2006/main"
TABLE_REL = f"{DOC_REL_NS}/table"
TABLE_CONTENT_TYPE = "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"
CELL_RE = re.compile(r"^\$?([A-Z]{1,3})\$?([1-9][0-9]*)$")
RANGE_RE = re.compile(r"^(\$?[A-Z]{1,3}\$?[1-9][0-9]*)(?::(\$?[A-Z]{1,3}\$?[1-9][0-9]*))?$")
SHEET_OPERATIONS = {
    "set_value", "set_formula", "set_range", "clear_range", "set_style",
    "set_data_validation", "create_table", "set_number_format",
}
SUPPORTED_OPERATIONS = SHEET_OPERATIONS | {
    "rename_sheet", "set_defined_name", "set_chart_title", "set_chart_data",
}


class XlsxEditError(ValueError):
    pass


def _local(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def _q(local: str) -> str:
    return f"{{{MAIN_NS}}}{local}"


def _column_index(letters: str) -> int:
    value = 0
    for letter in letters:
        value = value * 26 + ord(letter) - 64
    return value


def _column_letters(index: int) -> str:
    letters = ""
    while index:
        index, remainder = divmod(index - 1, 26)
        letters = chr(65 + remainder) + letters
    return letters


def _coordinate(value: str) -> tuple[int, int, str]:
    normalized = value.upper()
    match = CELL_RE.fullmatch(normalized)
    if not match or len(match.group(2)) > 7:
        raise XlsxEditError(f"invalid cell coordinate: {value}")
    column = _column_index(match.group(1))
    row = int(match.group(2))
    if row > 1_048_576 or column > 16_384:
        raise XlsxEditError(f"cell is outside Excel limits: {value}")
    return row, column, f"{match.group(1)}{row}"


def _range_bounds(value: str) -> tuple[int, int, int, int]:
    match = RANGE_RE.fullmatch(value.strip().upper())
    if not match:
        raise XlsxEditError(f"invalid range: {value}")
    top, left, _ = _coordinate(match.group(1))
    bottom, right, _ = _coordinate(match.group(2) or match.group(1))
    if bottom < top or right < left:
        raise XlsxEditError(f"range must be top-left to bottom-right: {value}")
    return top, left, bottom, right


def _range_cells(value: str) -> list[str]:
    top, left, bottom, right = _range_bounds(value)
    # A dense write creates one XML node and one receipt per cell. Allow
    # a full Excel column. Sparse clears and validations use bounds only.
    if (bottom - top + 1) * (right - left + 1) > 1_048_576:
        raise XlsxEditError("Dense edits larger than 1,048,576 cells must be split into ranges.")
    return [
        f"{_column_letters(column)}{row}"
        for row in range(top, bottom + 1)
        for column in range(left, right + 1)
    ]


def _range_shape(value: str) -> tuple[int, int]:
    top, left, bottom, right = _range_bounds(value)
    return bottom - top + 1, right - left + 1


def _check_write_scope(root: ET.Element, target: str, *, clearing: bool = False) -> None:
    top, left, bottom, right = _range_bounds(target)
    for item in root.iter():
        merged = item.tag == _q("mergeCell")
        if not merged and not (item.tag == _q("f") and item.get("t") in {"shared", "array", "dataTable"}):
            continue
        ref = item.get("ref")
        if not ref:
            continue
        r1, c1, r2, c2 = _range_bounds(ref)
        if bottom < r1 or right < c1 or top > r2 or left > c2:
            continue
        if merged:
            if clearing or (top, left, bottom, right) == (r1, c1, r1, c1):
                continue
            raise XlsxEditError(f"edit only the top-left cell of merged range {ref}")
        if not (top <= r1 and left <= c1 and bottom >= r2 and right >= c2):
            raise XlsxEditError(f"partial edit would break a shared or array formula at {ref}")


def _workbook_sheet_parts(archive: zipfile.ZipFile) -> dict[str, str]:
    workbook = ET.fromstring(archive.read("xl/workbook.xml"))
    relationships = ET.fromstring(archive.read("xl/_rels/workbook.xml.rels"))
    relationship_map: dict[str, str] = {}
    for relationship in relationships:
        if _local(relationship.tag) != "Relationship":
            continue
        relationship_id = relationship.attrib.get("Id", "")
        target = relationship.attrib.get("Target", "")
        if relationship.attrib.get("TargetMode") == "External" or not relationship_id or not target:
            continue
        relationship_map[relationship_id] = posixpath.normpath(
            target.lstrip("/") if target.startswith("/") else f"xl/{target}"
        )
    sheets: dict[str, str] = {}
    for sheet in workbook.iter():
        if _local(sheet.tag) != "sheet":
            continue
        name = sheet.attrib.get("name", "")
        relationship_id = sheet.attrib.get(f"{{{DOC_REL_NS}}}id", "")
        part = relationship_map.get(relationship_id)
        if not name or not part:
            raise XlsxEditError(f"worksheet relationship is unresolved: {name or relationship_id}")
        key = name.casefold()
        if key in sheets:
            raise XlsxEditError(f"duplicate case-insensitive worksheet name: {name}")
        sheets[key] = part
    return sheets


def _validate_sheet_name(name: str) -> None:
    if not name or len(name) > 31 or any(character in name for character in "[]:*?/\\"):
        raise XlsxEditError("worksheet name must be 1-31 characters without []:*?/\\")
    if name.startswith("'") or name.endswith("'"):
        raise XlsxEditError("worksheet name cannot start or end with an apostrophe")


def _formula_sheet_name(name: str) -> str:
    if (re.fullmatch(r"[A-Za-z_][A-Za-z0-9_.]*", name)
            and not CELL_RE.fullmatch(name.upper())
            and not re.fullmatch(r"(?i)R\d+C\d+|TRUE|FALSE", name)):
        return name
    return "'" + name.replace("'", "''") + "'"


# A worksheet reference is a token, not a substring of a formula literal,
# structured table column, or external workbook path.
_SHEET_TOKEN = re.compile(
    r'"(?:""|[^"])*"|\[[^\]]*\]|'
    r"(?<![\w.\]'])('(?:''|[^'])*'|[\w.]+(?::[\w.]+)?)!"
)


def _replace_sheet_reference(text: str, old: str, new: str) -> str:
    def rewrite(match: re.Match[str]) -> str:
        token = match.group(1)
        if not token:
            return match.group(0)
        if token.startswith("'"):
            token = token[1:-1].replace("''", "'")
        if "[" in token or "]" in token:
            return match.group(0)
        names = token.split(":")
        if not any(name.casefold() == old.casefold() for name in names):
            return match.group(0)
        name = ":".join(new if item.casefold() == old.casefold() else item for item in names)
        return _formula_sheet_name(name) + "!"
    return _SHEET_TOKEN.sub(rewrite, text)


def _sheet_reference_updates(
    root: ET.Element, old: str, new: str,
) -> Iterator[tuple[ET.Element, str]]:
    """Share token and surface matching across inventory, editing and verification."""
    tags = {"f", "formula", "formula1", "formula2", "calculatedColumnFormula", "totalsRowFormula"}
    for formula in root.iter():
        if _local(formula.tag) in tags and formula.text:
            updated = _replace_sheet_reference(formula.text, old, new)
            if updated != formula.text:
                yield formula, updated


def _sheet_relationships_name(sheet_part: str) -> str:
    directory, filename = posixpath.split(sheet_part)
    return f"{directory}/_rels/{filename}.rels"


def _insert_worksheet_child(root: ET.Element, child: ET.Element, before_names: set[str]) -> None:
    for existing in list(root):
        if _local(existing.tag) in before_names:
            root.insert(list(root).index(existing), child)
            return
    root.append(child)


def _next_relationship_id(root: ET.Element) -> str:
    used = {child.attrib.get("Id", "") for child in root}
    index = 1
    while f"rId{index}" in used:
        index += 1
    return f"rId{index}"


def _cell_text(root: ET.Element, coordinate: str, shared_strings: list[str]) -> str:
    normalized = coordinate.replace("$", "").upper()
    cell = next(
        (item for item in root.iter() if _local(item.tag) == "c" and item.attrib.get("r", "").upper() == normalized),
        None,
    )
    if cell is None:
        return ""
    if cell.attrib.get("t") == "inlineStr":
        return "".join(item.text or "" for item in cell.iter() if _local(item.tag) == "t")
    value = next((item.text or "" for item in cell if _local(item.tag) == "v"), "")
    if cell.attrib.get("t") == "s" and value.isdigit() and int(value) < len(shared_strings):
        return shared_strings[int(value)]
    return value


def _cell_xfs_count(archive: zipfile.ZipFile) -> int:
    try:
        root = ET.fromstring(archive.read("xl/styles.xml"))
    except KeyError:
        return 1
    for child in root:
        if _local(child.tag) == "cellXfs":
            return int(child.attrib.get("count", len(list(child))) or len(list(child)))
    return 1


def _find_or_insert(
    parent: ET.Element, kind: str, index: int, ref: str
) -> ET.Element:
    """Worksheet rows/cells are ordered by numeric coordinate, before extLst."""
    lo, hi = 0, len(parent)
    while lo < hi:
        mid = (lo + hi) // 2
        child = parent[mid]
        if child.tag != _q(kind):
            hi = mid
            continue
        name = child.get("r", "")
        if not name:
            raise XlsxEditError(f"cannot safely patch implicit {kind} coordinates")
        current = int(name) if kind == "row" else _coordinate(name)[1]
        if current < index:
            lo = mid + 1
        elif current > index:
            hi = mid
        else:
            if kind == "c" and _coordinate(name)[2] != ref:
                raise XlsxEditError("cell reference does not match its worksheet row")
            return child
    element = ET.Element(_q(kind), {"r": ref})
    parent.insert(lo, element)
    return element


def _find_or_create_cell(root: ET.Element, coordinate: str) -> ET.Element:
    row_number, column_number, normalized = _coordinate(coordinate)
    data = root.find(_q("sheetData"))
    if data is None:
        raise XlsxEditError("worksheet has no sheetData element")
    row = _find_or_insert(data, "row", row_number, str(row_number))
    return _find_or_insert(row, "c", column_number, normalized)


def _remove_value_children(cell: ET.Element) -> None:
    for child in list(cell):
        if child.tag in {_q("f"), _q("v"), _q("is")}:
            cell.remove(child)
    cell.attrib.pop("t", None)


def _scalar(value: Any) -> None:
    if value is None or type(value) is bool:
        return
    if type(value) in {float, int}:
        try:
            if math.isfinite(float(value)):
                return
        except OverflowError:
            pass
        raise XlsxEditError("cell numbers must be finite")
    if not isinstance(value, str):
        raise XlsxEditError("cell values must be JSON scalars")
    if len(value) > 32_767 or re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ud800-\udfff\ufffe\uffff]", value):
        raise XlsxEditError("cell text exceeds Excel limits or contains invalid XML characters")


def _write_literal(cell: ET.Element, value: Any) -> None:
    _scalar(value)
    _remove_value_children(cell)
    if value is None:
        return
    if isinstance(value, str):
        cell.set("t", "inlineStr")
        inline = ET.Element(_q("is"))
        cell.insert(0, inline)
        node = ET.SubElement(inline, _q("t"))
        if value[:1].isspace() or value[-1:].isspace():
            node.set(f"{{{XML_NS}}}space", "preserve")
        node.text = value
    else:
        node = ET.Element(_q("v"))
        cell.insert(0, node)
        if type(value) is bool:
            cell.set("t", "b")
            node.text = "1" if value else "0"
        else:
            node.text = str(value)


def _write_formula(cell: ET.Element, formula: Any, cached_value: Any = None) -> None:
    if not isinstance(formula, str):
        raise XlsxEditError("formula must be text")
    text = formula.strip().removeprefix("=").strip()
    _scalar(text)
    if not text or text.startswith("=") or len(text) > 8192:
        raise XlsxEditError("formula must contain one Excel expression of at most 8192 characters")
    _scalar(cached_value)
    _remove_value_children(cell)
    expression = ET.Element(_q("f"))
    expression.text = text
    cell.insert(0, expression)
    if cached_value is not None:
        node = ET.Element(_q("v"))
        cell.insert(1, node)
        if type(cached_value) is bool:
            cell.set("t", "b")
            node.text = "1" if cached_value else "0"
        else:
            if isinstance(cached_value, str):
                cell.set("t", "str")
            node.text = str(cached_value)


def _update_dimension(root: ET.Element) -> None:
    dimension = root.find(_q("dimension"))
    if dimension is None:
        return
    # Retain worksheet extents implied by merged cells. Avoid allocating
    # parallel coordinate lists for the entire worksheet.
    top, left, bottom, right = 1_048_576, 16_384, 0, 0
    for item in root.iter():
        if item.tag == _q("c") and item.get("r"):
            r1, c1, _ = _coordinate(item.attrib["r"])
            r2, c2 = r1, c1
        elif item.tag == _q("mergeCell") and item.get("ref"):
            r1, c1, r2, c2 = _range_bounds(item.attrib["ref"])
        else:
            continue
        top, left = min(top, r1), min(left, c1)
        bottom, right = max(bottom, r2), max(right, c2)
    start = f"{_column_letters(left)}{top}"
    end = f"{_column_letters(right)}{bottom}"
    dimension.set("ref", "A1" if not bottom else start if start == end else f"{start}:{end}")


def _plan_operations(
    operations: list[dict[str, Any]],
    sheet_parts: dict[str, str],
) -> dict[str, list[dict[str, Any]]]:
    planned: dict[str, list[dict[str, Any]]] = {}
    for index, operation in enumerate(operations):
        name = str(operation.get("op", "")).lower()
        if name not in SUPPORTED_OPERATIONS:
            raise XlsxEditError(f"unsupported XLSX operation at index {index}: {name or '<missing>'}")
        if name not in SHEET_OPERATIONS:
            continue
        sheet_name = str(operation.get("sheet", ""))
        part = sheet_parts.get(sheet_name.casefold())
        if not part:
            raise XlsxEditError(f"worksheet not found: {sheet_name}")
        planned.setdefault(part, []).append(operation)
    return planned


def _rename_sheet(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    sheet_parts: dict[str, str],
    operation: dict[str, Any],
) -> list[str]:
    old = str(operation.get("sheet", ""))
    new = str(operation.get("newName", ""))
    _validate_sheet_name(new)
    if old.casefold() not in sheet_parts:
        raise XlsxEditError(f"worksheet not found: {old}")
    if new.casefold() in sheet_parts and new.casefold() != old.casefold():
        raise XlsxEditError(f"worksheet name already exists: {new}")
    workbook = ET.fromstring(replacements.get("xl/workbook.xml", archive.read("xl/workbook.xml")))
    matched = False
    for sheet in workbook.iter():
        if _local(sheet.tag) == "sheet" and sheet.attrib.get("name", "").casefold() == old.casefold():
            sheet.set("name", new)
            matched = True
            break
    if not matched:
        raise XlsxEditError(f"worksheet not found: {old}")
    for element in workbook.iter():
        if _local(element.tag) == "definedName" and element.text:
            element.text = _replace_sheet_reference(element.text, old, new)
    replacements["xl/workbook.xml"] = ET.tostring(workbook, encoding="utf-8", xml_declaration=True)
    changed = ["xl/workbook.xml"]
    for part in archive.namelist():
        if (
            not part.startswith("xl/")
            or not part.endswith(".xml")
            or part == "xl/workbook.xml"
        ):
            continue
        root = ET.fromstring(replacements[part] if part in replacements else archive.read(part))
        touched = False
        for formula, updated in _sheet_reference_updates(root, old, new):
            formula.text = updated
            touched = True
        if touched:
            replacements[part] = ET.tostring(root, encoding="utf-8", xml_declaration=True)
            changed.append(part)
    target_part = sheet_parts.pop(old.casefold())
    sheet_parts[new.casefold()] = target_part
    return changed


def _set_defined_name(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    operation: dict[str, Any],
) -> str:
    name = str(operation.get("name", ""))
    formula = str(operation.get("formula", ""))
    if re.fullmatch(r"[A-Za-z_\\][A-Za-z0-9_.]*", name) is None or CELL_RE.fullmatch(name.upper()):
        raise XlsxEditError("defined name is not a valid Excel identifier")
    if not formula or re.search(r"(?i)(https?://|file:|\\\\|\[[^\]]+\])", formula):
        raise XlsxEditError("defined name formula must be local and network-closed")
    workbook = ET.fromstring(replacements.get("xl/workbook.xml", archive.read("xl/workbook.xml")))
    sheets = [item for item in workbook.iter() if _local(item.tag) == "sheet"]
    scope = operation.get("scopeSheet")
    local_sheet_id = None
    if scope is not None:
        local_sheet_id = next(
            (index for index, item in enumerate(sheets) if item.attrib.get("name", "").casefold() == str(scope).casefold()),
            None,
        )
        if local_sheet_id is None:
            raise XlsxEditError(f"defined-name scope worksheet not found: {scope}")
    container = next((item for item in workbook if _local(item.tag) == "definedNames"), None)
    if container is None:
        container = ET.Element(_q("definedNames"))
        calc = next((item for item in workbook if _local(item.tag) == "calcPr"), None)
        workbook.insert(list(workbook).index(calc) if calc is not None else len(workbook), container)
    for existing in list(container):
        existing_scope = existing.attrib.get("localSheetId")
        expected_scope = str(local_sheet_id) if local_sheet_id is not None else None
        if existing.attrib.get("name", "").casefold() == name.casefold() and existing_scope == expected_scope:
            container.remove(existing)
    attributes = {"name": name}
    if local_sheet_id is not None:
        attributes["localSheetId"] = str(local_sheet_id)
    ET.SubElement(container, _q("definedName"), attributes).text = formula.lstrip("=")
    replacements["xl/workbook.xml"] = ET.tostring(workbook, encoding="utf-8", xml_declaration=True)
    return "xl/workbook.xml"


def _set_data_validation(
    root: ET.Element,
    operation: dict[str, Any],
) -> None:
    range_ref = str(operation.get("range", ""))
    _range_bounds(range_ref)
    validation_type = str(operation.get("validationType", ""))
    if validation_type not in {"whole", "decimal", "list", "date", "time", "textLength", "custom"}:
        raise XlsxEditError("unsupported data validation type")
    container = next((item for item in root if _local(item.tag) == "dataValidations"), None)
    if container is None:
        container = ET.Element(_q("dataValidations"))
        _insert_worksheet_child(
            root,
            container,
            {"hyperlinks", "printOptions", "pageMargins", "pageSetup", "headerFooter", "drawing", "tableParts"},
        )
    attributes = {"type": validation_type, "sqref": range_ref.replace("$", "").upper()}
    for source, target in (
        ("operator", "operator"), ("allowBlank", "allowBlank"),
        ("showErrorMessage", "showErrorMessage"), ("errorTitle", "errorTitle"), ("error", "error"),
    ):
        if source in operation:
            value = operation[source]
            attributes[target] = ("1" if value else "0") if type(value) is bool else str(value)
    validation = ET.SubElement(container, _q("dataValidation"), attributes)
    if operation.get("formula1") is not None:
        ET.SubElement(validation, _q("formula1")).text = str(operation["formula1"]).lstrip("=")
    if operation.get("formula2") is not None:
        ET.SubElement(validation, _q("formula2")).text = str(operation["formula2"]).lstrip("=")
    container.set("count", str(len(list(container))))


def _set_chart_title(data: bytes, title: str) -> bytes:
    root = ET.fromstring(data)
    chart = next((item for item in root.iter() if _local(item.tag) == "chart"), None)
    if chart is None:
        raise XlsxEditError("chart part has no chart element")
    for item in list(chart):
        if _local(item.tag) == "title":
            chart.remove(item)
    title_node = ET.Element(f"{{{CHART_NS}}}title")
    tx = ET.SubElement(title_node, f"{{{CHART_NS}}}tx")
    rich = ET.SubElement(tx, f"{{{CHART_NS}}}rich")
    ET.SubElement(rich, f"{{{DRAWING_NS}}}bodyPr")
    ET.SubElement(rich, f"{{{DRAWING_NS}}}lstStyle")
    paragraph = ET.SubElement(rich, f"{{{DRAWING_NS}}}p")
    run = ET.SubElement(paragraph, f"{{{DRAWING_NS}}}r")
    ET.SubElement(run, f"{{{DRAWING_NS}}}t").text = title
    insert_at = next(
        (index for index, item in enumerate(list(chart)) if _local(item.tag) in {"plotArea", "legend", "plotVisOnly"}),
        len(list(chart)),
    )
    chart.insert(insert_at, title_node)
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)


def _chart_series(root: ET.Element, series_index: int) -> ET.Element:
    series = [item for item in root.iter() if _local(item.tag) == "ser"]
    if series_index < 1 or series_index > len(series):
        raise XlsxEditError(
            f"seriesIndex {series_index} is outside chart series range 1..{len(series)}"
        )
    return series[series_index - 1]


def _series_container(series: ET.Element, names: set[str]) -> ET.Element:
    container = next(
        (item for item in list(series) if _local(item.tag) in names),
        None,
    )
    if container is None:
        raise XlsxEditError(
            "chart series is missing " + "/".join(sorted(names)) + " data"
        )
    return container


def _reference_formula(container: ET.Element) -> str:
    reference = next(
        (
            item
            for item in list(container)
            if _local(item.tag) in {"strRef", "numRef"}
        ),
        None,
    )
    if reference is None:
        raise XlsxEditError("chart data uses inline or unsupported references")
    formula = next(
        (item.text or "" for item in reference if _local(item.tag) == "f"),
        "",
    ).strip()
    if not formula:
        raise XlsxEditError("chart reference formula is missing")
    return formula


def _parse_chart_range(
    formula: str,
    sheet_parts: dict[str, str],
) -> dict[str, Any]:
    normalized = formula.strip().lstrip("=")
    if "[" in normalized or "]" in normalized:
        raise XlsxEditError("chart data references must stay inside the current workbook")
    match = re.fullmatch(
        r"(?:'(?P<quoted>(?:[^']|'')+)'|(?P<plain>[^!]+))!"
        r"(?P<range>\$?[A-Z]{1,3}\$?[1-9][0-9]*(?::\$?[A-Z]{1,3}\$?[1-9][0-9]*)?)",
        normalized,
    )
    if match is None:
        raise XlsxEditError(f"chart data reference must be a local cell range: {formula}")
    sheet_name = (match.group("quoted") or match.group("plain") or "").replace("''", "'")
    part = sheet_parts.get(sheet_name.casefold())
    if part is None or not part.startswith("xl/worksheets/"):
        raise XlsxEditError(f"chart data worksheet not found or unsupported: {sheet_name}")
    cells = _range_cells(match.group("range"))
    return {
        "formula": normalized,
        "sheet": sheet_name,
        "part": part,
        "cells": cells,
    }


def _chart_data_targets(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    sheet_parts: dict[str, str],
    operation: dict[str, Any],
) -> dict[str, dict[str, Any]]:
    chart_part = str(operation.get("chartPart", ""))
    if (
        re.fullmatch(r"xl/charts/chart[0-9]+\.xml", chart_part) is None
        or chart_part not in archive.namelist()
    ):
        raise XlsxEditError("chartPart must identify an existing xl/charts/chartN.xml part")
    root = ET.fromstring(replacements.get(chart_part, archive.read(chart_part)))
    series = _chart_series(root, int(operation.get("seriesIndex", 0)))
    categories = _series_container(series, {"cat", "xVal"})
    values = _series_container(series, {"val", "yVal"})
    targets = {
        "categories": _parse_chart_range(
            str(operation.get("categoryRange") or _reference_formula(categories)),
            sheet_parts,
        ),
        "values": _parse_chart_range(
            str(operation.get("valueRange") or _reference_formula(values)),
            sheet_parts,
        ),
    }
    if operation.get("seriesName") is not None:
        title = next(
            (item for item in list(series) if _local(item.tag) == "tx"),
            None,
        )
        if title is not None:
            try:
                title_target = _parse_chart_range(_reference_formula(title), sheet_parts)
            except XlsxEditError as error:
                if "inline or unsupported" not in str(error):
                    raise
            else:
                if len(title_target["cells"]) != 1:
                    raise XlsxEditError("chart series title reference must contain one cell")
                targets["seriesName"] = title_target
    occupied: dict[tuple[str, str], str] = {}
    for role, target in targets.items():
        for cell in target["cells"]:
            key = (str(target["part"]), cell)
            if key in occupied:
                raise XlsxEditError(
                    f"chart data target ranges overlap at {target['sheet']}!{cell} "
                    f"({occupied[key]} and {role})"
                )
            occupied[key] = role
    return targets


def _cache_text(value: Any, *, numeric: bool) -> str:
    if numeric:
        if type(value) not in {int, float} or not math.isfinite(float(value)):
            raise XlsxEditError("chart values must be finite JSON numbers")
        return str(value)
    if isinstance(value, (dict, list)) or (
        isinstance(value, float) and not math.isfinite(value)
    ):
        raise XlsxEditError("chart categories must be finite scalar JSON values")
    if value is None:
        return ""
    if isinstance(value, bool):
        return "TRUE" if value else "FALSE"
    return str(value)


def _replace_chart_reference(
    container: ET.Element,
    formula: str,
    values: list[Any],
    *,
    numeric: bool,
) -> None:
    format_code = "General"
    for reference in list(container):
        if _local(reference.tag) not in {"strRef", "numRef"}:
            continue
        existing_cache = next(
            (
                item
                for item in reference
                if _local(item.tag) in {"strCache", "numCache"}
            ),
            None,
        )
        if existing_cache is not None:
            existing_format = next(
                (item.text or "" for item in existing_cache if _local(item.tag) == "formatCode"),
                "",
            )
            if existing_format:
                format_code = existing_format
        container.remove(reference)
    reference = ET.Element(f"{{{CHART_NS}}}{'numRef' if numeric else 'strRef'}")
    ET.SubElement(reference, f"{{{CHART_NS}}}f").text = formula.lstrip("=")
    cache = ET.SubElement(reference, f"{{{CHART_NS}}}{'numCache' if numeric else 'strCache'}")
    if numeric:
        ET.SubElement(cache, f"{{{CHART_NS}}}formatCode").text = format_code
    ET.SubElement(cache, f"{{{CHART_NS}}}ptCount", {"val": str(len(values))})
    for index, value in enumerate(values):
        point = ET.SubElement(cache, f"{{{CHART_NS}}}pt", {"idx": str(index)})
        ET.SubElement(point, f"{{{CHART_NS}}}v").text = _cache_text(
            value, numeric=numeric
        )
    container.insert(0, reference)


def _write_chart_source_values(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    target: dict[str, Any],
    values: list[Any],
) -> list[str]:
    cells = list(target["cells"])
    if len(cells) != len(values):
        raise XlsxEditError(
            f"chart {target['sheet']} range has {len(cells)} cells but received {len(values)} values"
        )
    part = str(target["part"])
    root = ET.fromstring(replacements.get(part, archive.read(part)))
    _check_write_scope(root, f"{cells[0]}:{cells[-1]}")
    for cell, value in zip(cells, values, strict=True):
        _write_literal(_find_or_create_cell(root, cell), value)
    _update_dimension(root)
    replacements[part] = ET.tostring(root, encoding="utf-8", xml_declaration=True)
    return [f"{target['sheet']}!{cell}" for cell in cells]


def _set_chart_data(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    sheet_parts: dict[str, str],
    operation: dict[str, Any],
) -> list[str]:
    categories = operation.get("categories")
    values = operation.get("values")
    if not isinstance(categories, list) or not categories:
        raise XlsxEditError("set_chart_data categories must be a non-empty array")
    if not isinstance(values, list) or not values:
        raise XlsxEditError("set_chart_data values must be a non-empty array")
    if len(categories) != len(values):
        raise XlsxEditError("set_chart_data categories and values must have the same length")
    for value in values:
        _cache_text(value, numeric=True)
    for category in categories:
        _cache_text(category, numeric=False)

    chart_part = str(operation["chartPart"])
    root = ET.fromstring(replacements.get(chart_part, archive.read(chart_part)))
    series = _chart_series(root, int(operation["seriesIndex"]))
    targets = _chart_data_targets(
        archive, replacements, sheet_parts, operation
    )
    changed = _write_chart_source_values(
        archive, replacements, targets["categories"], categories
    )
    changed.extend(
        _write_chart_source_values(archive, replacements, targets["values"], values)
    )
    _replace_chart_reference(
        _series_container(series, {"cat", "xVal"}),
        str(targets["categories"]["formula"]),
        categories,
        numeric=all(type(item) in {int, float} for item in categories),
    )
    _replace_chart_reference(
        _series_container(series, {"val", "yVal"}),
        str(targets["values"]["formula"]),
        values,
        numeric=True,
    )
    if operation.get("seriesName") is not None:
        series_name = str(operation["seriesName"])
        title = next(
            (item for item in list(series) if _local(item.tag) == "tx"),
            None,
        )
        if title is None:
            title = ET.Element(f"{{{CHART_NS}}}tx")
            insert_at = next(
                (
                    index
                    for index, child in enumerate(list(series))
                    if _local(child.tag) not in {"idx", "order"}
                ),
                len(list(series)),
            )
            series.insert(insert_at, title)
        if "seriesName" in targets:
            changed.extend(
                _write_chart_source_values(
                    archive, replacements, targets["seriesName"], [series_name]
                )
            )
            _replace_chart_reference(
                title,
                str(targets["seriesName"]["formula"]),
                [series_name],
                numeric=False,
            )
        else:
            for child in list(title):
                title.remove(child)
            ET.SubElement(title, f"{{{CHART_NS}}}v").text = series_name
    replacements[chart_part] = ET.tostring(
        root, encoding="utf-8", xml_declaration=True
    )
    changed.append(chart_part)
    return changed


def _create_table(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    sheet_part: str,
    root: ET.Element,
    operation: dict[str, Any],
) -> str:
    name = str(operation.get("name", ""))
    if re.fullmatch(r"[A-Za-z_\\][A-Za-z0-9_.]*", name) is None or CELL_RE.fullmatch(name.upper()):
        raise XlsxEditError("table name is not a valid Excel identifier")
    start_row, start_column, end_row, end_column = _range_bounds(str(operation.get("range", "")))
    if start_row == end_row:
        raise XlsxEditError("table range requires a header row and at least one data row")
    width = end_column - start_column + 1
    shared_strings: list[str] = []
    if "xl/sharedStrings.xml" in archive.namelist():
        shared_root = ET.fromstring(archive.read("xl/sharedStrings.xml"))
        shared_strings = [
            "".join(item.text or "" for item in value.iter() if _local(item.tag) == "t")
            for value in shared_root
            if _local(value.tag) == "si"
        ]
    columns = operation.get("columns")
    if columns is None:
        columns = [
            _cell_text(root, f"{_column_letters(column)}{start_row}", shared_strings)
            for column in range(start_column, end_column + 1)
        ]
    if not isinstance(columns, list) or len(columns) != width or not all(str(item) for item in columns):
        raise XlsxEditError(f"table columns must contain {width} non-empty names")
    if len({str(item).casefold() for item in columns}) != len(columns):
        raise XlsxEditError("table column names must be case-insensitively unique")

    existing_table_parts = sorted(
        name for name in archive.namelist() if re.fullmatch(r"xl/tables/table[0-9]+\.xml", name)
    )
    table_ids = []
    table_names = set()
    for part in existing_table_parts + sorted(name for name in additions if name.startswith("xl/tables/")):
        table = ET.fromstring(additions.get(part, archive.read(part) if part in archive.namelist() else b""))
        table_ids.append(int(table.attrib.get("id", "0") or 0))
        table_names.update({table.attrib.get("name", "").casefold(), table.attrib.get("displayName", "").casefold()})
    if name.casefold() in table_names:
        raise XlsxEditError(f"table name already exists: {name}")
    table_id = max(table_ids, default=0) + 1
    part_index = 1
    while f"xl/tables/table{part_index}.xml" in set(archive.namelist()) | set(additions):
        part_index += 1
    table_part = f"xl/tables/table{part_index}.xml"
    range_ref = str(operation["range"]).replace("$", "").upper()
    table = ET.Element(_q("table"), {
        "id": str(table_id), "name": name, "displayName": name,
        "ref": range_ref, "headerRowCount": "1",
    })
    ET.SubElement(table, _q("autoFilter"), {"ref": range_ref})
    table_columns = ET.SubElement(table, _q("tableColumns"), {"count": str(width)})
    for index, column in enumerate(columns, start=1):
        ET.SubElement(table_columns, _q("tableColumn"), {"id": str(index), "name": str(column)})
    ET.SubElement(table, _q("tableStyleInfo"), {
        "name": str(operation.get("styleName", "TableStyleMedium2")),
        "showFirstColumn": "0", "showLastColumn": "0",
        "showRowStripes": "1", "showColumnStripes": "0",
    })
    additions[table_part] = ET.tostring(table, encoding="utf-8", xml_declaration=True)

    rels_name = _sheet_relationships_name(sheet_part)
    if rels_name in replacements:
        rels = ET.fromstring(replacements[rels_name])
    elif rels_name in additions:
        rels = ET.fromstring(additions[rels_name])
    elif rels_name in archive.namelist():
        rels = ET.fromstring(replacements.get(rels_name, archive.read(rels_name)))
    else:
        rels = ET.Element(f"{{{REL_NS}}}Relationships")
    relationship_id = _next_relationship_id(rels)
    ET.SubElement(rels, f"{{{REL_NS}}}Relationship", {
        "Id": relationship_id, "Type": TABLE_REL,
        "Target": f"../tables/{posixpath.basename(table_part)}",
    })
    target_store = replacements if rels_name in archive.namelist() else additions
    target_store[rels_name] = ET.tostring(rels, encoding="utf-8", xml_declaration=True)

    table_parts = next((item for item in root if _local(item.tag) == "tableParts"), None)
    if table_parts is None:
        table_parts = ET.Element(_q("tableParts"))
        root.append(table_parts)
    ET.SubElement(table_parts, _q("tablePart"), {f"{{{DOC_REL_NS}}}id": relationship_id})
    table_parts.set("count", str(len(list(table_parts))))

    content_types = ET.fromstring(
        replacements.get("[Content_Types].xml", archive.read("[Content_Types].xml"))
    )
    ET.SubElement(content_types, f"{{{CT_NS}}}Override", {
        "PartName": f"/{table_part}", "ContentType": TABLE_CONTENT_TYPE,
    })
    replacements["[Content_Types].xml"] = ET.tostring(
        content_types, encoding="utf-8", xml_declaration=True
    )
    return table_part


def _apply_number_format(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    operation: dict[str, Any],
    root: ET.Element,
    changed: list[str],
) -> int:
    code = operation.get("formatCode")
    if not isinstance(code, str) or not code or len(code) > 255:
        raise XlsxEditError("formatCode must be 1-255 characters")
    _scalar(code)
    part = "xl/styles.xml"
    if part not in archive.namelist():
        raise XlsxEditError("set_number_format requires xl/styles.xml")
    styles = ET.fromstring(replacements[part] if part in replacements else archive.read(part))
    formats = styles.find(_q("numFmts"))
    if formats is None:
        formats = ET.Element(_q("numFmts"))
        styles.insert(0, formats)
    ids = {item.get("formatCode"): int(item.attrib["numFmtId"]) for item in formats.findall(_q("numFmt"))}
    if code not in ids:
        ids[code] = max([163, *ids.values()]) + 1
        ET.SubElement(formats, _q("numFmt"), {"numFmtId": str(ids[code]), "formatCode": code})
    formats.set("count", str(len(formats)))

    xfs = styles.find(_q("cellXfs"))
    if xfs is None or not len(xfs):
        raise XlsxEditError("styles.xml has no cellXfs")
    count = len(xfs)
    # Effective formatting may come from a row or column. Only an explicit
    # baseStyleId overrides it. Preserve alignment, protection and extensions.
    row_styles = {int(r.attrib["r"]): r.get("s") for r in root.iter(_q("row")) if r.get("s") and r.get("r")}
    column_styles = [(int(c.attrib["min"]), int(c.attrib["max"]), c.get("style"))
                     for c in root.iter(_q("col")) if c.get("style")]
    variants: dict[int, int] = {}
    canonical = {ET.tostring(xf): i for i, xf in enumerate(xfs)}
    for ref in _range_cells(str(operation.get("range") or operation.get("cell") or "")):
        cell = _find_or_create_cell(root, ref)
        base = operation.get("baseStyleId")
        if base is None:
            row, col, _ = _coordinate(ref)
            base = cell.get("s") or row_styles.get(row) or next(
                (s for a, b, s in reversed(column_styles) if a <= col <= b), 0
            )
        base_id = int(base)
        if not 0 <= base_id < count:
            raise XlsxEditError("baseStyleId is outside workbook cellXfs")
        if base_id not in variants:
            variant = deepcopy(xfs[base_id])
            variant.set("numFmtId", str(ids[code]))
            variant.set("applyNumberFormat", "1")
            signature = ET.tostring(variant)
            if signature not in canonical:
                if len(xfs) >= 65_490:
                    raise XlsxEditError("workbook exceeds the Excel limit for unique cell formats")
                canonical[signature] = len(xfs)
                xfs.append(variant)
            variants[base_id] = canonical[signature]
        cell.set("s", str(variants[base_id]))
        changed.append(f"{operation['sheet']}!{ref}")
    xfs.set("count", str(len(xfs)))
    replacements[part] = ET.tostring(styles, encoding="utf-8", xml_declaration=True)
    return len(xfs)


def _apply_sheet_operation(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    sheet_parts: dict[str, str],
    operation: dict[str, Any],
    style_count: int,
    changed: list[str],
) -> int:
    name = str(operation["op"]).lower()
    sheet_name = str(operation.get("sheet", ""))
    part = sheet_parts.get(sheet_name.casefold())
    if not part:
        raise XlsxEditError(f"worksheet not found: {sheet_name}")
    root = ET.fromstring(replacements[part] if part in replacements else archive.read(part))
    if root.tag != _q("worksheet"):
        raise XlsxEditError("selected part is not a supported worksheet")
    if name in {"set_value", "set_formula", "set_range", "clear_range"}:
        target = str(operation.get("cell") if name in {"set_value", "set_formula"} else operation.get("range"))
        _check_write_scope(root, target, clearing=name == "clear_range")
    if name == "set_value":
        if "value" not in operation:
            raise XlsxEditError("set_value requires an explicit value")
        cell_ref = str(operation.get("cell", ""))
        _write_literal(_find_or_create_cell(root, cell_ref), operation.get("value"))
        changed.append(f"{sheet_name}!{cell_ref.replace('$', '').upper()}")
    elif name == "set_formula":
        cell_ref = str(operation.get("cell", ""))
        _write_formula(
            _find_or_create_cell(root, cell_ref),
            operation.get("formula"),
            operation.get("cachedValue"),
        )
        changed.append(f"{sheet_name}!{cell_ref.replace('$', '').upper()}")
    elif name == "set_range":
        range_ref = str(operation.get("range", ""))
        rows, columns = _range_shape(range_ref)
        values = operation.get("values")
        if not isinstance(values, list) or not all(isinstance(row, list) for row in values):
            raise XlsxEditError("set_range values must be a two-dimensional array")
        if len(values) != rows or any(len(row) != columns for row in values):
            actual = "x".join(
                [str(len(values)), "/".join(str(len(row)) for row in values) or "0"]
            )
            raise XlsxEditError(
                f"set_range values shape {actual} does not match range shape {rows}x{columns}"
            )
        cells = _range_cells(range_ref)
        flat_values = (value for row in values for value in row)
        for cell_ref, value in zip(cells, flat_values, strict=True):
            _write_literal(_find_or_create_cell(root, cell_ref), value)
            changed.append(f"{sheet_name}!{cell_ref}")
    elif name == "clear_range":
        top, left, bottom, right = _range_bounds(str(operation.get("range", "")))
        for cell in root.iter(_q("c")):
            row, col, cell_ref = _coordinate(cell.get("r", ""))
            if top <= row <= bottom and left <= col <= right and any(
                child.tag in {_q("v"), _q("f"), _q("is")} for child in cell
            ):
                _write_literal(cell, None)
                changed.append(f"{sheet_name}!{cell_ref}")
    elif name == "set_number_format":
        style_count = _apply_number_format(archive, replacements, operation, root, changed)
    elif name == "set_style":
        style_id = int(operation.get("styleId", -1))
        if style_id < 0 or style_id >= style_count:
            raise XlsxEditError(
                f"styleId {style_id} is outside workbook cellXfs range 0..{style_count - 1}"
            )
        for cell_ref in _range_cells(str(operation.get("range") or operation.get("cell") or "")):
            _find_or_create_cell(root, cell_ref).set("s", str(style_id))
            changed.append(f"{sheet_name}!{cell_ref}")
    elif name == "set_data_validation":
        _set_data_validation(root, operation)
        changed.append(f"{sheet_name}!validation:{operation.get('range')}")
    elif name == "create_table":
        table_part = _create_table(
            archive, replacements, additions, part, root, operation
        )
        changed.append(f"{sheet_name}!table:{operation.get('name')}")
        changed.append(table_part)
    else:
        raise XlsxEditError(f"unsupported sheet operation: {name}")
    _update_dimension(root)
    replacements[part] = ET.tostring(root, encoding="utf-8", xml_declaration=True)
    return style_count


def _retain_extension_prefixes(original: bytes, edited: bytes) -> bytes:
    """Restore prefixes referenced by compatibility attributes after ET serialization."""
    if b"Ignorable" not in edited and b"Requires=" not in edited:
        return edited
    def root_bindings(data: bytes) -> dict[str, str]:
        bindings = {}
        for event, value in ET.iterparse(BytesIO(data), events=("start-ns", "start")):
            if event == "start":
                break
            prefix, uri = value
            if prefix:
                bindings[prefix] = uri
        return bindings
    before, after = root_bindings(original), root_bindings(edited)
    extra = "".join(
        f" xmlns:{prefix}={quoteattr(uri)}"
        for prefix, uri in before.items() if prefix not in after and prefix != "xml"
    )
    if not extra:
        return edited
    start = edited.find(b"<", edited.find(b"?>") + 2)
    end = edited.index(b">", start)
    if edited[end - 1:end] == b"/":
        end -= 1
    return edited[:end] + extra.encode("utf-8") + edited[end:]


def patch_xlsx(
    source: Path,
    output: Path,
    operations: list[dict[str, Any]],
) -> dict[str, Any]:
    # Always finish and close the package before publishing, including an
    # in-place edit. A failed write must leave the existing file readable.
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent, prefix=".xlsx-edit-") as staging:
        draft = Path(staging) / "edited.xlsx"
        result = _patch_package(source, draft, operations)
        if output.is_file():
            shutil.copymode(output, draft)
        os.replace(draft, output)
    return result


def _patch_package(
    source: Path,
    output: Path,
    operations: list[dict[str, Any]],
) -> dict[str, Any]:
    changed: list[str] = []
    with zipfile.ZipFile(source) as archive:
        if len(set(archive.namelist())) != len(archive.infolist()):
            raise XlsxEditError("ambiguous duplicate workbook package parts")
        sheet_parts = _workbook_sheet_parts(archive)
        replacements: dict[str, bytes] = {}
        additions: dict[str, bytes] = {}
        style_count = _cell_xfs_count(archive)
        for index, operation in enumerate(operations):
            name = str(operation.get("op", "")).lower()
            if name not in SUPPORTED_OPERATIONS:
                raise XlsxEditError(
                    f"unsupported XLSX operation at index {index}: {name or '<missing>'}"
                )
            if name == "rename_sheet":
                changed.extend(_rename_sheet(archive, replacements, sheet_parts, operation))
            elif name == "set_defined_name":
                changed.append(_set_defined_name(archive, replacements, operation))
            elif name == "set_chart_title":
                part = str(operation.get("chartPart", ""))
                if re.fullmatch(r"xl/charts/chart[0-9]+\.xml", part) is None or part not in archive.namelist():
                    raise XlsxEditError("chartPart must identify an existing xl/charts/chartN.xml part")
                replacements[part] = _set_chart_title(
                    replacements.get(part, archive.read(part)), str(operation.get("title", ""))
                )
                changed.append(part)
            elif name == "set_chart_data":
                changed.extend(
                    _set_chart_data(archive, replacements, sheet_parts, operation)
                )
            else:
                style_count = _apply_sheet_operation(
                    archive,
                    replacements,
                    additions,
                    sheet_parts,
                    operation,
                    style_count,
                    changed,
                )

        with zipfile.ZipFile(output, "w") as destination:
            destination.comment = archive.comment
            for info in archive.infolist():
                if info.filename in replacements:
                    payload = replacements[info.filename]
                    if b"Ignorable" in payload or b"Requires=" in payload:
                        payload = _retain_extension_prefixes(archive.read(info), payload)
                    ET.fromstring(payload)
                    destination.writestr(copy(info), payload)
                else:
                    with archive.open(info) as src, destination.open(copy(info), "w") as dst:
                        shutil.copyfileobj(src, dst, length=1024 * 1024)
            for name, data in sorted(additions.items()):
                if name not in archive.namelist():
                    ET.fromstring(data)
                    destination.writestr(name, data)
    return {
        "kind": "xlsxStructuredEdit",
        "operations": len(operations),
        "changedCells": sorted(set(changed)),
        "changedParts": sorted(set(replacements) | set(additions)),
        "preservation": "all non-target package parts copied byte-for-byte",
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Apply typed direct-OOXML XLSX edits")
    parser.add_argument("--path", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--spec", required=True)
    args = parser.parse_args()
    source = Path(args.path).expanduser().resolve()
    output = Path(args.out).expanduser().resolve()
    payload = json.loads(Path(args.spec).read_text(encoding="utf-8"))
    operations = payload.get("operations", payload) if isinstance(payload, dict) else payload
    if not isinstance(operations, list) or not all(isinstance(item, dict) for item in operations):
        print("operations must be an array of objects", file=sys.stderr)
        return 3
    try:
        result = patch_xlsx(source, output, operations)
    except (OSError, KeyError, zipfile.BadZipFile, ET.ParseError, ValueError, TypeError, OverflowError) as error:
        print(f"XLSX_EDIT_FAILED: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
