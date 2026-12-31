#!/usr/bin/env python3
"""Basic DOCX comments and tracked-change lifecycle using direct WordprocessingML."""

from __future__ import annotations

import argparse
import json
import re
import zipfile
from copy import deepcopy
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, NamedTuple
from xml.etree import ElementTree as ET


W_NS = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
W14_NS = "http://schemas.microsoft.com/office/word/2010/wordml"
W15_NS = "http://schemas.microsoft.com/office/word/2012/wordml"
W16CID_NS = "http://schemas.microsoft.com/office/word/2016/wordml/cid"
W16CEX_NS = "http://schemas.microsoft.com/office/word/2018/wordml/cex"
W16_NS = "http://schemas.microsoft.com/office/word/2018/wordml"
W16DU_NS = "http://schemas.microsoft.com/office/word/2023/wordml/word16du"
W16SDTDH_NS = "http://schemas.microsoft.com/office/word/2020/wordml/sdtdatahash"
W16SDTFL_NS = "http://schemas.microsoft.com/office/word/2024/wordml/sdtformatlock"
W16SE_NS = "http://schemas.microsoft.com/office/word/2015/wordml/symex"
WP14_NS = "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing"
MC_NS = "http://schemas.openxmlformats.org/markup-compatibility/2006"
R_NS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
REL_NS = "http://schemas.openxmlformats.org/package/2006/relationships"
CT_NS = "http://schemas.openxmlformats.org/package/2006/content-types"
XML_NS = "http://www.w3.org/XML/1998/namespace"
COMMENTS_REL = f"{R_NS}/comments"
COMMENTS_CONTENT_TYPE = "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"
COMMENT_METADATA = {
    "word/commentsExtended.xml": (
        W15_NS,
        "commentsEx",
        "http://schemas.microsoft.com/office/2011/relationships/commentsExtended",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml",
    ),
    "word/commentsIds.xml": (
        W16CID_NS,
        "commentsIds",
        "http://schemas.microsoft.com/office/2016/09/relationships/commentsIds",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.commentsIds+xml",
    ),
    "word/commentsExtensible.xml": (
        W16CEX_NS,
        "commentsExtensible",
        "http://schemas.microsoft.com/office/2018/08/relationships/commentsExtensible",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtensible+xml",
    ),
}
WORD_EXTENSION_NAMESPACES = {
    "w14": W14_NS,
    "w15": W15_NS,
    "w16": W16_NS,
    "w16cid": W16CID_NS,
    "w16cex": W16CEX_NS,
    "w16du": W16DU_NS,
    "w16sdtdh": W16SDTDH_NS,
    "w16sdtfl": W16SDTFL_NS,
    "w16se": W16SE_NS,
    "wp14": WP14_NS,
}
for _prefix, _namespace in {
    "w": W_NS,
    "w14": W14_NS,
    "w15": W15_NS,
    "w16": W16_NS,
    "w16cid": W16CID_NS,
    "w16cex": W16CEX_NS,
    "w16du": W16DU_NS,
    "w16sdtdh": W16SDTDH_NS,
    "w16sdtfl": W16SDTFL_NS,
    "w16se": W16SE_NS,
    "wp14": WP14_NS,
    "mc": MC_NS,
}.items():
    ET.register_namespace(_prefix, _namespace)
SUPPORTED_OPERATIONS = {
    "add_comment", "reply_comment", "resolve_comment", "strip_comments",
    "tracked_replace", "accept_changes", "reject_changes",
    "add_bookmark", "insert_field", "wrap_content_control", "set_protection",
    "bind_template",
}


class DocxReviewError(ValueError):
    pass


def _q(local: str) -> str:
    return f"{{{W_NS}}}{local}"


def _qn(namespace: str, local: str) -> str:
    return f"{{{namespace}}}{local}"


def _local(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def _parent_map(root: ET.Element) -> dict[ET.Element, ET.Element]:
    return {child: parent for parent in root.iter() for child in parent}


def _serialize(root: ET.Element) -> bytes:
    if root.tag.startswith(f"{{{W_NS}}}"):
        attribute = _qn(MC_NS, "Ignorable")
        declared_tokens = root.attrib.get(attribute, "").split()
        unknown_tokens = sorted(
            token for token in declared_tokens if token not in WORD_EXTENSION_NAMESPACES
        )
        if unknown_tokens:
            raise DocxReviewError(
                "cannot safely preserve unknown mc:Ignorable namespace prefix(es): "
                + ", ".join(unknown_tokens)
            )
        used_namespaces = {
            qualified[1:].split("}", 1)[0]
            for element in root.iter()
            for qualified in [element.tag, *element.attrib]
            if qualified.startswith("{") and "}" in qualified
        }
        ignorable = [
            prefix
            for prefix, namespace in WORD_EXTENSION_NAMESPACES.items()
            if namespace in used_namespaces
        ]
        if ignorable:
            root.set(attribute, " ".join(ignorable))
        else:
            root.attrib.pop(attribute, None)
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)


def _clone_run_with_text(run: ET.Element, text: str, *, deleted: bool = False) -> ET.Element:
    clone = ET.Element(_q("r"), dict(run.attrib))
    properties = run.find(_q("rPr"))
    if properties is not None:
        clone.append(deepcopy(properties))
    tag = _q("delText" if deleted else "t")
    for value in re.split(r"(\t|\r\n?|\n)", text):
        if value in ("\t", "\r", "\r\n", "\n"):
            ET.SubElement(clone, _q("tab" if value == "\t" else "br"))
        elif value:
            child = ET.SubElement(clone, tag)
            if value[0].isspace() or value[-1].isspace():
                child.set(f"{{{XML_NS}}}space", "preserve")
            child.text = value
    return clone


