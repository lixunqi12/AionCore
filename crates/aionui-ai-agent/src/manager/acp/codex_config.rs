use std::fs;
use std::path::{Path, PathBuf};

use aionui_api_types::{AcpBuildExtra, AgentMetadata};
use aionui_common::AppError;

use super::mode_normalize::normalize_requested_mode;
use crate::shared_kernel::PersistedSessionState;

const CODEX_BACKEND: &str = "codex";
const FULL_ACCESS_MODE: &str = "full-access";
const LEGACY_YOLO_MODE: &str = "yolo";
const LEGACY_YOLO_NO_SANDBOX_MODE: &str = "yoloNoSandbox";
const READ_ONLY_MODE: &str = "read-only";
const CODEX_DEFAULT_MODE: &str = "default";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CodexConfigValues {
    sandbox_mode: &'static str,
    approval_policy: &'static str,
}

pub(crate) fn initial_codex_mode(
    metadata: &AgentMetadata,
    config: &AcpBuildExtra,
    snapshot: Option<&PersistedSessionState>,
) -> String {
    snapshot
        .and_then(|s| s.current_mode_id.as_ref())
        .map(|m| normalize_requested_mode(metadata, m.as_str()))
        .or_else(|| {
            config
                .session_mode
                .as_deref()
                .map(|m| normalize_requested_mode(metadata, m))
        })
        .filter(|mode| !mode.is_empty())
        .unwrap_or_else(|| normalize_requested_mode(metadata, CODEX_DEFAULT_MODE))
}

pub(crate) fn codex_mode_uses_auto_approval(metadata: &AgentMetadata, mode: &str) -> bool {
    is_codex_backend(metadata) && is_full_access_mode(mode)
}

pub(crate) fn sync_codex_config_for_mode(metadata: &AgentMetadata, mode: &str) -> Result<(), AppError> {
    if !is_codex_backend(metadata) {
        return Ok(());
    }

    let path = codex_config_path()?;
    write_codex_config_at(&path, config_values_for_mode(mode))
}

fn is_codex_backend(metadata: &AgentMetadata) -> bool {
    metadata.backend.as_deref() == Some(CODEX_BACKEND)
}

fn is_full_access_mode(mode: &str) -> bool {
    matches!(
        mode.trim(),
        FULL_ACCESS_MODE | LEGACY_YOLO_MODE | LEGACY_YOLO_NO_SANDBOX_MODE
    )
}

fn config_values_for_mode(mode: &str) -> CodexConfigValues {
    if is_full_access_mode(mode) {
        CodexConfigValues {
            sandbox_mode: "danger-full-access",
            approval_policy: "never",
        }
    } else if mode.trim() == READ_ONLY_MODE {
        CodexConfigValues {
            sandbox_mode: "read-only",
            approval_policy: "on-request",
        }
    } else {
        CodexConfigValues {
            sandbox_mode: "workspace-write",
            approval_policy: "on-request",
        }
    }
}

fn codex_config_path() -> Result<PathBuf, AppError> {
    if let Ok(home) = std::env::var("CODEX_HOME")
        && !home.trim().is_empty()
    {
        return Ok(PathBuf::from(home).join("config.toml"));
    }

    dirs::home_dir()
        .map(|home| home.join(".codex").join("config.toml"))
        .ok_or_else(|| AppError::Internal("Unable to resolve Codex config directory".into()))
}

fn write_codex_config_at(path: &Path, values: CodexConfigValues) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            AppError::Internal(format!(
                "Failed to create Codex config directory {}: {e}",
                parent.display()
            ))
        })?;
    }

    let existing = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            return Err(AppError::Internal(format!(
                "Failed to read Codex config {}: {err}",
                path.display()
            )));
        }
    };

    let updated = upsert_root_string_key(
        &upsert_root_string_key(&existing, "sandbox_mode", values.sandbox_mode),
        "approval_policy",
        values.approval_policy,
    );

    fs::write(path, updated)
        .map_err(|e| AppError::Internal(format!("Failed to write Codex config {}: {e}", path.display())))
}

fn upsert_root_string_key(content: &str, key: &str, value: &str) -> String {
    let newline = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = content.lines().map(ToOwned::to_owned).collect();
    let section_index = lines
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .unwrap_or(lines.len());
    let mut found = false;
    let mut idx = 0;

    while idx < section_index.min(lines.len()) {
        if is_root_key_line(&lines[idx], key) {
            if found {
                lines.remove(idx);
                continue;
            }
            let indent_len = lines[idx].len() - lines[idx].trim_start().len();
            lines[idx] = format!("{}{} = \"{}\"", &lines[idx][..indent_len], key, value);
            found = true;
        }
        idx += 1;
    }

    if !found {
        lines.insert(section_index.min(lines.len()), format!("{key} = \"{value}\""));
    }

    let mut out = lines.join(newline);
    out.push_str(newline);
    out
}

