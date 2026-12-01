use super::*;
use crate::capability_package::{validate_capability_manifest, NEXA_CAPABILITY_MANIFEST_FILE};
use crate::portable_workspace::{open_registered_file, open_workspace_root};
use crate::workflow_authoring::WorkflowPackage;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageDescription {
    pub name: String,
    pub origin: String,
    pub description: String,
    pub diagnostics: Vec<String>,
}

pub(super) fn append_installed_skills(
    db: &Database,
    snapshot: &mut PackageHostSnapshot,
) -> Result<(), CoreError> {
    let conn = db.conn();
    let mut query = conn.prepare_cached("SELECT id,name,enabled FROM skills ORDER BY id")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let skill_id = row.get::<_, String>(0)?;
        let id = format!("installed-skill:{skill_id}");
        let enabled: bool = row.get(2)?;
        snapshot.descriptions.insert(
            id.clone(),
            PackageDescription {
                name: row.get(1)?,
                origin: "skills".into(),
                description: String::new(),
                diagnostics: vec![],
            },
        );
        snapshot.records.push(PackageHostRecord {
            version: None,
            state: if enabled {
                PackageLifecycleState::Enabled
            } else {
                PackageLifecycleState::Disabled
            },
            health: PackageHealthState::Healthy,
            dependencies: vec![],
            settings_surfaces: vec![],
            permissions: vec![],
            components: vec![PackageComponent {
                id: id.clone(),
                package_id: id.clone(),
                kind: PackageSurfaceKind::Skill,
                enabled,
            }],
            id,
        });
    }
    Ok(())
}

pub struct ScopedPackageCatalog {
    pub snapshot: PackageHostSnapshot,
    pub workflows: Vec<WorkflowPackage>,
}

/// Discover declarative workflows only for the selected project and the user
/// extension home. No package-provided path or name enters tool ownership.
pub fn scoped_package_catalog(
    db: &Database,
    home: &Path,
    project_id: Option<&str>,
) -> Result<ScopedPackageCatalog, CoreError> {
    let snapshot = database_backed_builtin_package_host_snapshot(db)
        .map_err(|e| CoreError::Internal(e.to_string()))?;
    let templates = snapshot
        .runtime_components()
        .into_iter()
        .filter(|c| c.kind == PackageSurfaceKind::Workflow)
        .map(|c| c.id.clone())
        .collect();
    let states = db
        .list_package_host_states()?
        .into_iter()
        .map(|s| (s.package_id.clone(), s))
        .collect();
    let mut catalog = ScopedPackageCatalog {
        snapshot,
        workflows: Vec::new(),
    };
    let mut scopes = vec![(
        home.to_path_buf(),
        "global".to_owned(),
        PathBuf::from("capabilities"),
    )];
    if let Some(id) = project_id {
        let project = db.get_project(id)?;
        for root in project.workspace_roots.unwrap_or_default() {
            let path = PathBuf::from(&root);
            if path.is_absolute() {
                scopes.push((
                    path,
                    format!("project-{id}"),
                    PathBuf::from(".nexa/capabilities"),
                ));
            }
        }
    }
    let mut seen = HashSet::new();
    for (root, scope, relative) in scopes {
        if !seen.insert((scope.clone(), root.clone())) {
            continue;
        }
        if let Err(e) = catalog.read_directory(&root, &relative, &scope, &templates, &states) {
            if e.kind() != ErrorKind::NotFound {
                catalog
                    .snapshot
                    .errors
                    .push(format!("{}: {e}", root.join(relative).display()));
            }
        }
    }
    Ok(catalog)
}

impl ScopedPackageCatalog {
    fn read_directory(
        &mut self,
        root: &Path,
        relative: &Path,
        scope: &str,
        templates: &HashSet<String>,
        states: &HashMap<String, PackageHostStateRecord>,
    ) -> std::io::Result<()> {
        let mut folder = open_workspace_root(root)?;
        for part in relative.components() {
            folder = cap_primitives::fs::open_dir_nofollow(&folder, Path::new(part.as_os_str()))?;
        }
        let mut names = Vec::new();
        for entry in cap_primitives::fs::read_base_dir(&folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                names.push(entry.file_name());
            }
        }
        names.sort();
        for name in names {
            let Some(slug) = name.to_str().filter(|n| valid_slug(n)) else {
                continue;
            };
            let dir = relative.join(slug);
            match read_package(root, &dir, scope, slug, templates, states) {
                Ok((record, details, recipes)) => {
                    if record.is_runtime_visible() {
                        self.workflows.extend(recipes);
                    }
                    self.snapshot
                        .descriptions
                        .insert(record.id.clone(), details);
                    self.snapshot.records.push(record);
                }
                Err(e) => self
                    .snapshot
                    .errors
                    .push(format!("{}: {e}", root.join(dir).display())),
            }
        }
        Ok(())
    }
}