class _WordMatch(NamedTuple):
    owner: ET.Element
    first: int
    last: int
    before: list[ET.Element]
    after: list[ET.Element]
    segments: list[tuple[ET.Element, str]]

    def runs(self, replacement: str | None = None, *, deleted: bool = False) -> list[ET.Element]:
        """Keep each source run's properties, including the rejected view."""
        total = sum(len(text) for _, text in self.segments)
        offset = 0
        runs = []
        for run, text in self.segments:
            finish = offset + len(text)
            if replacement is not None:
                text = replacement[round(offset * len(replacement) / total):round(finish * len(replacement) / total)]
            if text:
                runs.append(_clone_run_with_text(run, text, deleted=deleted))
            offset = finish
        return runs

    def apply(self, elements: list[ET.Element]) -> None:
        self.owner[self.first:self.last + 1] = [*self.before, *elements, *self.after]


def _run_edge(run: ET.Element, boundary: ET.Element, offset: int, *, before: bool) -> list[ET.Element]:
    """Keep all sibling text, tabs, field markers and pictures on the same side."""
    clone = ET.Element(_q("r"), dict(run.attrib))
    active = before
    for child in run:
        if child is boundary:
            text = (child.text or "")[:offset] if before else (child.text or "")[offset:]
            if text:
                part = deepcopy(child)
                part.text = text
                if text[0].isspace() or text[-1].isspace():
                    part.set(f"{{{XML_NS}}}space", "preserve")
                clone.append(part)
            active = not before
        elif active or child.tag == _q("rPr"):
            clone.append(deepcopy(child))
    return [clone] if any(child.tag != _q("rPr") for child in clone) else []


def _editable_runs(owner: ET.Element):
    """A run can contain multiple text nodes. Separate revisions, fields and
    non-text objects, but allow edits adjacent to them or inside one hyperlink.
    """
    group = []
    field_depth = 0
    for index, run in enumerate(owner):
        if run.tag != _q("r"):
            if group:
                yield owner, group
                group = []
            if run.tag == _q("hyperlink") and not field_depth:
                yield from _editable_runs(run)
            continue
        for node in run:
            if node.tag == _q("rPr"):
                continue
            if node.tag == _q("t") and not field_depth:
                if node.text:
                    group.append((index, run, node))
                continue
            if group:
                yield owner, group
                group = []
            if node.tag == _q("fldChar"):
                kind = node.get(_q("fldCharType"))
                if kind == "begin":
                    field_depth += 1
                elif kind == "end" and field_depth:
                    field_depth -= 1
    if group:
        yield owner, group


def _find_match(parts, find: str, occurrence: int, scope: str | None = None) -> tuple[str, ET.Element, _WordMatch]:
    if not find or occurrence < 1:
        raise DocxReviewError("A nonempty target and a positive occurrence are required")
    count = 0
    for name, root in parts:
        parents = _parent_map(root)
        for paragraph in root.iter(_q("p")):
            ancestor = parents.get(paragraph)
            inside = set()
            while ancestor is not None:
                inside.add(ancestor.tag)
                ancestor = parents.get(ancestor)
            if inside.intersection({_q("del"), _q("moveFrom")}):
                continue
            if scope in {"body", "table"} and (_q("txbxContent") in inside or (_q("tc") in inside) != (scope == "table")):
                continue
            for owner, group in _editable_runs(paragraph):
                combined = "".join(node.text for _, _, node in group)
                matches = combined.count(find)
                if count + matches < occurrence:
                    count += matches
                    continue
                cursor = 0
                for _ in range(occurrence - count):
                    start = combined.index(find, cursor)
                    cursor = start + len(find)
                offset = 0
                selected = []
                for index, run, node in group:
                    left = max(0, start - offset)
                    right = min(len(node.text), cursor - offset)
                    if left < right:
                        selected.append((index, run, node, left, right))
                    offset += len(node.text)
                first, first_run, first_node, left, _ = selected[0]
                last, last_run, last_node, _, right = selected[-1]
                return name, root, _WordMatch(
                    owner, first, last,
                    _run_edge(first_run, first_node, left, before=True),
                    _run_edge(last_run, last_node, right, before=False),
                    [(run, node.text[start:end]) for _, run, node, start, end in selected],
                )
    raise DocxReviewError(f"target occurrence {occurrence} is outside 1..{count}")


def _paragraph_match(root: ET.Element, find: str, occurrence: int) -> _WordMatch:
    return _find_match([("word/document.xml", root)], find, occurrence)[2]


def _next_word_id(roots: list[ET.Element]) -> str:
    identifiers = []
    for root in roots:
        for element in root.iter():
            value = element.attrib.get(f"{{{W_NS}}}id")
            if value is not None and str(value).lstrip("-").isdigit():
                identifiers.append(int(value))
    return str(max(identifiers, default=-1) + 1)


def _current_part(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    name: str,
    deletions: set[str] | None = None,
) -> bytes | None:
    if name in replacements:
        return replacements[name]
    if name in additions:
        return additions[name]
    if deletions is not None and name in deletions:
        return None
    if name in archive.namelist():
        return archive.read(name)
    return None


def _store_part(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    name: str,
    data: bytes,
    deletions: set[str] | None = None,
) -> None:
    if name in archive.namelist():
        replacements[name] = data
        additions.pop(name, None)
    else:
        additions[name] = data
        replacements.pop(name, None)
    if deletions is not None:
        deletions.discard(name)


def _next_hex_identifier(values: list[str]) -> str:
    occupied = {
        value.upper()
        for value in values
        if re.fullmatch(r"[0-9A-Fa-f]{8}", value or "")
    }
    candidate = max((int(value, 16) for value in occupied), default=0) + 1
    if candidate > 0xFFFFFFFF:
        candidate = 1
    while f"{candidate:08X}" in occupied:
        candidate += 1
        if candidate > 0xFFFFFFFF:
            candidate = 1
    return f"{candidate:08X}"


def _utc_timestamp(value: object | None = None) -> str:
    if value:
        return str(value)
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


