use super::WorkerIsolationLease;
use crate::workspace::worker::{
    invalid, path_arg,
    review::{CandidateCheck, CandidateReview},
};
use crate::{chat_worktrees::git_output, db::Database, error::CoreError, office_runtime};
use std::path::Path;

pub(in crate::workspace::worker) async fn validate(
    lease: &WorkerIsolationLease,
    db: &Database,
    review: &mut Option<CandidateReview>,
) -> Result<(), CoreError> {
    // Read IDs and modes from the staged tree. Deleted files have no candidate
    // package to validate. A rename is a removal and addition at its new path.
    let raw = lease
        .command_bytes(&[
            "diff",
            "--cached",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "--diff-filter=AMT",
            "-z",
            &lease.baseline,
            "--",
        ])
        .await?;
    let mut fields = raw.split(|byte| *byte == 0);
    let mut packages = Vec::new();
    while let Some(header) = fields.next().filter(|value| !value.is_empty()) {
        let path = fields
            .next()
            .ok_or_else(|| invalid("Invalid staged Office path"))?;
        let Some(dot) = path.iter().rposition(|byte| *byte == b'.') else {
            continue;
        };
        let suffix = &path[dot + 1..];
        if ![b"docx", b"xlsx", b"pptx"]
            .iter()
            .any(|ext| suffix.eq_ignore_ascii_case(*ext))
        {
            continue;
        }
        let path = std::str::from_utf8(path)
            .map_err(|_| invalid("Office validation needs a UTF-8 candidate path"))?
            .to_owned();
        let parts = std::str::from_utf8(header)
            .map_err(|_| invalid("Invalid staged Git metadata"))?
            .split_ascii_whitespace()
            .collect::<Vec<_>>();
        let [_, mode, _, oid, _] = &parts[..] else {
            return Err(invalid("Invalid staged Git record"));
        };
        packages.push((
            path,
            String::from_utf8_lossy(suffix).to_ascii_lowercase(),
            mode.to_string(),
            oid.to_string(),
        ));
    }
    if packages.is_empty() {
        return Ok(());
    }
    let data = db
        .db_path()
        .and_then(Path::parent)
        .ok_or_else(|| invalid("Office validation needs a saved database"))?;
    let private = tempfile::tempdir_in(lease.admin.path())?;
    let repo = lease.admin.path().join("repo");
    let mut files = Vec::new();
    let mut checks = Vec::new();
    for (index, (path, extension, mode, oid)) in packages.into_iter().enumerate() {
        let gate = format!("OOXML · {path}");
        let mut check = CandidateCheck {
            tool: "OOXML".into(),
            gates: vec![gate],
            status: "failed".into(),
            detail: None,
            duration_ms: None,
        };
        if matches!(mode.as_str(), "100644" | "100755") {
            let file = format!("candidate-{index}.{extension}");
            let output = std::fs::File::create_new(private.path().join(&file))?;
            git_output(
                lease.admin.path(),
                &["--git-dir", path_arg(&repo)?, "cat-file", "blob", &oid],
                None,
                Some(output),
            )
            .await?;
            files.push((checks.len(), file));
        } else {
            check.detail = Some("An Office candidate must be a regular file.".into());
        }
        checks.push(check);
    }
    let names = files
        .iter()
        .map(|(_, name)| name.clone())
        .collect::<Vec<_>>();
    if !names.is_empty() {
        match office_runtime::validate_candidate_packages(data, private.path(), &names).await {
            Ok(results) => {
                for ((index, _), result) in files.into_iter().zip(results) {
                    let check = &mut checks[index];
                    check.status = if result.passed { "completed" } else { "failed" }.into();
                    check.duration_ms = Some(result.duration_ms);
                    check.detail = (!result.detail.is_empty()).then_some(result.detail);
                }
            }
            Err(error) => {
                for (index, _) in files {
                    checks[index].status = "unavailable".into();
                    checks[index].detail = Some(error.to_string());
                }
            }
        }
    }
    let record = review.get_or_insert_with(|| CandidateReview {
        duration_ms: lease.started_at.elapsed().as_millis() as u64,
        ..Default::default()
    });
    record
        .required_checks
        .extend(checks.iter().flat_map(|check| check.gates.iter().cloned()));
    record.checks.extend(checks);
    Ok(())
}
