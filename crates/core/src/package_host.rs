//! Package Host lifecycle contract.
//!
//! The Package Host decides which package-owned capabilities, connectors,
//! skills, workflows, and future native plugins are available to a runtime
//! session. Host surfaces should consume assembled registries, not rediscover
//! package state independently.

use std::collections::{HashMap, HashSet};

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::capability_package::{CapabilityPackageManifest, CapabilityPackagePermissions};
use crate::db::Database;
use crate::ecosystem::EcosystemSurfaceKind;
use crate::error::CoreError;
use crate::plugins::{capability_tool_declaration_matches, is_mcp_tool_name};
use crate::tools::{default_tool_registry, ToolRegistry};

mod declarations;
pub use declarations::{scoped_package_catalog, PackageDescription};

pub const PACKAGE_HOST_CONTRACT_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageSurfaceKind {
    Capability,
    Connector,
    Skill,
    Workflow,
    NativePlugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageLifecycleState {
    Discovered,
    Validated,
    Enabled,
    Disabled,
    Unhealthy,
    Blocked,
}

impl PackageLifecycleState {
    pub fn is_runtime_visible(self) -> bool {
        matches!(self, Self::Enabled)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Validated => "validated",
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::Unhealthy => "unhealthy",
            Self::Blocked => "blocked",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        match value.trim() {
            "discovered" => Some(Self::Discovered),
            "validated" => Some(Self::Validated),
            "enabled" => Some(Self::Enabled),
            "disabled" => Some(Self::Disabled),
            "unhealthy" => Some(Self::Unhealthy),
            "blocked" => Some(Self::Blocked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageHealthState {
    Healthy,
    Warning,
    Unhealthy,
}

impl PackageHealthState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Warning => "warning",
            Self::Unhealthy => "unhealthy",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        match value.trim() {
            "healthy" => Some(Self::Healthy),
            "warning" => Some(Self::Warning),
            "unhealthy" => Some(Self::Unhealthy),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackagePermission {
    pub key: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageComponent {
    pub id: String,
    pub package_id: String,
    pub kind: PackageSurfaceKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageHostRecord {
    pub id: String,
    #[serde(default)]
    pub version: Option<String>,
    pub state: PackageLifecycleState,
    pub health: PackageHealthState,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings_surfaces: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<PackagePermission>,
    #[serde(default)]
    pub components: Vec<PackageComponent>,
}

impl PackageHostRecord {
    pub fn is_runtime_visible(&self) -> bool {
        self.state.is_runtime_visible() && self.health != PackageHealthState::Unhealthy
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageHostSnapshot {
    pub version: u16,
    #[serde(default)]
    pub records: Vec<PackageHostRecord>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub descriptions: std::collections::BTreeMap<String, PackageDescription>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageHostStateRecord {
    pub package_id: String,
    pub lifecycle_state: PackageLifecycleState,
    pub health_state: PackageHealthState,
    pub updated_at: String,
}

impl PackageHostSnapshot {
    pub fn new(records: Vec<PackageHostRecord>) -> Self {
        Self {
            version: PACKAGE_HOST_CONTRACT_VERSION,
            records,
            descriptions: Default::default(),
            errors: Vec::new(),
        }
    }

    pub fn runtime_components(&self) -> Vec<&PackageComponent> {
        self.records
            .iter()
            .filter(|record| record.is_runtime_visible())
            .flat_map(|record| record.components.iter())
            .filter(|component| component.enabled)
            .collect()
    }

    pub fn validate(&self) -> Result<(), PackageHostContractError> {
        if self.version != PACKAGE_HOST_CONTRACT_VERSION {
            return Err(PackageHostContractError::UnsupportedVersion {
                version: self.version,
            });
        }

        let mut package_ids = HashSet::new();
        let mut component_ids = HashSet::new();
        for record in &self.records {
            if !package_ids.insert(record.id.clone()) {
                return Err(PackageHostContractError::DuplicatePackage {
                    package_id: record.id.clone(),
                });
            }
            for component in &record.components {
                if component.package_id != record.id {
                    return Err(PackageHostContractError::ComponentPackageMismatch {
                        package_id: record.id.clone(),
                        component_id: component.id.clone(),
                    });
                }
                if !component_ids.insert((component.kind, component.id.clone())) {
                    return Err(PackageHostContractError::DuplicateComponent {
                        component_id: component.id.clone(),
                    });
                }
            }
        }

        for record in &self.records {
            for dependency in &record.dependencies {
                if !package_ids.contains(dependency) {
                    return Err(PackageHostContractError::MissingDependency {
                        package_id: record.id.clone(),
                        dependency_id: dependency.clone(),
                    });
                }
            }
        }

        Ok(())
    }
}

pub trait PackageHost: Send + Sync {
    fn snapshot(&self) -> Result<PackageHostSnapshot, PackageHostContractError>;

    fn runtime_package_context(
        &self,
    ) -> Result<crate::runtime::RuntimePackageContext, PackageHostContractError> {
        let snapshot = self.snapshot()?;
        Ok(crate::runtime::RuntimePackageContext::from_package_host_snapshot(&snapshot))
    }
}

/// Fully assembled runtime capabilities for one Package Host snapshot.
///
/// The registry and its ownership map are produced together so callers cannot
/// instantiate tools and apply package policy as unrelated steps.
pub struct RuntimeCapabilitySet {
    pub tools: ToolRegistry,
    pub package_context: crate::runtime::RuntimePackageContext,
    pub tool_owners: HashMap<String, String>,
    pub excluded_tools: Vec<String>,
    /// Unknown declarations are never present in the executable registry.
    pub quarantined_tools: Vec<String>,
}

/// The single package-aware entry point for constructing runtime tools.
pub struct PackageRuntimeAssembler {
    snapshot: PackageHostSnapshot,
}

impl PackageRuntimeAssembler {
    pub fn from_host(host: &impl PackageHost) -> Result<Self, PackageHostContractError> {
        Self::new(host.snapshot()?)
    }

    pub fn database_builtin(db: &Database) -> Result<Self, PackageHostContractError> {
        Self::from_host(&DatabasePackageHost::builtin(db))
    }

    pub fn new(snapshot: PackageHostSnapshot) -> Result<Self, PackageHostContractError> {
        snapshot.validate()?;
        Ok(Self { snapshot })
    }

    pub fn snapshot(&self) -> &PackageHostSnapshot {
        &self.snapshot
    }

    pub fn builtin_tool_registry(&self) -> ToolRegistry {
        default_tool_registry()
    }

    pub fn assemble_builtin_capabilities(
        &self,
    ) -> Result<RuntimeCapabilitySet, PackageHostContractError> {
        self.assemble_tool_registry(self.builtin_tool_registry())
    }

    pub fn assemble_tool_registry(
        &self,
        registry: ToolRegistry,
    ) -> Result<RuntimeCapabilitySet, PackageHostContractError> {
        let capabilities = self.assemble_available_tool_registry(registry);
        if let Some(tool_name) = capabilities.quarantined_tools.first() {
            return Err(PackageHostContractError::UnownedRuntimeTool {
                tool_name: tool_name.clone(),
            });
        }
        Ok(capabilities)
    }

    /// A valid host snapshot can isolate an undeclared extension without
    /// discarding independently authorized tools. Package and component gates
    /// still apply to every retained tool; invalid snapshots never reach here.
    pub fn assemble_available_tool_registry(&self, registry: ToolRegistry) -> RuntimeCapabilitySet {
        let mut allowed_names = Vec::new();
        let mut excluded_tools = Vec::new();
        let mut tool_owners = HashMap::new();
        let mut quarantined_tools = Vec::new();

        for tool_name in registry.tool_names() {
            let ownership_selector = registry
                .get(&tool_name)
                .map(|tool| tool.ownership_selector())
                .unwrap_or(&tool_name);
            let Some(owner) = self.tool_owner(ownership_selector) else {
                quarantined_tools.push(tool_name);
                continue;
            };
            tool_owners.insert(tool_name.clone(), owner.id.clone());
            if self.tool_is_runtime_visible(owner, ownership_selector) {
                allowed_names.push(tool_name);
            } else {
                excluded_tools.push(tool_name);
            }
        }

        RuntimeCapabilitySet {
            tools: registry.filtered(&allowed_names),
            package_context: crate::runtime::RuntimePackageContext::from_package_host_snapshot(
                &self.snapshot,
            ),
            tool_owners,
            excluded_tools,
            quarantined_tools,
        }
    }

    pub fn visible_tool_names(
        &self,
        names: Vec<String>,
    ) -> Result<Vec<String>, PackageHostContractError> {
        let mut visible = Vec::new();
        for name in names {
            let owner = self.tool_owner(&name).ok_or_else(|| {
                PackageHostContractError::UnownedRuntimeTool {
                    tool_name: name.clone(),
                }
            })?;
            if self.tool_is_runtime_visible(owner, &name) {
                visible.push(name);
            }
        }
        Ok(visible)
    }

    fn tool_owner(&self, tool_name: &str) -> Option<&PackageHostRecord> {
        self.snapshot
            .records
            .iter()
            .find(|record| {
                record.components.iter().any(|component| {
                    component.kind == PackageSurfaceKind::Capability
                        && capability_tool_declaration_matches(&component.id, tool_name)
                })
            })
            .or_else(|| {
                self.snapshot
                    .records
                    .iter()
                    .find(|record| record.id == "mcp-connectors" && is_mcp_tool_name(tool_name))
            })
    }

    fn tool_is_runtime_visible(&self, owner: &PackageHostRecord, tool_name: &str) -> bool {
        owner.is_runtime_visible()
            && self.owner_exposes_tool(owner, tool_name)
            // A specialized connector package still depends on the MCP host.
            && (!is_mcp_tool_name(tool_name)
                || self.snapshot.records.iter().any(|record| {
                    record.id == "mcp-connectors" && record.is_runtime_visible()
                }))
    }

    fn owner_exposes_tool(&self, owner: &PackageHostRecord, tool_name: &str) -> bool {
        owner.components.iter().any(|component| {
            component.kind == PackageSurfaceKind::Capability
                && capability_tool_declaration_matches(&component.id, tool_name)
                && component.enabled
        }) || (owner.id == "mcp-connectors" && is_mcp_tool_name(tool_name))
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct BuiltinPackageHost;

impl PackageHost for BuiltinPackageHost {
    fn snapshot(&self) -> Result<PackageHostSnapshot, PackageHostContractError> {
        static BUILTINS: std::sync::LazyLock<
            Result<PackageHostSnapshot, PackageHostContractError>,
        > = std::sync::LazyLock::new(|| {
            let manifests = crate::ecosystem::builtin_ecosystem_manifests();
            let snapshot = package_host_snapshot_from_manifests(&manifests);
            snapshot.validate()?;
            Ok(snapshot)
        });
        BUILTINS.clone()
    }
}

pub struct DatabasePackageHost<'a, H = BuiltinPackageHost> {
    db: &'a Database,
    base: H,
}

impl<'a> DatabasePackageHost<'a, BuiltinPackageHost> {
    pub fn builtin(db: &'a Database) -> Self {
        Self {
            db,
            base: BuiltinPackageHost,
        }
    }
}

impl<'a, H> DatabasePackageHost<'a, H> {
    pub fn new(db: &'a Database, base: H) -> Self {
        Self { db, base }
    }
}

impl<H> PackageHost for DatabasePackageHost<'_, H>
where
    H: PackageHost,
{
    fn snapshot(&self) -> Result<PackageHostSnapshot, PackageHostContractError> {
        let mut snapshot = self.base.snapshot()?;
        let states = self.db.list_package_host_states().map_err(|err| {
            PackageHostContractError::StateStore {
                message: err.to_string(),
            }
        })?;
        apply_package_host_state(&mut snapshot, &states);
        declarations::append_installed_skills(self.db, &mut snapshot).map_err(|e| {
            PackageHostContractError::StateStore {
                message: e.to_string(),
            }
        })?;
        let skill_preferences = self.db.builtin_skill_preferences().map_err(|err| {
            PackageHostContractError::StateStore {
                message: err.to_string(),
            }
        })?;
        for component in snapshot
            .records
            .iter_mut()
            .flat_map(|record| &mut record.components)
        {
            if component.package_id == crate::skills::package::BUILTIN_SKILLS_PACKAGE_ID
                && component.kind == PackageSurfaceKind::Skill
            {
                let id = format!("builtin-{}", component.id.trim_start_matches("builtin-"));
                component.enabled &= skill_preferences.get(&id).copied().unwrap_or(true);
            }
        }
        snapshot.validate()?;
        Ok(snapshot)
    }
}

pub fn builtin_package_host_snapshot() -> Result<PackageHostSnapshot, PackageHostContractError> {
    BuiltinPackageHost.snapshot()
}

pub fn builtin_runtime_package_context(
) -> Result<crate::runtime::RuntimePackageContext, PackageHostContractError> {
    BuiltinPackageHost.runtime_package_context()
}

pub fn database_backed_builtin_package_host_snapshot(
    db: &Database,
) -> Result<PackageHostSnapshot, PackageHostContractError> {
    DatabasePackageHost::builtin(db).snapshot()
}

pub fn database_backed_builtin_runtime_package_context(
    db: &Database,
) -> Result<crate::runtime::RuntimePackageContext, PackageHostContractError> {
    DatabasePackageHost::builtin(db).runtime_package_context()
}

pub fn apply_package_host_state(
    snapshot: &mut PackageHostSnapshot,
    states: &[PackageHostStateRecord],
) {
    let states = states
        .iter()
        .map(|state| (state.package_id.as_str(), state))
        .collect::<HashMap<_, _>>();
    for record in &mut snapshot.records {
        if let Some(state) = states.get(record.id.as_str()) {
            record.state = state.lifecycle_state;
            record.health = state.health_state;
        }
    }
}

pub fn package_host_snapshot_from_manifests(
    manifests: &[CapabilityPackageManifest],
) -> PackageHostSnapshot {
    let mut records = manifests
        .iter()
        .map(package_host_record_from_manifest)
        .collect::<Vec<_>>();
    records.sort_by(|a, b| a.id.cmp(&b.id));
    PackageHostSnapshot::new(records)
}

fn package_host_record_from_manifest(manifest: &CapabilityPackageManifest) -> PackageHostRecord {
    PackageHostRecord {
        id: manifest.id.clone(),
        version: Some(manifest.version.to_string()),
        state: PackageLifecycleState::Enabled,
        health: PackageHealthState::Healthy,
        dependencies: Vec::new(),
        settings_surfaces: manifest.settings_surfaces.clone(),
        permissions: package_permissions_from_manifest(&manifest.permissions),
        components: package_components_from_manifest(manifest),
    }
}

fn package_permissions_from_manifest(
    permissions: &CapabilityPackagePermissions,
) -> Vec<PackagePermission> {
    [
        ("read", permissions.read),
        ("write", permissions.write),
        ("execute", permissions.execute),
        ("network", permissions.network),
        ("native_code", permissions.native_code),
    ]
    .into_iter()
    .filter(|(_, enabled)| *enabled)
    .map(|(key, _)| PackagePermission {
        key: key.to_string(),
        description: format!("Package requests {key} permission"),
    })
    .collect()
}

fn package_components_from_manifest(manifest: &CapabilityPackageManifest) -> Vec<PackageComponent> {
    let mut components = Vec::new();
    let package_surface = package_surface_kind_from_manifest(manifest.surface);
    if package_surface != PackageSurfaceKind::Capability {
        components.push(PackageComponent {
            id: manifest.id.clone(),
            package_id: manifest.id.clone(),
            kind: package_surface,
            enabled: true,
        });
    }
    components.extend(
        manifest
            .tools
            .iter()
            .map(|id| package_component(id, &manifest.id, PackageSurfaceKind::Capability)),
    );
    components.extend(
        manifest
            .skills
            .iter()
            .map(|id| package_component(id, &manifest.id, PackageSurfaceKind::Skill)),
    );
    components.extend(
        manifest
            .workflows
            .iter()
            .map(|id| package_component(id, &manifest.id, PackageSurfaceKind::Workflow)),
    );
    if components.is_empty() {
        components.push(PackageComponent {
            id: manifest.id.clone(),
            package_id: manifest.id.clone(),
            kind: package_surface,
            enabled: true,
        });
    }
    components
}

impl Database {
    pub fn upsert_package_host_state(
        &self,
        package_id: &str,
        lifecycle_state: PackageLifecycleState,
        health_state: PackageHealthState,
    ) -> Result<PackageHostStateRecord, CoreError> {
        let package_id = package_id.trim();
        if package_id.is_empty() {
            return Err(CoreError::InvalidInput(
                "package_id must not be empty".to_string(),
            ));
        }

        let conn = self.conn();
        conn.execute(
            "INSERT INTO package_host_state
             (package_id, lifecycle_state, health_state, updated_at)
             VALUES (?1, ?2, ?3, datetime('now'))
             ON CONFLICT(package_id) DO UPDATE SET
                lifecycle_state = excluded.lifecycle_state,
                health_state = excluded.health_state,
                updated_at = datetime('now')",
            rusqlite::params![package_id, lifecycle_state.as_str(), health_state.as_str()],
        )?;
        drop(conn);
        self.get_package_host_state(package_id)?
            .ok_or_else(|| CoreError::NotFound(format!("Package host state {package_id}")))
    }

    pub fn set_package_host_package_enabled(
        &self,
        package_id: &str,
        enabled: bool,
    ) -> Result<PackageHostStateRecord, CoreError> {
        if let Some(id) = package_id.strip_prefix("installed-skill:") {
            let conn = self.conn();
            return conn
                .query_row("UPDATE skills SET enabled=?2,updated_at=datetime('now') WHERE id=?1 RETURNING updated_at", rusqlite::params![id, enabled], |r| {
                    Ok(PackageHostStateRecord {
                        package_id: package_id.to_owned(),
                        lifecycle_state: if enabled {
                            PackageLifecycleState::Enabled
                        } else {
                            PackageLifecycleState::Disabled
                        },
                        health_state: PackageHealthState::Healthy,
                        updated_at: r.get(0)?,
                    })
                })
                .optional()?.ok_or_else(||CoreError::NotFound(format!("Skill {id}")));
        }
        let existing = self.get_package_host_state(package_id)?;
        let health_state = existing
            .as_ref()
            .map(|state| state.health_state)
            .unwrap_or(PackageHealthState::Healthy);
        let lifecycle_state = match (enabled, health_state) {
            (false, _) => PackageLifecycleState::Disabled,
            (true, PackageHealthState::Unhealthy) => PackageLifecycleState::Unhealthy,
            (true, _) => PackageLifecycleState::Enabled,
        };
        self.upsert_package_host_state(package_id, lifecycle_state, health_state)
    }

    pub fn set_package_host_package_health(
        &self,
        package_id: &str,
        health_state: PackageHealthState,
    ) -> Result<PackageHostStateRecord, CoreError> {
        if package_id.starts_with("installed-skill:") || package_id.starts_with("cap:") {
            return Err(CoreError::InvalidInput(
                "Health is determined by the installed declaration".into(),
            ));
        }
        let existing = self.get_package_host_state(package_id)?;
        let lifecycle_state = match (
            existing.as_ref().map(|state| state.lifecycle_state),
            health_state,
        ) {
            (Some(PackageLifecycleState::Disabled), _) => PackageLifecycleState::Disabled,
            (Some(PackageLifecycleState::Blocked), _) => PackageLifecycleState::Blocked,
            (_, PackageHealthState::Unhealthy) => PackageLifecycleState::Unhealthy,
            (Some(PackageLifecycleState::Unhealthy), _) => PackageLifecycleState::Enabled,
            (Some(state), _) => state,
            (None, _) => PackageLifecycleState::Enabled,
        };
        self.upsert_package_host_state(package_id, lifecycle_state, health_state)
    }

    pub fn get_package_host_state(
        &self,
        package_id: &str,
    ) -> Result<Option<PackageHostStateRecord>, CoreError> {
        let conn = self.conn();
        conn.query_row(
            "SELECT package_id, lifecycle_state, health_state, updated_at
             FROM package_host_state
             WHERE package_id = ?1",
            rusqlite::params![package_id.trim()],
            package_host_state_from_row,
        )
        .optional()
        .map_err(CoreError::Database)
    }

    pub fn list_package_host_states(&self) -> Result<Vec<PackageHostStateRecord>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT package_id, lifecycle_state, health_state, updated_at
             FROM package_host_state
             ORDER BY package_id",
        )?;
        let rows = stmt.query_map([], package_host_state_from_row)?;
        let mut states = Vec::new();
        for row in rows {
            states.push(row?);
        }
        Ok(states)
    }
}

fn package_host_state_from_row(
    row: &rusqlite::Row<'_>,
) -> Result<PackageHostStateRecord, rusqlite::Error> {
    let lifecycle_wire = row.get::<_, String>(1)?;
    let health_wire = row.get::<_, String>(2)?;
    let lifecycle_state = PackageLifecycleState::from_wire(&lifecycle_wire).ok_or_else(|| {
        rusqlite::Error::InvalidColumnType(
            1,
            "lifecycle_state".to_string(),
            rusqlite::types::Type::Text,
        )
    })?;
    let health_state = PackageHealthState::from_wire(&health_wire).ok_or_else(|| {
        rusqlite::Error::InvalidColumnType(
            2,
            "health_state".to_string(),
            rusqlite::types::Type::Text,
        )
    })?;
    Ok(PackageHostStateRecord {
        package_id: row.get(0)?,
        lifecycle_state,
        health_state,
        updated_at: row.get(3)?,
    })
}

fn package_component(id: &str, package_id: &str, kind: PackageSurfaceKind) -> PackageComponent {
    PackageComponent {
        id: id.to_string(),
        package_id: package_id.to_string(),
        kind,
        enabled: true,
    }
}

fn package_surface_kind_from_manifest(surface: EcosystemSurfaceKind) -> PackageSurfaceKind {
    match surface {
        EcosystemSurfaceKind::Connector => PackageSurfaceKind::Connector,
        EcosystemSurfaceKind::SkillPackage => PackageSurfaceKind::Skill,
        EcosystemSurfaceKind::WorkflowPackage => PackageSurfaceKind::Workflow,
        EcosystemSurfaceKind::NativePlugin => PackageSurfaceKind::NativePlugin,
        EcosystemSurfaceKind::CorePlatform
        | EcosystemSurfaceKind::CapabilityPackage
        | EcosystemSurfaceKind::Adapter
        | EcosystemSurfaceKind::HostSurface => PackageSurfaceKind::Capability,
    }
}

#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum PackageHostContractError {
    #[error("unsupported package host contract version {version}")]
    UnsupportedVersion { version: u16 },
    #[error("duplicate package id {package_id}")]
    DuplicatePackage { package_id: String },
    #[error("duplicate component id {component_id}")]
    DuplicateComponent { component_id: String },
    #[error("component {component_id} does not belong to package {package_id}")]
    ComponentPackageMismatch {
        package_id: String,
        component_id: String,
    },
    #[error("package {package_id} depends on missing package {dependency_id}")]
    MissingDependency {
        package_id: String,
        dependency_id: String,
    },
    #[error("runtime tool {tool_name} has no package owner")]
    UnownedRuntimeTool { tool_name: String },
    #[error("package host state store error: {message}")]
    StateStore { message: String },
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_skill_state_has_one_owner() {
        let db = Database::open_memory().unwrap();
        let skill = db
            .save_skill(&crate::skills::SaveSkillInput {
                id: None,
                name: "test-instructions".into(),
                description: "Fixture".into(),
                content: "Use the requested format.".into(),
                enabled: true,
                resource_bundle: vec![],
            })
            .unwrap();
        let id = format!("installed-skill:{}", skill.id);
        let state = || {
            DatabasePackageHost::builtin(&db)
                .snapshot()
                .unwrap()
                .records
                .into_iter()
                .find(|r| r.id == id)
                .unwrap()
                .state
        };
        assert_eq!(state(), PackageLifecycleState::Enabled);
        db.set_package_host_package_enabled(&id, false).unwrap();
        assert!(db.get_enabled_skills().unwrap().is_empty());
        db.toggle_skill(&skill.id, true).unwrap();
        assert_eq!(state(), PackageLifecycleState::Enabled);
        assert!(db.get_package_host_state(&id).unwrap().is_none());
    }

    fn component(id: &str, package_id: &str, kind: PackageSurfaceKind) -> PackageComponent {
        PackageComponent {
            id: id.to_string(),
            package_id: package_id.to_string(),
            kind,
            enabled: true,
        }
    }

    #[test]
    fn disabled_packages_disappear_from_runtime_components() {
        let snapshot = PackageHostSnapshot::new(vec![
            PackageHostRecord {
                id: "pkg-enabled".to_string(),
                version: Some("1.0.0".to_string()),
                state: PackageLifecycleState::Enabled,
                health: PackageHealthState::Healthy,
                dependencies: Vec::new(),
                settings_surfaces: Vec::new(),
                permissions: Vec::new(),
                components: vec![component(
                    "skill-a",
                    "pkg-enabled",
                    PackageSurfaceKind::Skill,
                )],
            },
            PackageHostRecord {
                id: "pkg-disabled".to_string(),
                version: Some("1.0.0".to_string()),
                state: PackageLifecycleState::Disabled,
                health: PackageHealthState::Healthy,
                dependencies: Vec::new(),
                settings_surfaces: Vec::new(),
                permissions: Vec::new(),
                components: vec![component(
                    "workflow-b",
                    "pkg-disabled",
                    PackageSurfaceKind::Workflow,
                )],
            },
        ]);

        snapshot.validate().unwrap();
        let components = snapshot.runtime_components();

        assert_eq!(components.len(), 1);
        assert_eq!(components[0].id, "skill-a");
    }

    #[test]
    fn unhealthy_packages_disappear_from_runtime_components() {
        let snapshot = PackageHostSnapshot::new(vec![PackageHostRecord {
            id: "pkg-unhealthy".to_string(),
            version: Some("1.0.0".to_string()),
            state: PackageLifecycleState::Enabled,
            health: PackageHealthState::Unhealthy,
            dependencies: Vec::new(),
            settings_surfaces: Vec::new(),
            permissions: Vec::new(),
            components: vec![component(
                "workflow-b",
                "pkg-unhealthy",
                PackageSurfaceKind::Workflow,
            )],
        }]);

        snapshot.validate().unwrap();

        assert!(snapshot.runtime_components().is_empty());
    }

    #[test]
    fn validation_rejects_missing_dependencies() {
        let snapshot = PackageHostSnapshot::new(vec![PackageHostRecord {
            id: "pkg-a".to_string(),
            version: None,
            state: PackageLifecycleState::Enabled,
            health: PackageHealthState::Healthy,
            dependencies: vec!["missing".to_string()],
            settings_surfaces: Vec::new(),
            permissions: Vec::new(),
            components: Vec::new(),
        }]);

        assert_eq!(
            snapshot.validate().unwrap_err(),
            PackageHostContractError::MissingDependency {
                package_id: "pkg-a".to_string(),
                dependency_id: "missing".to_string()
            }
        );
    }

    #[test]
    fn runtime_assembler_assigns_every_builtin_tool_to_one_package() {
        let assembler = PackageRuntimeAssembler::from_host(&BuiltinPackageHost)
            .expect("builtin package snapshot");
        let registry = assembler.builtin_tool_registry();
        let expected_count = registry.tool_names().len();

        let capabilities = assembler
            .assemble_tool_registry(registry)
            .expect("builtin tools must all have package owners");

        assert_eq!(capabilities.tool_owners.len(), expected_count);
        assert_eq!(
            capabilities.tools.tool_names().len() + capabilities.excluded_tools.len(),
            expected_count
        );
    }

    #[test]
    fn runtime_assembler_rejects_unowned_dynamic_tools() {
        let assembler = PackageRuntimeAssembler::from_host(&BuiltinPackageHost)
            .expect("builtin package snapshot");

        assert_eq!(
            assembler
                .visible_tool_names(vec!["unowned_tool".to_string()])
                .unwrap_err(),
            PackageHostContractError::UnownedRuntimeTool {
                tool_name: "unowned_tool".to_string(),
            }
        );
    }

    #[test]
    fn runtime_assembler_keeps_builtin_tools_when_desktop_registers_video() {
        use crate::{
            db_executor::DatabaseExecutor, media_generation::MediaGenerationRuntime,
            tools::video_generation_tool::GenerateVideoTool,
        };
        let db = Database::open_memory().unwrap();
        let runtime = MediaGenerationRuntime::new(DatabaseExecutor::new(db.clone(), 4).unwrap());
        for enabled in [true, false] {
            db.set_package_host_package_enabled("video-generation", enabled)
                .unwrap();
            let assembler = PackageRuntimeAssembler::database_builtin(&db).unwrap();
            let mut registry = assembler.builtin_tool_registry();
            let builtin_names = registry.tool_names();
            registry.register(Box::new(GenerateVideoTool(runtime.clone())));
            assembler
                .assemble_tool_registry(registry.clone())
                .expect("desktop video must not invalidate the entire tool registry");
            registry.register(Box::new(NamedConnectorTool("undeclared_extension")));
            assert!(assembler.assemble_tool_registry(registry.clone()).is_err());
            let capabilities = assembler.assemble_available_tool_registry(registry);
            assert_eq!(capabilities.quarantined_tools, ["undeclared_extension"]);
            assert!(!capabilities.tools.contains("undeclared_extension"));
            assert_eq!(
                capabilities.tool_owners["generate_video"],
                "video-generation"
            );
            assert_eq!(capabilities.tools.contains("generate_video"), enabled);
            for name in builtin_names {
                assert!(
                    capabilities.tools.contains(&name),
                    "video availability removed {name}"
                );
            }
        }
    }

    struct NamedConnectorTool(&'static str);

    #[async_trait::async_trait]
    impl crate::tools::Tool for NamedConnectorTool {
        fn name(&self) -> &str {
            self.0
        }

        fn description(&self) -> &str {
            "Connector package filtering fixture"
        }

        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({ "type": "object", "properties": {} })
        }

        async fn execute(
            &self,
            _context: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<crate::tools::ToolResult, CoreError> {
            unreachable!("the assembler must filter tools before execution")
        }
    }

    const CONNECTOR_TOOLS: [&str; 4] = [
        "mcp__computer_use__computer",
        "mcp__windows_computer_use__screenshot",
        "mcp__computer-use__screenshot",
        "mcp__computer_use_extra__search",
    ];

    fn connector_tool_registry() -> ToolRegistry {
        let mut registry = ToolRegistry::new();
        for name in CONNECTOR_TOOLS {
            registry.register(Box::new(NamedConnectorTool(name)));
        }
        registry
    }

    #[test]
    fn runtime_assembler_assigns_declared_connector_owner() {
        let db = Database::open_memory().unwrap();
        let capabilities = PackageRuntimeAssembler::database_builtin(&db)
            .unwrap()
            .assemble_tool_registry(connector_tool_registry())
            .unwrap();

        for name in CONNECTOR_TOOLS.iter().take(3) {
            assert_eq!(capabilities.tool_owners[*name], "computer-use-connector");
        }
        assert_eq!(
            capabilities.tool_owners[CONNECTOR_TOOLS[3]],
            "mcp-connectors"
        );
        assert_eq!(capabilities.tools.tool_names().len(), CONNECTOR_TOOLS.len());
    }

    #[test]
    fn runtime_assembler_applies_connector_package_and_mcp_gates() {
        let states = [
            (PackageLifecycleState::Enabled, PackageHealthState::Healthy),
            (PackageLifecycleState::Disabled, PackageHealthState::Healthy),
            (
                PackageLifecycleState::Enabled,
                PackageHealthState::Unhealthy,
            ),
        ];
        for (connector_index, &(connector_state, connector_health)) in states.iter().enumerate() {
            for (mcp_index, &(mcp_state, mcp_health)) in states.iter().enumerate() {
                let db = Database::open_memory().unwrap();
                db.upsert_package_host_state(
                    "computer-use-connector",
                    connector_state,
                    connector_health,
                )
                .unwrap();
                db.upsert_package_host_state("mcp-connectors", mcp_state, mcp_health)
                    .unwrap();
                let assembler = PackageRuntimeAssembler::database_builtin(&db).unwrap();
                let names: Vec<_> = CONNECTOR_TOOLS
                    .iter()
                    .map(|name| name.to_string())
                    .collect();
                let projected = assembler.visible_tool_names(names.clone()).unwrap();
                let capabilities = assembler
                    .assemble_tool_registry(connector_tool_registry())
                    .unwrap();
                let expected: Vec<_> = names
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, name)| {
                        (mcp_index == 0 && (index == 3 || connector_index == 0)).then_some(name)
                    })
                    .collect();

                assert_eq!(
                    projected, expected,
                    "connector={connector_index}, mcp={mcp_index}"
                );
                assert_eq!(capabilities.tools.tool_names(), expected);
                for name in CONNECTOR_TOOLS {
                    assert_eq!(
                        capabilities.tools.get(name).is_some(),
                        expected.iter().any(|item| item == name)
                    );
                }
            }
        }
    }

    #[test]
    fn snapshot_from_ecosystem_manifests_is_valid_and_componentized() {
        let manifests = crate::ecosystem::builtin_ecosystem_manifests();
        let snapshot = package_host_snapshot_from_manifests(&manifests);

        snapshot.validate().unwrap();
        assert!(snapshot.records.iter().any(|record| {
            record.id == "builtin-skills"
                && record.components.iter().any(|component| {
                    component.kind == PackageSurfaceKind::Skill && component.id == "builtin-skills"
                })
        }));
        assert!(snapshot.records.iter().any(|record| {
            record.id == "mcp-connectors"
                && record.components.iter().any(|component| {
                    component.kind == PackageSurfaceKind::Connector
                        && component.id == "mcp-connectors"
                })
        }));
        assert!(snapshot.runtime_components().iter().any(|component| {
            component.package_id == "office-documents" && component.id == "compile_document"
        }));
    }

    #[test]
    fn builtin_package_host_adapter_validates_snapshot() {
        let host = BuiltinPackageHost;
        let snapshot = host.snapshot().unwrap();

        assert!(snapshot.records.iter().any(|record| {
            record.id == "builtin-workflows" && record.state == PackageLifecycleState::Enabled
        }));
        assert!(snapshot.runtime_components().iter().any(|component| {
            component.package_id == "mcp-connectors"
                && component.kind == PackageSurfaceKind::Connector
        }));
    }

    #[test]
    fn builtin_package_host_adapter_projects_runtime_context() {
        let context = builtin_runtime_package_context().unwrap();

        assert!(context.disabled_package_ids.is_empty());
        assert!(context
            .enabled_package_ids
            .contains(&"builtin-skills".to_string()));
        assert!(context
            .enabled_package_ids
            .contains(&"builtin-workflows".to_string()));
        assert!(context
            .enabled_package_ids
            .contains(&"mcp-connectors".to_string()));
    }

    #[test]
    fn package_host_state_round_trips_through_database() {
        let db = Database::open_memory().unwrap();

        let saved = db
            .upsert_package_host_state(
                "office-documents",
                PackageLifecycleState::Disabled,
                PackageHealthState::Warning,
            )
            .unwrap();
        let loaded = db
            .get_package_host_state("office-documents")
            .unwrap()
            .unwrap();

        assert_eq!(saved.package_id, "office-documents");
        assert_eq!(loaded.lifecycle_state, PackageLifecycleState::Disabled);
        assert_eq!(loaded.health_state, PackageHealthState::Warning);
        assert!(!loaded.updated_at.trim().is_empty());
    }

    #[test]
    fn database_package_host_applies_disabled_state_to_runtime_context() {
        let db = Database::open_memory().unwrap();
        db.set_package_host_package_enabled("office-documents", false)
            .unwrap();

        let context = database_backed_builtin_runtime_package_context(&db).unwrap();

        assert!(context
            .disabled_package_ids
            .contains(&"office-documents".to_string()));
        assert!(!context
            .enabled_package_ids
            .contains(&"office-documents".to_string()));
    }

    #[test]
    fn database_package_host_applies_unhealthy_state_to_snapshot() {
        let db = Database::open_memory().unwrap();
        db.set_package_host_package_health("mcp-connectors", PackageHealthState::Unhealthy)
            .unwrap();

        let snapshot = database_backed_builtin_package_host_snapshot(&db).unwrap();
        let record = snapshot
            .records
            .iter()
            .find(|record| record.id == "mcp-connectors")
            .unwrap();

        assert_eq!(record.state, PackageLifecycleState::Unhealthy);
        assert_eq!(record.health, PackageHealthState::Unhealthy);
        assert!(!snapshot.runtime_components().iter().any(|component| {
            component.package_id == "mcp-connectors"
                && component.kind == PackageSurfaceKind::Connector
        }));
    }

    #[test]
    fn package_host_health_update_does_not_reenable_disabled_package() {
        let db = Database::open_memory().unwrap();
        db.set_package_host_package_enabled("office-documents", false)
            .unwrap();
        db.set_package_host_package_health("office-documents", PackageHealthState::Healthy)
            .unwrap();

        let record = db
            .get_package_host_state("office-documents")
            .unwrap()
            .unwrap();

        assert_eq!(record.lifecycle_state, PackageLifecycleState::Disabled);
        assert_eq!(record.health_state, PackageHealthState::Healthy);
    }

    #[test]
    fn package_host_enable_does_not_restore_unhealthy_package() {
        let db = Database::open_memory().unwrap();
        db.set_package_host_package_health("mcp-connectors", PackageHealthState::Unhealthy)
            .unwrap();
        db.set_package_host_package_enabled("mcp-connectors", true)
            .unwrap();

        let context = database_backed_builtin_runtime_package_context(&db).unwrap();

        assert!(context
            .disabled_package_ids
            .contains(&"mcp-connectors".to_string()));
        assert!(!context
            .enabled_package_ids
            .contains(&"mcp-connectors".to_string()));
    }
}