def _save_comment_thread_package(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    deletions: set[str],
    comments: ET.Element,
) -> dict[str, dict[str, Any]]:
    roots: dict[str, ET.Element] = {}
    for name, (namespace, root_name, _, _) in COMMENT_METADATA.items():
        data = _current_part(archive, replacements, additions, name, deletions)
        roots[name] = ET.fromstring(data) if data else ET.Element(_qn(namespace, root_name))

    extended = roots["word/commentsExtended.xml"]
    identifiers = roots["word/commentsIds.xml"]
    extensible = roots["word/commentsExtensible.xml"]
    extended_by_para = {
        item.attrib.get(_qn(W15_NS, "paraId"), "").upper(): item
        for item in extended
        if _local(item.tag) == "commentEx"
    }
    identifier_by_para = {
        item.attrib.get(_qn(W16CID_NS, "paraId"), "").upper(): item
        for item in identifiers
        if _local(item.tag) == "commentId"
    }
    extensible_by_durable = {
        item.attrib.get(_qn(W16CEX_NS, "durableId"), "").upper(): item
        for item in extensible
        if _local(item.tag) == "commentExtensible"
    }
    para_values = list(extended_by_para) + list(identifier_by_para)
    durable_values = list(extensible_by_durable)
    by_comment_id: dict[str, dict[str, Any]] = {}
    for comment in comments:
        if _local(comment.tag) != "comment":
            continue
        comment_id = comment.attrib.get(_q("id"), "")
        if not comment_id or comment_id in by_comment_id:
            raise DocxReviewError(f"comment id is missing or duplicated: {comment_id!r}")
        paragraphs = [item for item in comment.iter() if _local(item.tag) == "p"]
        if not paragraphs:
            raise DocxReviewError(f"comment has no paragraph: {comment_id}")
        paragraph = paragraphs[-1]
        para_id = paragraph.attrib.get(_qn(W14_NS, "paraId"), "")
        if not re.fullmatch(r"[0-9A-Fa-f]{8}", para_id):
            para_id = _next_hex_identifier(para_values)
            paragraph.set(_qn(W14_NS, "paraId"), para_id)
        para_id = para_id.upper()
        para_values.append(para_id)
        comment_ex = extended_by_para.get(para_id)
        if comment_ex is None:
            comment_ex = ET.SubElement(
                extended,
                _qn(W15_NS, "commentEx"),
                {_qn(W15_NS, "paraId"): para_id, _qn(W15_NS, "done"): "0"},
            )
            extended_by_para[para_id] = comment_ex
        comment_identifier = identifier_by_para.get(para_id)
        if comment_identifier is None:
            durable_id = _next_hex_identifier(durable_values)
            durable_values.append(durable_id)
            comment_identifier = ET.SubElement(
                identifiers,
                _qn(W16CID_NS, "commentId"),
                {
                    _qn(W16CID_NS, "paraId"): para_id,
                    _qn(W16CID_NS, "durableId"): durable_id,
                },
            )
            identifier_by_para[para_id] = comment_identifier
        durable_id = comment_identifier.attrib.get(_qn(W16CID_NS, "durableId"), "").upper()
        if not re.fullmatch(r"[0-9A-F]{8}", durable_id):
            durable_id = _next_hex_identifier(durable_values)
            durable_values.append(durable_id)
            comment_identifier.set(_qn(W16CID_NS, "durableId"), durable_id)
        if durable_id not in extensible_by_durable:
            extensible_by_durable[durable_id] = ET.SubElement(
                extensible,
                _qn(W16CEX_NS, "commentExtensible"),
                {
                    _qn(W16CEX_NS, "durableId"): durable_id,
                    _qn(W16CEX_NS, "dateUtc"): _utc_timestamp(comment.attrib.get(_q("date"))),
                },
            )
        by_comment_id[comment_id] = {
            "comment": comment,
            "paraId": para_id,
            "durableId": durable_id,
            "commentEx": comment_ex,
        }

    _store_part(
        archive,
        replacements,
        additions,
        "word/comments.xml",
        _serialize(comments),
        deletions,
    )
    for name, root in roots.items():
        _store_part(
            archive,
            replacements,
            additions,
            name,
            _serialize(root),
            deletions,
        )

    rels_name = "word/_rels/document.xml.rels"
    rels_data = _current_part(archive, replacements, additions, rels_name, deletions)
    if rels_data is None:
        raise DocxReviewError("document relationships part is missing")
    rels = ET.fromstring(rels_data)
    required_relationships = {
        COMMENTS_REL: "comments.xml",
        **{metadata[2]: name.rsplit("/", 1)[-1] for name, metadata in COMMENT_METADATA.items()},
    }
    used = {child.attrib.get("Id", "") for child in rels}
    next_id = 1
    for relationship_type, target in required_relationships.items():
        if any(child.attrib.get("Type") == relationship_type for child in rels):
            continue
        while f"rId{next_id}" in used:
            next_id += 1
        relationship_id = f"rId{next_id}"
        used.add(relationship_id)
        ET.SubElement(rels, f"{{{REL_NS}}}Relationship", {
            "Id": relationship_id,
            "Type": relationship_type,
            "Target": target,
        })
    _store_part(
        archive,
        replacements,
        additions,
        rels_name,
        ET.tostring(rels, encoding="utf-8", xml_declaration=True),
        deletions,
    )

    content_types_data = _current_part(
        archive, replacements, additions, "[Content_Types].xml", deletions
    )
    if content_types_data is None:
        raise DocxReviewError("[Content_Types].xml is missing")
    content_types = ET.fromstring(content_types_data)
    required_content_types = {
        "/word/comments.xml": COMMENTS_CONTENT_TYPE,
        **{f"/{name}": metadata[3] for name, metadata in COMMENT_METADATA.items()},
    }
    for part_name, content_type in required_content_types.items():
        if any(child.attrib.get("PartName") == part_name for child in content_types):
            continue
        ET.SubElement(content_types, f"{{{CT_NS}}}Override", {
            "PartName": part_name,
            "ContentType": content_type,
        })
    _store_part(
        archive,
        replacements,
        additions,
        "[Content_Types].xml",
        ET.tostring(content_types, encoding="utf-8", xml_declaration=True),
        deletions,
    )
    return by_comment_id