fn is_root_key_line(line: &str, key: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') || !trimmed.starts_with(key) {
        return false;
    }
    trimmed[key.len()..].trim_start().starts_with('=')
}

#[cfg(test)]
mod tests {
    use super::*;
    use aionui_api_types::{AgentHandshake, AgentSource, AgentSourceInfo, BehaviorPolicy};
    use aionui_common::AgentType;

    fn metadata(backend: Option<&str>) -> AgentMetadata {
        AgentMetadata {
            id: "test".into(),
            icon: None,
            name: "Test".into(),
            name_i18n: None,
            description: None,
            description_i18n: None,
            backend: backend.map(ToOwned::to_owned),
            agent_type: AgentType::Acp,
            agent_source: AgentSource::Builtin,
            agent_source_info: AgentSourceInfo::default(),
            enabled: true,
            available: true,
            command: None,
            resolved_command: None,
            args: vec![],
            env: vec![],
            native_skills_dirs: None,
            behavior_policy: BehaviorPolicy::default(),
            yolo_id: Some(FULL_ACCESS_MODE.into()),
            sort_order: 3130,
            team_capable: false,
            handshake: AgentHandshake::default(),
        }
    }

    #[test]
    fn full_access_writes_no_sandbox_and_never_approval() {
        let values = config_values_for_mode(FULL_ACCESS_MODE);
        assert_eq!(values.sandbox_mode, "danger-full-access");
        assert_eq!(values.approval_policy, "never");
    }

    #[test]
    fn non_full_access_restores_interactive_approval() {
        let values = config_values_for_mode("auto");
        assert_eq!(values.sandbox_mode, "workspace-write");
        assert_eq!(values.approval_policy, "on-request");

        let values = config_values_for_mode(READ_ONLY_MODE);
        assert_eq!(values.sandbox_mode, "read-only");
        assert_eq!(values.approval_policy, "on-request");
    }

    #[test]
    fn auto_approval_only_applies_to_codex_full_access() {
        assert!(codex_mode_uses_auto_approval(
            &metadata(Some("codex")),
            FULL_ACCESS_MODE
        ));
        assert!(codex_mode_uses_auto_approval(
            &metadata(Some("codex")),
            LEGACY_YOLO_NO_SANDBOX_MODE
        ));
        assert!(!codex_mode_uses_auto_approval(&metadata(Some("codex")), "auto"));
        assert!(!codex_mode_uses_auto_approval(
            &metadata(Some("claude")),
            FULL_ACCESS_MODE
        ));
    }

    #[test]
    fn upsert_preserves_other_config_and_top_level_sections() {
        let content = "# hi\nmodel = \"x\"\n[sandbox_workspace_write]\nnetwork_access = true\n";
        let updated = upsert_root_string_key(
            &upsert_root_string_key(content, "sandbox_mode", "danger-full-access"),
            "approval_policy",
            "never",
        );

        assert!(updated.contains("# hi\n"));
        assert!(updated.contains("model = \"x\"\n"));
        assert!(updated.contains("sandbox_mode = \"danger-full-access\"\n"));
        assert!(updated.contains("approval_policy = \"never\"\n"));
        assert!(updated.contains("[sandbox_workspace_write]\nnetwork_access = true\n"));
        assert!(updated.find("approval_policy").unwrap() < updated.find("[sandbox_workspace_write]").unwrap());
    }

    #[test]
    fn upsert_replaces_top_level_duplicates_without_touching_sections() {
        let content = "sandbox_mode = \"workspace-write\"\nsandbox_mode = \"read-only\"\n[profile]\nsandbox_mode = \"read-only\"\n";
        let updated = upsert_root_string_key(content, "sandbox_mode", "danger-full-access");

        assert_eq!(updated.matches("sandbox_mode = \"danger-full-access\"").count(), 1);
        assert!(updated.contains("[profile]\nsandbox_mode = \"read-only\"\n"));
    }

    #[test]
    fn initial_mode_prefers_snapshot_then_build_config_then_codex_default() {
        let meta = metadata(Some("codex"));
        let mut config = AcpBuildExtra {
            backend: Some("codex".into()),
            session_mode: Some("full-access".into()),
            ..Default::default()
        };

        assert_eq!(initial_codex_mode(&meta, &config, None), "full-access");

        config.session_mode = None;
        assert_eq!(initial_codex_mode(&meta, &config, None), "auto");
    }
}
