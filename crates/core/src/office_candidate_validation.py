import json
import sys
import time
from pathlib import Path

sys.path.insert(0, sys.argv[1])
from office_artifact_runtime import validate_ooxml_package

results = []
for name in json.load(sys.stdin):
    started = time.monotonic()
    try:
        report = validate_ooxml_package(Path(name))
        passed = report.status in ("pass", "warn")
        issues = (report.errors or report.warnings)[:3]
        detail = " · ".join(f"{issue.code} {issue.message[:160]}" for issue in issues)
    except Exception as error:
        passed = False
        detail = str(error)[:320]
    results.append(dict(passed=passed, detail=detail, duration_ms=int((time.monotonic() - started) * 1000)))
print(json.dumps(results))