def _add_comment(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    deletions: set[str],
    operation: dict[str, Any],
) -> dict[str, Any]:
    document = ET.fromstring(replacements.get("word/document.xml", archive.read("word/document.xml")))
    comments_data = _current_part(
        archive, replacements, additions, "word/comments.xml", deletions
    )
    comments = ET.fromstring(comments_data) if comments_data else ET.Element(_q("comments"))
    comment_id = _next_word_id([document, comments])
    find = str(operation.get("find", ""))
    if not find:
        raise DocxReviewError("add_comment requires find")
    match = _paragraph_match(
        document,
        find,
        int(operation.get("occurrence", 1)),
    )
    marker_start = ET.Element(_q("commentRangeStart"), {_q("id"): comment_id})
    marker_end = ET.Element(_q("commentRangeEnd"), {_q("id"): comment_id})
    reference_run = ET.Element(_q("r"))
    properties = ET.SubElement(reference_run, _q("rPr"))
    ET.SubElement(properties, _q("rStyle"), {_q("val"): "CommentReference"})
    ET.SubElement(reference_run, _q("commentReference"), {_q("id"): comment_id})
    match.apply([marker_start, *match.runs(), marker_end, reference_run])
    comment = ET.SubElement(comments, _q("comment"), {
        _q("id"): comment_id,
        _q("author"): str(operation.get("author", "Nexa")),
        _q("initials"): str(operation.get("initials", "NX")),
        _q("date"): _utc_timestamp(operation.get("date")),
    })
    comment_paragraph = ET.SubElement(comment, _q("p"))
    comment_run = ET.SubElement(comment_paragraph, _q("r"))
    ET.SubElement(comment_run, _q("t")).text = str(operation.get("comment", ""))
    replacements["word/document.xml"] = _serialize(document)
    metadata = _save_comment_thread_package(
        archive, replacements, additions, deletions, comments
    )[comment_id]
    return {
        "commentId": comment_id,
        "anchor": find,
        "paraId": metadata["paraId"],
        "durableId": metadata["durableId"],
    }


def _set_comment_extended_attributes(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    deletions: set[str],
    updates: dict[str, dict[str, str]],
) -> None:
    name = "word/commentsExtended.xml"
    data = _current_part(archive, replacements, additions, name, deletions)
    if data is None:
        raise DocxReviewError("commentsExtended metadata is missing")
    root = ET.fromstring(data)
    remaining = set(updates)
    for item in root:
        para_id = item.attrib.get(_qn(W15_NS, "paraId"), "").upper()
        if para_id not in updates:
            continue
        for key, value in updates[para_id].items():
            item.set(_qn(W15_NS, key), value)
        remaining.discard(para_id)
    if remaining:
        raise DocxReviewError(
            "commentsExtended entries are missing: " + ", ".join(sorted(remaining))
        )
    _store_part(
        archive,
        replacements,
        additions,
        name,
        _serialize(root),
        deletions,
    )


def _add_reply_markers(document: ET.Element, parent_id: str, reply_id: str) -> None:
    candidates: list[tuple[ET.Element, ET.Element, ET.Element]] = []
    for paragraph in [item for item in document.iter() if _local(item.tag) == "p"]:
        starts = [
            item
            for item in list(paragraph)
            if _local(item.tag) == "commentRangeStart"
            and item.attrib.get(_q("id"), "") == parent_id
        ]
        references = [
            item
            for item in list(paragraph)
            if any(
                _local(descendant.tag) == "commentReference"
                and descendant.attrib.get(_q("id"), "") == parent_id
                for descendant in item.iter()
            )
        ]
        if len(starts) == 1 and len(references) == 1:
            candidates.append((paragraph, starts[0], references[0]))
    if len(candidates) != 1:
        raise DocxReviewError(
            f"reply parent must have exactly one direct comment anchor; found {len(candidates)}"
        )
    paragraph, parent_start, parent_reference = candidates[0]
    children = list(paragraph)
    paragraph.insert(
        children.index(parent_start) + 1,
        ET.Element(_q("commentRangeStart"), {_q("id"): reply_id}),
    )
    children = list(paragraph)
    insertion_index = children.index(parent_reference) + 1
    paragraph.insert(
        insertion_index,
        ET.Element(_q("commentRangeEnd"), {_q("id"): reply_id}),
    )
    reference_run = ET.Element(_q("r"))
    properties = ET.SubElement(reference_run, _q("rPr"))
    ET.SubElement(properties, _q("rStyle"), {_q("val"): "CommentReference"})
    ET.SubElement(reference_run, _q("commentReference"), {_q("id"): reply_id})
    paragraph.insert(insertion_index + 1, reference_run)


