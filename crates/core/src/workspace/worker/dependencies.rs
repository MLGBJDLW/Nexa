use super::*;
use std::collections::HashSet;
use uuid::Uuid;

/// Read the host-owned candidate graph in dependency order. A shared ancestor
/// is incorporated once, even when multiple gates refer to it.
pub(super) fn ordered(
    base: &Path,
    conversation: &str,
    source: &Path,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, WorkerCandidate)>, CoreError> {
    enum Step {
        Visit(Uuid),
        Complete(Uuid, Box<WorkerCandidate>),
    }
    let mut stack: Vec<_> = ids.iter().rev().copied().map(Step::Visit).collect();
    let mut visiting = HashSet::new();
    let mut finished = HashSet::new();
    let mut ordered = Vec::new();
    while let Some(step) = stack.pop() {
        match step {
            Step::Visit(id) => {
                if finished.contains(&id) {
                    continue;
                }
                if !visiting.insert(id) {
                    return Err(invalid(format!("Cyclic candidate prerequisite {id}")));
                }
                let path = base.join(id.to_string()).join("record.json");
                let bytes = std::fs::read(path)
                    .map_err(|error| invalid(format!("Cannot load prerequisite {id}: {error}")))?;
                let candidate: WorkerCandidate = serde_json::from_slice(&bytes)?;
                if candidate.id != id.to_string()
                    || candidate.conversation_id != conversation
                    || candidate.source != source
                {
                    return Err(invalid(format!(
                        "Prerequisite {id} belongs to a different workspace or conversation"
                    )));
                }
                let parents = candidate.prerequisite_ids.clone();
                stack.push(Step::Complete(id, Box::new(candidate)));
                stack.extend(parents.into_iter().rev().map(Step::Visit));
            }
            Step::Complete(id, candidate) => {
                visiting.remove(&id);
                finished.insert(id);
                ordered.push((id, *candidate));
            }
        }
    }
    Ok(ordered)
}

impl WorkerIsolationLease {
    pub async fn prepare_with_dependencies(
        db: &Database,
        mode: WorkerIsolationMode,
        workspace: &Workspace,
        files: &[String],
        conversation: &str,
        ids: &[Uuid],
    ) -> Result<Self, CoreError> {
        if ids.is_empty() {
            return Self::prepare(db, mode, workspace, files).await;
        }
        // Snapshot the source and dependency statuses together with promotion.
        // Accepted patches are already part of the current source. Applying a
        // second time would lose subsequent edits or reject a valid checkout.
        let _decision = DECISIONS.read().await;
        let source = primary_root(workspace)?;
        let base = storage(db, conversation)?;
        let ordered = ordered(&base, conversation, &source, ids)?;
        for (id, candidate) in &ordered {
            if !matches!(candidate.status.as_str(), "ready" | "accepted") {
                return Err(invalid(format!(
                    "Prerequisite {id} is {}",
                    candidate.status
                )));
            }
        }
        let mut staged_files = Vec::new();
        if mode == WorkerIsolationMode::ArtifactStaging {
            // These are the original file versions needed by the patches. A
            // dependency may create a requested input that is absent on disk.
            let mut affected = std::collections::BTreeSet::new();
            for (_, candidate) in &ordered {
                let paths = candidate
                    .affected_paths
                    .as_ref()
                    .ok_or_else(|| invalid("Cannot stage prerequisite files with unknown paths"))?;
                affected.extend(paths.iter().cloned());
            }
            for path in files {
                if !affected.contains(path) {
                    staged_files.push(path.clone());
                }
            }
            for path in affected {
                let original = source.join(relative(&path)?);
                match std::fs::symlink_metadata(original) {
                    Ok(metadata) if metadata.is_dir() => {}
                    Ok(_) => staged_files.push(path),
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                        ) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        let mut lease = Self::snapshot(db, mode, workspace, &staged_files).await?;
        for (id, candidate) in ordered {
            if candidate.status == "ready" {
                let patch = base.join(id.to_string()).join("candidate.patch");
                lease
                    .command(&[
                        "apply",
                        "--binary",
                        "--index",
                        "--whitespace=nowarn",
                        "--",
                        path_arg(&patch)?,
                    ])
                    .await
                    .map_err(|error| {
                        invalid(format!(
                            "Prerequisite {id} conflicts with the private checkout: {error}"
                        ))
                    })?;
            }
            lease.prerequisite_ids.push(id);
        }
        lease.baseline = lease.command(&["write-tree"]).await?;
        Ok(lease)
    }
}