fn valid_slug(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn read_declaration(root: &Path, relative: &Path) -> Result<Vec<u8>, CoreError> {
    const LIMIT: u64 = 1024 * 1024;
    let file = open_registered_file(root, relative)?;
    if !file.metadata()?.is_file() {
        return Err(CoreError::InvalidInput(
            "Expected a regular manifest file".into(),
        ));
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(CoreError::InvalidInput("Manifest exceeds 1 MiB".into()));
    }
    Ok(bytes)
}

fn read_package(
    root: &Path,
    package_dir: &Path,
    scope: &str,
    slug: &str,
    templates: &HashSet<String>,
    states: &HashMap<String, PackageHostStateRecord>,
) -> Result<(PackageHostRecord, PackageDescription, Vec<WorkflowPackage>), CoreError> {
    let bytes = read_declaration(root, &package_dir.join(NEXA_CAPABILITY_MANIFEST_FILE))?;
    let manifest: CapabilityPackageManifest =
        serde_yaml::from_slice(&bytes).map_err(|e| CoreError::InvalidInput(e.to_string()))?;
    validate_capability_manifest(&manifest)
        .map_err(|errors| CoreError::InvalidInput(errors.join(", ")))?;
    if manifest.id != slug || manifest.surface != EcosystemSurfaceKind::CapabilityPackage {
        return Err(CoreError::InvalidInput(
            "Expected a capability_package with its directory name as ID".into(),
        ));
    }
    let mut digest = blake3::Hasher::new();
    digest.update(root.as_os_str().as_encoded_bytes());
    digest.update(blake3::hash(&bytes).as_bytes());
    let mut unsupported = Vec::new();
    for (kind, names) in [
        ("tools", &manifest.tools),
        ("skills", &manifest.skills),
        ("runtime checks", &manifest.runtime_checks),
    ] {
        if !names.is_empty() {
            unsupported.push(format!("Unsupported {kind}: {}", names.join(", ")));
        }
    }
    static SURFACES: std::sync::LazyLock<std::collections::HashMap<String, serde::de::IgnoredAny>> =
        std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!("../../assets/package-settings-surfaces.json"))
                .expect("bundled settings surface registry")
        });
    for id in &manifest.settings_surfaces {
        if !SURFACES.contains_key(id) {
            unsupported.push(format!("Unknown settings surface: {id}"));
        }
    }
    let permissions = package_permissions_from_manifest(&manifest.permissions);
    for permission in &permissions {
        if permission.key != "read" {
            unsupported.push(format!("Unsupported permission: {}", permission.key));
        }
    }
    let mut recipes = Vec::new();
    let mut components = Vec::new();
    let mut seen = HashSet::new();
    for slug in &manifest.workflows {
        if !valid_slug(slug) || !seen.insert(slug) {
            return Err(CoreError::InvalidInput(
                "Workflow IDs must be unique directory names".into(),
            ));
        }
        let bytes = read_declaration(
            root,
            &package_dir
                .join("workflows")
                .join(slug)
                .join("workflow.yaml"),
        )?;
        digest.update(blake3::hash(&bytes).as_bytes());
        let mut recipe = WorkflowPackage::parse(&bytes)?;
        recipe.project_id = scope.strip_prefix("project-").map(str::to_owned);
        let available = templates.contains(&recipe.recipe.template_snapshot.id);
        components.push((slug, available));
        if available {
            recipes.push(recipe);
        }
    }
    let id = format!("cap:{scope}:{slug}:{}", digest.finalize().to_hex());
    let state = if unsupported.is_empty() {
        states
            .get(&id)
            .map_or(PackageLifecycleState::Validated, |s| s.lifecycle_state)
    } else {
        PackageLifecycleState::Blocked
    };
    let components = components
        .into_iter()
        .map(|(name, enabled)| PackageComponent {
            id: format!("{id}/workflow/{name}"),
            package_id: id.clone(),
            kind: PackageSurfaceKind::Workflow,
            enabled,
        })
        .collect();
    let record = PackageHostRecord {
        id,
        version: Some(manifest.version.to_string()),
        state,
        health: PackageHealthState::Healthy,
        dependencies: vec![],
        settings_surfaces: manifest.settings_surfaces,
        permissions,
        components,
    };
    let details = PackageDescription {
        name: manifest.name,
        origin: root.join(package_dir).display().to_string(),
        description: manifest.description,
        diagnostics: unsupported,
    };
    Ok((record, details, recipes))
}