def _reply_comment(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    deletions: set[str],
    operation: dict[str, Any],
) -> dict[str, Any]:
    parent_id = str(operation.get("commentId", ""))
    if not parent_id:
        raise DocxReviewError("reply_comment requires commentId")
    comments_data = _current_part(
        archive, replacements, additions, "word/comments.xml", deletions
    )
    if comments_data is None:
        raise DocxReviewError("reply_comment requires an existing comments.xml part")
    comments = ET.fromstring(comments_data)
    metadata = _save_comment_thread_package(
        archive, replacements, additions, deletions, comments
    )
    if parent_id not in metadata:
        raise DocxReviewError(f"commentId not found: {parent_id}")
    document = ET.fromstring(
        replacements.get("word/document.xml", archive.read("word/document.xml"))
    )
    reply_id = _next_word_id([document, comments])
    _add_reply_markers(document, parent_id, reply_id)
    reply = ET.SubElement(comments, _q("comment"), {
        _q("id"): reply_id,
        _q("author"): str(operation.get("author", "Nexa")),
        _q("initials"): str(operation.get("initials", "NX")),
        _q("date"): _utc_timestamp(operation.get("date")),
    })
    paragraph = ET.SubElement(reply, _q("p"))
    run = ET.SubElement(paragraph, _q("r"))
    ET.SubElement(run, _q("t")).text = str(operation.get("comment", ""))
    metadata = _save_comment_thread_package(
        archive, replacements, additions, deletions, comments
    )
    parent_para_id = str(metadata[parent_id]["paraId"])
    reply_para_id = str(metadata[reply_id]["paraId"])
    _set_comment_extended_attributes(
        archive,
        replacements,
        additions,
        deletions,
        {reply_para_id: {"paraIdParent": parent_para_id, "done": "0"}},
    )
    replacements["word/document.xml"] = _serialize(document)
    return {
        "commentId": reply_id,
        "parentCommentId": parent_id,
        "paraId": reply_para_id,
        "durableId": metadata[reply_id]["durableId"],
    }


def _resolve_comment(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    deletions: set[str],
    operation: dict[str, Any],
) -> dict[str, Any]:
    comment_id = str(operation.get("commentId", ""))
    if not comment_id:
        raise DocxReviewError("resolve_comment requires commentId")
    comments_data = _current_part(
        archive, replacements, additions, "word/comments.xml", deletions
    )
    if comments_data is None:
        raise DocxReviewError("resolve_comment requires an existing comments.xml part")
    comments = ET.fromstring(comments_data)
    metadata = _save_comment_thread_package(
        archive, replacements, additions, deletions, comments
    )
    if comment_id not in metadata:
        raise DocxReviewError(f"commentId not found: {comment_id}")
    extended_data = _current_part(
        archive, replacements, additions, "word/commentsExtended.xml", deletions
    )
    if extended_data is None:
        raise DocxReviewError("commentsExtended metadata is missing")
    extended = ET.fromstring(extended_data)
    children: dict[str, set[str]] = {}
    for item in extended:
        para_id = item.attrib.get(_qn(W15_NS, "paraId"), "").upper()
        parent = item.attrib.get(_qn(W15_NS, "paraIdParent"), "").upper()
        if parent:
            children.setdefault(parent, set()).add(para_id)
    root_para = str(metadata[comment_id]["paraId"]).upper()
    affected = {root_para}
    pending = [root_para]
    while pending:
        current = pending.pop()
        for child in children.get(current, set()):
            if child not in affected:
                affected.add(child)
                pending.append(child)
    resolved = bool(operation.get("resolved", True))
    _set_comment_extended_attributes(
        archive,
        replacements,
        additions,
        deletions,
        {para_id: {"done": "1" if resolved else "0"} for para_id in affected},
    )
    by_para = {
        str(item["paraId"]).upper(): identifier
        for identifier, item in metadata.items()
    }
    return {
        "commentId": comment_id,
        "resolved": resolved,
        "affectedCommentIds": sorted(
            by_para[para_id] for para_id in affected if para_id in by_para
        ),
    }


def _tracked_replace(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    operation: dict[str, Any],
) -> dict[str, Any]:
    find = str(operation.get("find", ""))
    replacement = str(operation.get("replace", ""))
    if not find or find == replacement:
        raise DocxReviewError("tracked_replace requires a nonempty target and a changed replacement")
    scope = operation.get("scope")
    if scope not in (None, "body", "table", "header", "footer"):
        raise DocxReviewError("tracked_replace scope must be body, table, header or footer")
    names = ["word/document.xml"]
    if scope in {"header", "footer"}:
        names = [name for name in archive.namelist() if re.fullmatch(rf"word/{scope}\d*\.xml", name)]
    part, document, match = _find_match(
        ((name, ET.fromstring(replacements[name] if name in replacements else archive.read(name))) for name in names),
        find, int(operation.get("occurrence", 1)), scope,
    )
    revision_id = _next_word_id([document])
    common = {
        _q("author"): str(operation.get("author", "Nexa")),
        _q("date"): str(operation.get("date") or datetime.now(timezone.utc).isoformat()),
    }
    deletion = ET.Element(_q("del"), {**common, _q("id"): revision_id})
    deletion.extend(match.runs(deleted=True))
    edits = [deletion]
    if replacement:
        insertion = ET.Element(_q("ins"), {**common, _q("id"): str(int(revision_id) + 1)})
        insertion.extend(match.runs(replacement))
        edits.append(insertion)
    match.apply(edits)
    replacements[part] = _serialize(document)
    return {"revisionId": revision_id, "part": part, "before": find, "after": replacement}


def _add_bookmark(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    operation: dict[str, Any],
) -> dict[str, Any]:
    document = ET.fromstring(replacements.get("word/document.xml", archive.read("word/document.xml")))
    find = str(operation.get("find", ""))
    name = str(operation.get("bookmarkName", ""))
    if not find:
        raise DocxReviewError("add_bookmark requires find")
    if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]{0,39}", name) is None:
        raise DocxReviewError("bookmarkName must be a 1-40 character Word bookmark identifier")
    if any(element.attrib.get(_q("name"), "").casefold() == name.casefold() for element in document.iter(_q("bookmarkStart"))):
        raise DocxReviewError(f"bookmark already exists: {name}")
    match = _paragraph_match(
        document, find, int(operation.get("occurrence", 1))
    )
    bookmark_id = _next_word_id([document])
    match.apply([
        ET.Element(_q("bookmarkStart"), {_q("id"): bookmark_id, _q("name"): name}),
        *match.runs(),
        ET.Element(_q("bookmarkEnd"), {_q("id"): bookmark_id}),
    ])
    replacements["word/document.xml"] = _serialize(document)
    return {"bookmarkId": bookmark_id, "bookmarkName": name, "anchor": find}


def _insert_field(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    operation: dict[str, Any],
) -> dict[str, Any]:
    document = ET.fromstring(replacements.get("word/document.xml", archive.read("word/document.xml")))
    find = str(operation.get("find", ""))
    instruction = " ".join(str(operation.get("instruction", "")).split())
    if not find or not instruction:
        raise DocxReviewError("insert_field requires find and instruction")
    if re.fullmatch(
        r"(?i)(PAGE|NUMPAGES|SECTIONPAGES|TOC(?:\s+\\[A-Za-z]+(?:\s+[^\\]+)?)|REF\s+[A-Za-z_][A-Za-z0-9_]{0,39}(?:\s+\\[A-Za-z]+)*|SEQ\s+[A-Za-z_][A-Za-z0-9_]{0,39}(?:\s+\\[A-Za-z]+(?:\s+\S+)?)*)",
        instruction,
    ) is None:
        raise DocxReviewError("field instruction is outside the safe PAGE/TOC/REF/SEQ allowlist")
    match = _paragraph_match(
        document, find, int(operation.get("occurrence", 1))
    )
    field = ET.Element(_q("fldSimple"), {_q("instr"): f" {instruction} "})
    field.extend(match.runs(str(operation.get("displayText", "1"))))
    match.apply([field])
    replacements["word/document.xml"] = _serialize(document)
    return {"instruction": instruction, "anchor": find}


def _wrap_content_control(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    operation: dict[str, Any],
) -> dict[str, Any]:
    document = ET.fromstring(replacements.get("word/document.xml", archive.read("word/document.xml")))
    find = str(operation.get("find", ""))
    tag = str(operation.get("tag", ""))
    title = str(operation.get("title", tag))
    lock = str(operation.get("lock", "none"))
    if not find or not tag:
        raise DocxReviewError("wrap_content_control requires find and tag")
    if lock not in {"none", "content", "control"}:
        raise DocxReviewError("content control lock must be none, content, or control")
    match = _paragraph_match(
        document, find, int(operation.get("occurrence", 1))
    )
    sdt = ET.Element(_q("sdt"))
    properties = ET.SubElement(sdt, _q("sdtPr"))
    ET.SubElement(properties, _q("alias"), {_q("val"): title})
    ET.SubElement(properties, _q("tag"), {_q("val"): tag})
    ET.SubElement(properties, _q("id"), {_q("val"): _next_word_id([document])})
    if lock != "none":
        ET.SubElement(
            properties,
            _q("lock"),
            {_q("val"): "sdtContentLocked" if lock == "content" else "sdtLocked"},
        )
    content = ET.SubElement(sdt, _q("sdtContent"))
    content.extend(match.runs())
    match.apply([sdt])
    replacements["word/document.xml"] = _serialize(document)
    return {"tag": tag, "title": title, "lock": lock, "anchor": find}


def _set_protection(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    operation: dict[str, Any],
) -> dict[str, Any]:
    settings_name = "word/settings.xml"
    if settings_name not in archive.namelist():
        raise DocxReviewError("set_protection requires an existing word/settings.xml part")
    settings = ET.fromstring(replacements.get(settings_name, archive.read(settings_name)))
    for element in list(settings):
        if _local(element.tag) == "documentProtection":
            settings.remove(element)
    mode = str(operation.get("mode", "readOnly"))
    modes = {
        "none": None,
        "readOnly": "readOnly",
        "comments": "comments",
        "trackedChanges": "trackedChanges",
        "forms": "forms",
    }
    if mode not in modes:
        raise DocxReviewError("protection mode must be none, readOnly, comments, trackedChanges, or forms")
    if modes[mode] is not None:
        protection = ET.Element(_q("documentProtection"), {
            _q("edit"): modes[mode],
            _q("enforcement"): "1",
        })
        settings.insert(0, protection)
    replacements[settings_name] = _serialize(settings)
    return {"mode": mode, "enforced": mode != "none", "passwordProtected": False}


def _bind_template(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    operation: dict[str, Any],
) -> dict[str, Any]:
    bindings = operation.get("bindings")
    if (
        not isinstance(bindings, dict)
        or not bindings
        or not all(isinstance(key, str) and key and isinstance(value, str) for key, value in bindings.items())
    ):
        raise DocxReviewError("bind_template requires a non-empty string-to-string bindings object")
    target_kind = str(operation.get("target", "auto"))
    if target_kind not in {"auto", "content_control", "bookmark"}:
        raise DocxReviewError("bind_template target must be auto, content_control, or bookmark")
    allow_multiple = bool(operation.get("allowMultiple", False))
    document = ET.fromstring(replacements.get("word/document.xml", archive.read("word/document.xml")))
    bound: list[dict[str, Any]] = []
    for key, value in bindings.items():
        matches: list[tuple[str, list[ET.Element]]] = []
        if target_kind in {"auto", "content_control"}:
            for control in document.iter(_q("sdt")):
                properties = control.find(_q("sdtPr"))
                content = control.find(_q("sdtContent"))
                if properties is None or content is None:
                    continue
                tag = next(
                    (
                        child.attrib.get(_q("val"), "")
                        for child in properties
                        if _local(child.tag) == "tag"
                    ),
                    "",
                )
                if tag.casefold() == key.casefold():
                    nodes = list(content.iter(_q("t")))
                    if not nodes:
                        raise DocxReviewError(f"content control has no text nodes: {key}")
                    matches.append(("content_control", nodes))
        if target_kind in {"auto", "bookmark"}:
            parents = _parent_map(document)
            for start in document.iter(_q("bookmarkStart")):
                if start.attrib.get(_q("name"), "").casefold() != key.casefold():
                    continue
                parent = parents.get(start)
                if parent is None or _local(parent.tag) != "p":
                    raise DocxReviewError(f"bookmark spans an unsupported container: {key}")
                bookmark_id = start.attrib.get(_q("id"), "")
                children = list(parent)
                start_index = children.index(start)
                end_index = next(
                    (
                        index
                        for index, child in enumerate(children[start_index + 1 :], start=start_index + 1)
                        if _local(child.tag) == "bookmarkEnd" and child.attrib.get(_q("id"), "") == bookmark_id
                    ),
                    None,
                )
                if end_index is None:
                    raise DocxReviewError(f"bookmark end is missing or crosses paragraphs: {key}")
                nodes = [
                    text
                    for child in children[start_index + 1 : end_index]
                    for text in child.iter(_q("t"))
                ]
                if not nodes:
                    raise DocxReviewError(f"bookmark has no bindable text nodes: {key}")
                matches.append(("bookmark", nodes))
        if not matches:
            raise DocxReviewError(f"template binding target not found: {key}")
        if len(matches) > 1 and not allow_multiple:
            raise DocxReviewError(f"template binding target is ambiguous: {key} ({len(matches)} matches)")
        for kind, nodes in matches:
            nodes[0].text = value
            for node in nodes[1:]:
                node.text = ""
            bound.append({"key": key, "target": kind, "valueLength": len(value)})
    replacements["word/document.xml"] = _serialize(document)
    return {"bindings": bound}


def _resolve_revisions(data: bytes, accept: bool) -> tuple[bytes, int]:
    root = ET.fromstring(data)
    count = 0
    while True:
        parents = _parent_map(root)
        target = next(
            (element for element in root.iter() if _local(element.tag) in {"ins", "del"}),
            None,
        )
        if target is None:
            break
        parent = parents[target]
        index = list(parent).index(target)
        keep = (_local(target.tag) == "ins") == accept
        if keep:
            children = list(target)
            for child in children:
                for text_node in child.iter():
                    if _local(text_node.tag) == "delText":
                        text_node.tag = _q("t")
                parent.insert(index, child)
                index += 1
        parent.remove(target)
        count += 1
    return _serialize(root), count


UNSUPPORTED_REVISION_ELEMENTS = {
    "cellDel", "cellIns", "cellMerge", "conflictDel", "conflictIns",
    "customXmlDelRangeStart", "customXmlDelRangeEnd",
    "customXmlInsRangeStart", "customXmlInsRangeEnd",
    "customXmlMoveFromRangeStart", "customXmlMoveFromRangeEnd",
    "customXmlMoveToRangeStart", "customXmlMoveToRangeEnd",
    "moveFrom", "moveFromRangeStart", "moveFromRangeEnd",
    "moveTo", "moveToRangeStart", "moveToRangeEnd",
    "numberingChange", "pPrChange", "rPrChange", "sectPrChange",
    "tblGridChange", "tblPrChange", "tblPrExChange", "tcPrChange", "trPrChange",
}


def _unsupported_revisions(data: bytes) -> list[str]:
    root = ET.fromstring(data)
    return sorted({
        _local(element.tag)
        for element in root.iter()
        if _local(element.tag) in UNSUPPORTED_REVISION_ELEMENTS
    })


def _strip_comments(
    archive: zipfile.ZipFile,
    replacements: dict[str, bytes],
    additions: dict[str, bytes],
    deletions: set[str],
) -> dict[str, Any]:
    removed_markers = 0
    for name in archive.namelist():
        if not name.startswith("word/") or not name.endswith(".xml") or "/comments" in name:
            continue
        root = ET.fromstring(replacements.get(name, archive.read(name)))
        parents = _parent_map(root)
        changed = False
        for element in list(root.iter()):
            if _local(element.tag) in {"commentRangeStart", "commentRangeEnd", "commentReference"}:
                parent = parents.get(element)
                if parent is not None:
                    parent.remove(element)
                    removed_markers += 1
                    changed = True
        if changed:
            replacements[name] = _serialize(root)
    comment_parts = {
        name for name in set(archive.namelist()) | set(replacements) | set(additions)
        if name.startswith("word/comments") or "/comments" in name and name.endswith(".xml")
    }
    for name in comment_parts:
        replacements.pop(name, None)
        additions.pop(name, None)
        if name in archive.namelist():
            deletions.add(name)
        else:
            deletions.discard(name)
    rels_name = "word/_rels/document.xml.rels"
    rels = ET.fromstring(replacements.get(rels_name, archive.read(rels_name)))
    for relationship in list(rels):
        if "comments" in relationship.attrib.get("Type", ""):
            rels.remove(relationship)
    replacements[rels_name] = ET.tostring(rels, encoding="utf-8", xml_declaration=True)
    content_types = ET.fromstring(
        replacements.get("[Content_Types].xml", archive.read("[Content_Types].xml"))
    )
    for override in list(content_types):
        if "comments" in override.attrib.get("PartName", ""):
            content_types.remove(override)
    replacements["[Content_Types].xml"] = ET.tostring(
        content_types, encoding="utf-8", xml_declaration=True
    )
    return {"removedMarkers": removed_markers, "removedParts": sorted(comment_parts)}


def patch_docx_reviews(source: Path, output: Path, operations: list[dict[str, Any]]) -> dict[str, Any]:
    replacements: dict[str, bytes] = {}
    additions: dict[str, bytes] = {}
    deletions: set[str] = set()
    receipts: list[dict[str, Any]] = []
    with zipfile.ZipFile(source) as archive:
        for index, operation in enumerate(operations):
            name = str(operation.get("op", "")).lower()
            if name not in SUPPORTED_OPERATIONS:
                raise DocxReviewError(f"unsupported review operation at index {index}: {name}")
            if name == "add_comment":
                detail = _add_comment(
                    archive, replacements, additions, deletions, operation
                )
            elif name == "reply_comment":
                detail = _reply_comment(
                    archive, replacements, additions, deletions, operation
                )
            elif name == "resolve_comment":
                detail = _resolve_comment(
                    archive, replacements, additions, deletions, operation
                )
            elif name == "strip_comments":
                detail = _strip_comments(
                    archive, replacements, additions, deletions
                )
            elif name == "tracked_replace":
                detail = _tracked_replace(archive, replacements, operation)
            elif name == "add_bookmark":
                detail = _add_bookmark(archive, replacements, operation)
            elif name == "insert_field":
                detail = _insert_field(archive, replacements, operation)
            elif name == "wrap_content_control":
                detail = _wrap_content_control(archive, replacements, operation)
            elif name == "set_protection":
                detail = _set_protection(archive, replacements, operation)
            elif name == "bind_template":
                detail = _bind_template(archive, replacements, operation)
            else:
                accept = name == "accept_changes"
                changed_parts = []
                revisions = 0
                revision_parts = [
                    part
                    for part in archive.namelist()
                    if part.startswith("word/") and part.endswith(".xml")
                ]
                for part in revision_parts:
                    unsupported = _unsupported_revisions(
                        replacements.get(part, archive.read(part))
                    )
                    if unsupported:
                        raise DocxReviewError(
                            f"{name} cannot safely resolve unsupported tracked-change "
                            f"element(s) in {part}: {', '.join(unsupported)}"
                        )
                for part in revision_parts:
                    data, count = _resolve_revisions(replacements.get(part, archive.read(part)), accept)
                    if count:
                        replacements[part] = data
                        changed_parts.append(part)
                        revisions += count
                detail = {"revisions": revisions, "changedParts": changed_parts}
            receipts.append({"op": name, "detail": detail})
        changed_part_names = sorted(
            {
                name
                for name, data in replacements.items()
                if name not in archive.namelist() or archive.read(name) != data
            }
            | set(additions)
            | deletions
        )
        output.parent.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(output, "w") as destination:
            existing = set()
            for info in archive.infolist():
                existing.add(info.filename)
                if info.filename in deletions:
                    continue
                destination.writestr(info, replacements.get(info.filename, archive.read(info.filename)))
            for name, data in sorted(additions.items()):
                if name not in existing and name not in deletions:
                    destination.writestr(name, data)
    return {
        "kind": "docxReviewEdit",
        "operations": receipts,
        "changedParts": changed_part_names,
    }


def extract_comments(path: Path) -> dict[str, Any]:
    with zipfile.ZipFile(path) as archive:
        if "word/comments.xml" not in archive.namelist():
            return {"kind": "docxComments", "comments": []}
        root = ET.fromstring(archive.read("word/comments.xml"))
        extended = (
            ET.fromstring(archive.read("word/commentsExtended.xml"))
            if "word/commentsExtended.xml" in archive.namelist()
            else None
        )
        identifiers = (
            ET.fromstring(archive.read("word/commentsIds.xml"))
            if "word/commentsIds.xml" in archive.namelist()
            else None
        )
    extended_by_para = {
        item.attrib.get(_qn(W15_NS, "paraId"), "").upper(): {
            "parentParaId": item.attrib.get(_qn(W15_NS, "paraIdParent"), "").upper(),
            "resolved": item.attrib.get(_qn(W15_NS, "done"), "0") in {"1", "true", "on"},
        }
        for item in (list(extended) if extended is not None else [])
        if _local(item.tag) == "commentEx"
    }
    durable_by_para = {
        item.attrib.get(_qn(W16CID_NS, "paraId"), "").upper(): item.attrib.get(
            _qn(W16CID_NS, "durableId"), ""
        )
        for item in (list(identifiers) if identifiers is not None else [])
        if _local(item.tag) == "commentId"
    }
    comments = []
    for comment in root:
        if _local(comment.tag) != "comment":
            continue
        paragraphs = [item for item in comment.iter() if _local(item.tag) == "p"]
        para_id = (
            paragraphs[-1].attrib.get(_qn(W14_NS, "paraId"), "").upper()
            if paragraphs
            else ""
        )
        extra = extended_by_para.get(para_id, {})
        comments.append({
            "id": comment.attrib.get(_q("id"), ""),
            "author": comment.attrib.get(_q("author"), ""),
            "date": comment.attrib.get(_q("date"), ""),
            "paraId": para_id,
            "durableId": durable_by_para.get(para_id, ""),
            "parentParaId": extra.get("parentParaId", ""),
            "resolved": bool(extra.get("resolved", False)),
            "text": "".join(
                element.text or "" for element in comment.iter() if _local(element.tag) == "t"
            ),
        })
    comment_id_by_para = {
        item["paraId"]: item["id"]
        for item in comments
        if item["paraId"]
    }
    for item in comments:
        parent_para_id = str(item.pop("parentParaId", ""))
        item["parentId"] = comment_id_by_para.get(parent_para_id) if parent_para_id else None
    return {"kind": "docxComments", "comments": comments}


def main() -> int:
    parser = argparse.ArgumentParser(description="Apply or inspect DOCX review operations")
    parser.add_argument("--path", required=True)
    parser.add_argument("--out")
    parser.add_argument("--spec")
    parser.add_argument("--extract-comments", action="store_true")
    args = parser.parse_args()
    source = Path(args.path).resolve()
    try:
        if args.extract_comments:
            result = extract_comments(source)
        else:
            if not args.out or not args.spec:
                raise DocxReviewError("--out and --spec are required for edits")
            payload = json.loads(Path(args.spec).read_text(encoding="utf-8"))
            operations = payload.get("operations", payload) if isinstance(payload, dict) else payload
            if not isinstance(operations, list) or not all(isinstance(item, dict) for item in operations):
                raise DocxReviewError("operations must be an array of objects")
            result = patch_docx_reviews(source, Path(args.out).resolve(), operations)
    except (OSError, KeyError, zipfile.BadZipFile, ET.ParseError, json.JSONDecodeError, DocxReviewError) as error:
        print(f"DOCX_REVIEW_FAILED: {error}")
        return 1
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
