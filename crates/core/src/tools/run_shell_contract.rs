//! Canonical `run_shell` tool contract.
//!
//! Keep model-facing prompt text, JSON schema, validation constants, and
//! recoverable error guidance in this module so the runtime and prompt cannot
//! drift apart.

use std::sync::OnceLock;

use serde_json::{json, Value};

pub(crate) const TOOL_NAME: &str = "run_shell";

pub(crate) const DEFAULT_TIMEOUT_SECS: u64 = 30;
pub(crate) const MIN_TIMEOUT_SECS: u64 = 1;
pub(crate) const MAX_OUTPUT_BYTES: usize = 64 * 1024;
pub(crate) const MAX_STDIN_BYTES: usize = 1024 * 1024;

pub(crate) const PROGRAM_WHITELIST: &[&str] = &[
    "python", "python3", "pip", "pip3", "node", "npm", "npx", "git", "pwd", "ls", "cat", "mkdir",
    "cp", "mv",
];

pub(crate) const PROGRAM_ALIASES: &[(&str, &str)] = &[("copy", "cp"), ("move", "mv")];

pub(crate) const GIT_READONLY_SUBCOMMANDS: &[&str] = &[
    "status",
    "diff",
    "log",
    "show",
    "ls-files",
    "rev-parse",
    "branch",
    "tag",
    "config",
    "remote",
    "describe",
    "blame",
];

pub(crate) const GIT_FORBIDDEN_TOKENS: &[&str] = &[
    "push",
    "pull",
    "fetch",
    "commit",
    "reset",
    "merge",
    "rebase",
    "cherry-pick",
    "clone",
    "init",
    "add",
    "rm",
    "mv",
    "checkout",
    "switch",
    "restore",
    "am",
    "apply",
    "stash",
    "--set",
    "--unset",
    "--unset-all",
    "--add",
    "--replace-all",
];

pub(crate) const FORBIDDEN_ARG_SUBSTRINGS: &[&str] = &["\0"];

pub(crate) const SHELL_ENUM: &[&str] =
    &["none", "default", "powershell", "pwsh", "cmd", "bash", "sh"];

static TOOL_DESCRIPTION: OnceLock<String> = OnceLock::new();
static ROUTE_GUIDANCE: OnceLock<String> = OnceLock::new();

pub(crate) fn tool_description() -> &'static str {
    TOOL_DESCRIPTION.get_or_init(|| {
        format!(
            "Execute a command with platform-aware safety controls. {invocation_modes} {direct_command} {shell_mode} {restricted_programs} {native_fs} {plain_text_tools} {large_payloads} {html_pptx} {timeouts} {windows_paths} For desktop computer use, launch source-scoped executables with desktop_automation action=launch_app, path and args. Shell child processes (including cmd start and Start-Process) belong to the managed process tree and may be terminated when the command completes; launch_app keeps the desktop application alive independently.",
            invocation_modes = invocation_modes_sentence(),
            direct_command = direct_command_sentence(),
            shell_mode = shell_mode_sentence(),
            restricted_programs = restricted_programs_sentence(),
            native_fs = native_filesystem_sentence(),
            plain_text_tools = plain_text_tools_sentence(),
            large_payloads = large_payload_sentence(),
            html_pptx = html_pptx_sentence(),
            timeouts = timeout_sentence(),
            windows_paths = windows_paths_sentence(),
        )
    })
}

/// A delegated checkout owns only finite, foreground invocations. Derive
/// the schema from the normal shell contract so validation limits stay shared.
pub(super) fn project_worker_definition(definition: &mut crate::llm::ToolDefinition) {
    definition.description = WORKER_GUIDANCE.into();
    let schema = &mut definition.parameters;
    let Some(properties) = schema["properties"].as_object_mut() else {
        return;
    };
    properties.retain(|key, _| {
        matches!(
            key.as_str(),
            "program" | "args" | "cwd" | "stdin" | "timeout_secs" | "wait_for_previous"
        )
    });
    for (name, description) in [
        (
            "program",
            "Executable available in the private checkout sandbox. Use a bare program name.",
        ),
        (
            "args",
            "Exact argument strings, one per array item. Use checkout-relative paths.",
        ),
        (
            "cwd",
            "Optional checkout-relative directory. Defaults to the checkout root.",
        ),
        ("stdin", "Optional input text for the process."),
    ] {
        if let Some(field) = properties.get_mut(name) {
            field["description"] = json!(description);
        }
    }
    schema.as_object_mut().unwrap().remove("oneOf");
    schema["required"] = json!(["program", "args"]);
}

pub(crate) const WORKER_GUIDANCE: &str = r#"Run one synchronous sandboxed check with exact argv, e.g. {"program":"python3","args":["--version"]}. Use relative checkout paths and omit cwd unless changing subdirectories. No host shell, network, detached jobs, service management or activity waits. Use file readers for linked references. Return unavailable checks to the parent."#;

pub(crate) fn parameters_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "mode":{"type":"string","enum":["auto","sync","async"],"default":"auto",
                "description":"auto returns short commands directly. sync waits for exit or timeout_secs. async returns a handle after launch, including scripts supplied via stdin. Continue independent work with other tools before waiting."},
            "activityId":{"type":"string","minLength":1,"description":"Resume an existing job in this conversation. Omit command, program, mode and service_action."},
            "afterSeq":{"type":"integer","minimum":0,"description":"Last cursor received. Returns only newer events."},
            "waitFor":{"type":"string","enum":["completion","output"],"description":"Wait for completion (default), or for the next output or service readiness."},
            "waitUpToMs":{"type":"integer","minimum":0,"maximum":60000,"description":"Wait budget without terminating the job. Default 30000 for completion and 2500 for output. Use 0 for an immediate snapshot."},
            "command": {
                "type": "string",
                "description": "Command string. Without a saved shell selection, plain commands are parsed into exact argv without a shell. In ConfirmAll/Open modes, shell syntax such as ;, &&, |, redirection, command substitution, or multiline scripts automatically uses the configured default shell; Restricted mode still rejects shell syntax. You may also set shell explicitly. On Windows, path backslashes are preserved by the command parser; JSON strings still need escaped backslashes such as \"C:\\\\Users\\\\me\\\\script.py\". Do not provide command together with program or args."
            },
            "shell": {
                "oneOf": [
                    { "type": "boolean" },
                    {
                        "type": "string",
                        "enum": SHELL_ENUM
                    }
                ],
                "default": false,
                "description": shell_parameter_description()
            },
            "program": {
                "type": "string",
                "description": format!(
                    "Program to execute when not using command. In restricted mode it must be one of: {programs}. pwd/ls/cat/mkdir/cp/mv run natively inside the app and work even when the OS has no matching external binary. pip/pip3 are normalized to python/python3 -m pip. Simple aliases copy->cp and move->mv are also accepted. In ConfirmAll/Open modes, use a command name or an absolute executable path, including paths containing spaces. Restricted mode still requires a whitelisted bare name. No shell interpreter is invoked automatically.",
                    programs = PROGRAM_WHITELIST.join(", ")
                )
            },
            "args": {
                "type": "array",
                "items": { "type": "string" },
                "default": [],
                "description": format!(
                    "Exact argv for program, without shell interpretation; do not combine with command. No application-specific argument size quota is imposed; operating-system and interpreter command-line limits still apply. Pass generated HTML/PPTX JSON through stdin with --spec -. In restricted mode, git first arg must be a read-only subcommand ({git_subcommands}); filesystem-command paths resolve from cwd and must stay inside registered source roots.",
                    git_subcommands = GIT_READONLY_SUBCOMMANDS.join(", ")
                )
            },
            "cwd": {
                "type": "string",
                "description": "Optional working directory. Defaults deterministically to the first source in the active conversation scope. In restricted mode it must resolve inside a registered source directory; less-restricted modes may use any existing directory."
            },
            "timeout_secs": {
                "type": "integer",
                "description": timeout_parameter_description(),
                "default": DEFAULT_TIMEOUT_SECS,
                "minimum": 0
            },
            "background": {
                "type": "boolean",
                "default": false,
                "deprecated": true,
                "description": "Deprecated compatibility hint. External commands without stdin are observed briefly and automatically detached when still running; callers never need to predict whether a command will be long-lived."
            },
            "ready_url": {
                "type": "string",
                "description": "Optional loopback HTTP(S) URL used to verify a background service, for example http://127.0.0.1:4173. Only localhost and loopback IP addresses are accepted. When omitted, run_shell may infer an exact endpoint declared by a recognized server invocation or discover a full loopback URL in startup logs. Bare port text alone never grants browser network access; pass ready_url when the endpoint is otherwise ambiguous."
            },
            "ready_timeout_secs": {
                "type": "integer",
                "minimum": 1,
                "maximum": 120,
                "default": 20,
                "deprecated": true,
                "description": "Deprecated compatibility field. Startup observation is bounded to about 1.5 seconds; resume with activityId or service_action=wait for incremental readiness events."
            },
            "service_action": {
                "type": "string",
                "enum": ["run", "status", "wait", "stop"],
                "default": "run",
                "description": "Use status, wait, or stop with a service_id returned by a detached run. status takes one snapshot. wait blocks until completion or its observation budget expires (default 10 seconds, maximum 60 seconds); a live timed wait is progress, not a repeated-call error. Use activityId and afterSeq for incremental events. Omit for ordinary commands."
            },
            "service_id": {
                "type": "string",
                "description": "Managed service identifier returned by a background run. Required for service_action status, wait, or stop."
            },
            "stdin": {
                "type": "string",
                "description": "Optional text written to the child process stdin. Use this for scripts or generated content that would exceed operating-system or interpreter command-line limits, e.g. program python with args [\"-\"] and stdin containing the script. For HTML-first PPTX generation, pass the JSON deck spec here while using --spec - in args. The payload is bounded and is not logged. Native filesystem commands do not accept stdin."
            }
        },
        "required": [],
        "oneOf": [
            { "required": ["activityId"] },
            { "required": ["command"] },
            { "required": ["program"] },
            { "required": ["service_action", "service_id"], "properties": { "service_action": { "enum": ["status", "wait", "stop"] } } }
        ]
    })
}

/// Validate invocation shape before approval or process lookup/launch. Shell
/// quoting and access policy remain owned by the existing shell parser.
pub(crate) fn argument_issue(args: &Value) -> Option<String> {
    let object = args.as_object()?;
    let present = |name: &str| object.get(name).is_some_and(|value| !value.is_null());
    let nonempty = |name: &str| {
        object
            .get(name)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.trim().is_empty())
    };
    if present("activityId") {
        if !nonempty("activityId")
            || object.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "activityId"
                        | "afterSeq"
                        | "waitFor"
                        | "waitUpToMs"
                        | "wait_for_previous"
                        | "waitForPrevious"
                )
            })
        {
            return Some("Resume with only activityId, afterSeq, waitFor and waitUpToMs. Never repeat the command.".into());
        }
        return None;
    }
    if ["afterSeq", "waitFor", "waitUpToMs"]
        .iter()
        .any(|key| present(key))
    {
        return Some(
            "A cursor or wait budget requires the activityId of an existing run_shell job.".into(),
        );
    }
    if present("mode")
        && (!matches!(args["mode"].as_str(), Some("auto" | "sync" | "async"))
            || present("background")
            || present("service_id")
            || (args["mode"] == "sync" && present("ready_url")))
    {
        return Some("Choose mode=auto, sync or async for a new command. Do not mix with legacy background/service options or sync ready_url.".into());
    }
    let service_action = args
        .get("service_action")
        .and_then(Value::as_str)
        .unwrap_or("run");
    if !matches!(service_action, "run" | "status" | "wait" | "stop") {
        return Some("run_shell service_action must be run, status, wait, or stop".into());
    }
    if matches!(service_action, "status" | "wait" | "stop") {
        if !nonempty("service_id") {
            return Some(format!("service_action={service_action} requires service_id returned by a previous run. For incremental logs supply activityId and afterSeq instead."));
        }
        if [
            "command",
            "program",
            "args",
            "shell",
            "stdin",
            "cwd",
            "background",
            "ready_url",
            "ready_timeout_secs",
        ]
        .iter()
        .any(|key| present(key))
        {
            return Some("Do not mix run_shell process management with a new command. Use service_action and service_id only (plus timeout_secs for wait), or make a separate command/program call.".into());
        }
        return None;
    }
    if present("service_id") {
        return Some("service_id is only valid with run_shell service_action=status|wait|stop. Pass activityId separately to resume a job.".into());
    }
    if !nonempty("command") && !nonempty("program") {
        return Some(r#"run_shell requires command (a shell command string) or program plus args (argv). Supply the command for the user's task in one shape. For example, {"command":"git status --short"} or {"program":"git","args":["status","--short"]}. Use read_file for file contents and run_shell with activityId for an existing job. No process was started."#.into());
    }
    if present("command") && (present("program") || present("args")) {
        return Some(command_program_mix_error().into());
    }
    if present("program") && present("shell") {
        return Some("run_shell shell applies only to command; use program plus args for exact argv without shell.".into());
    }
    None
}

pub(crate) fn route_guidance() -> &'static str {
    ROUTE_GUIDANCE.get_or_init(|| {
        "Use `project_tool list` / `project_tool describe` before ad hoc `run_shell` when a repository may define local lint, test, codegen, diagnostics, export, or validation workflows; `project_tool run` must include the current manifestHash. When `run_shell` is needed, prefer `command` for simple commands, `program` plus `args` for exact argv or stdin-driven scripts, and explicit `shell` when the interpreter choice matters.".to_string()
    })
}

pub(crate) fn expected_format() -> Value {
    json!({
        "examples": {
            "simpleCommand": {
                "command": "git status --short",
                "cwd": "D:/workspace",
                "timeout_secs": DEFAULT_TIMEOUT_SECS
            },
            "shellCommand": {
                "command": "git status --short && git diff --stat",
                "shell": "default",
                "cwd": "D:/workspace",
                "timeout_secs": DEFAULT_TIMEOUT_SECS
            },
            "exactArgv": {
                "program": "python",
                "args": [
                    "crates/core/assets/skills/doc-script-editor/scripts/edit_doc.py",
                    "--path",
                    "D:/workspace/deck.pptx",
                    "create_html_pptx",
                    "--spec",
                    "-",
                    "--outdir",
                    "D:/workspace/html_deck_project",
                    "--mode",
                    "hybrid",
                    "--screenshot",
                    "auto"
                ],
                "cwd": "D:/workspace",
                "timeout_secs": DEFAULT_TIMEOUT_SECS,
                "stdin": "{ \"slides\": [/* HTML-first PPTX JSON spec */] }"
            },
            "backgroundService": {
                "command": "python -m http.server 8080",
                "cwd": "D:/workspace",
                "ready_url": "http://127.0.0.1:8080"
            }
        },
        "rules": [
            "Use command for simple one-line commands, or program plus args for exact argv control.",
            "Without a saved shell selection, plain commands are parsed into exact argv without a shell. In ConfirmAll/Open modes, recognizable shell syntax automatically uses the configured default shell; set shell explicitly when interpreter choice matters.",
            "Restricted mode rejects shell syntax and explicit shell execution.",
            "Do not send command together with program or args.",
            "args must be an array of argv strings.",
            "For generated HTML/PPTX specs or large scripts, pass the payload in stdin and use --spec - or a stdin-reading program.",
            "Exact argv is passed unchanged. Prefer stdin or a script file for bulk content that may exceed the target operating system or interpreter command-line limit.",
            "Use async for long jobs and continue independent work. Resume with run_shell using activityId and the last cursor as afterSeq. Use waitUpToMs=0 for a snapshot. Never relaunch to poll. Use verified readyUrl for servers."
        ]
    })
}

pub(crate) fn invalid_arguments_message(err: impl std::fmt::Display) -> String {
    format!(
        "Invalid run_shell arguments: {err}. Use command or program/args JSON. For HTML/PPTX generation, pass large specs through stdin with --spec - instead of putting HTML or JSON inside args."
    )
}

pub(crate) fn program_not_allowed_message(program: &str) -> String {
    format!(
        "program '{program}' is not in the run_shell whitelist. Allowed: {}",
        allowed_programs_for_error().join(", ")
    )
}

pub(crate) fn unsupported_shell_selector_message(raw: &str) -> String {
    format!(
        "unsupported run_shell.shell '{raw}'. Use false/none, default, powershell, pwsh, cmd, bash, or sh"
    )
}

pub(crate) fn invalid_shell_selector_type_message() -> &'static str {
    "run_shell.shell must be a boolean or one of: none, default, powershell, pwsh, cmd, bash, sh"
}

pub(crate) fn command_shell_operator_error() -> &'static str {
    "Restricted run_shell.command only accepts a simple command string; shell operators like pipes, chains, redirection, backticks, and backgrounding are not supported. Use program/args for exact argv, or change shell access policy before intentional shell execution."
}

pub(crate) fn command_substitution_error() -> &'static str {
    "Restricted run_shell.command does not support shell command substitution. Use program/args or stdin instead."
}

pub(crate) fn shell_restricted_error() -> &'static str {
    "run_shell.shell requires ConfirmAll or Open shell access mode; it is not available in Restricted mode."
}

pub(crate) fn shell_mix_error() -> &'static str {
    "Use run_shell.shell only with command; do not combine shell with program or args."
}

pub(crate) fn command_program_mix_error() -> &'static str {
    "Use either run_shell.command or run_shell program/args, not both."
}

pub(crate) fn command_args_mix_error() -> &'static str {
    "Do not pass args together with run_shell.command; include arguments in command or use program/args."
}

#[cfg(test)]
pub(crate) fn tool_definition_snapshot() -> Value {
    json!({
        "name": TOOL_NAME,
        "description": tool_description(),
        "parameters": parameters_schema()
    })
}

fn allowed_programs_for_error() -> Vec<&'static str> {
    PROGRAM_WHITELIST
        .iter()
        .copied()
        .chain(PROGRAM_ALIASES.iter().map(|(alias, _)| *alias))
        .collect()
}

fn invocation_modes_sentence() -> &'static str {
    "You can pass either `command` for short one-line commands like `git status --short`, or `program` plus `args` for exact argv control. Registered tool names such as read_file and edit_file are separate tool calls, not shell programs. Never mix new commands with service_action=status/wait/stop."
}

fn direct_command_sentence() -> &'static str {
    "Without a saved shell selection, plain `command` input is parsed into exact argv without a shell. In ConfirmAll/Open modes, recognizable shell syntax automatically uses the configured default shell; Restricted mode continues to reject it."
}

fn shell_mode_sentence() -> &'static str {
    "In ConfirmAll/Open, a saved shell environment also applies to plain command strings. Exact program/args stays on the host. Set `shell` explicitly to override the saved environment. Shell execution is rejected in Restricted access and only works in ConfirmAll/Open."
}

fn restricted_programs_sentence() -> String {
    format!(
        "In the default restricted mode, only whitelisted commands are allowed: {}, read-only git, and scoped filesystem commands like pwd/ls/cat/mkdir/cp/mv.",
        PROGRAM_WHITELIST
            .iter()
            .copied()
            .filter(|program| *program != "git" && !matches!(*program, "pwd" | "ls" | "cat" | "mkdir" | "cp" | "mv"))
            .collect::<Vec<_>>()
            .join("/")
    )
}

fn native_filesystem_sentence() -> &'static str {
    "Simple filesystem commands are implemented natively by the app, so use them directly for directory creation, copying, and moving instead of writing one-off Python snippets."
}

fn plain_text_tools_sentence() -> &'static str {
    "For plain-text read/create/edit/list work, prefer read_file, read_files, create_file, edit_file, and list_dir over Python. Reserve Python for real scripts, structured document workflows, parsing/transforms, or operations that need libraries."
}

fn large_payload_sentence() -> &'static str {
    "Argument sizes follow the target operating system and interpreter; Nexa does not impose per-argument or total-argv byte quotas. For large scripts or generated text, prefer `stdin` with a program that reads it (for example python with args [\"-\"]) or a script file. If a disposable script or intermediate file must be saved, place it under <active-workspace>/.nexa/tmp/<task>/, even when cwd is a nested directory. Keep maintained source and user deliverables at their intended paths; honor explicit user paths."
}

pub(crate) fn os_command_line_limit_guidance() -> &'static str {
    "The command line, executable path, or inherited environment exceeds an operating-system limit. Use shorter paths, a smaller environment, a script/response file supported by the target program, or run_shell.stdin with a program that reads it (for example program=python, args=[\"-\"]). Exact arguments were not truncated or split."
}

fn html_pptx_sentence() -> &'static str {
    "For HTML-first PPTX/deck generation, call the renderer with `--spec -` and put the generated JSON spec in `stdin`; never put raw HTML/CSS/JSON deck specs inside `args` or `python -c`."
}

fn timeout_sentence() -> String {
    format!(
        "Output is capped at 64 KB per stream. Use mode=async for long jobs, then run independent tools. Resume via run_shell(activityId, afterSeq=cursor, waitFor=completion or output). Use waitUpToMs=0 for a snapshot. Never restart to wait. Auto detaches after about 1.5 seconds, including builds. Auto with stdin, native filesystem commands and mode=sync wait for exit with timeout_secs (default {DEFAULT_TIMEOUT_SECS}s)."
    )
}

fn windows_paths_sentence() -> &'static str {
    "For Windows paths in JSON strings, escape backslashes (for example \"E:\\\\Starting\\\\script.py\") or use forward slashes."
}

fn shell_parameter_description() -> &'static str {
    "Optional explicit shell mode for command. false/none/direct means no shell. true/default uses PowerShell on Windows and sh on Unix-like systems. powershell uses Windows PowerShell on Windows or pwsh elsewhere; pwsh uses PowerShell Core; cmd is Windows-only; bash uses bash -lc; sh uses sh -c. Shell mode permits shell syntax such as &&, pipes, redirects, variables, and command substitution, but is rejected in Restricted shell access mode and should only be used when shell interpretation is intentional."
}

fn timeout_parameter_description() -> String {
    format!(
        "Timeout in seconds for mode=sync or a foreground stdin script. Default {DEFAULT_TIMEOUT_SECS}. Detached jobs keep running until exit or service_action=stop. With service_action=wait this is an observation budget (default 10 seconds, maximum 60 seconds)."
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn assert_snapshot(path: &str, actual: &str) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
        if std::env::var_os("UPDATE_RUN_SHELL_CONTRACT_SNAPSHOTS").is_some() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create snapshot dir");
            }
            std::fs::write(&path, actual).expect("write snapshot");
            return;
        }

        let expected = std::fs::read_to_string(&path).expect("read snapshot");
        assert_eq!(
            expected.trim_end().replace("\r\n", "\n"),
            actual.trim_end().replace("\r\n", "\n"),
            "snapshot mismatch: {}",
            path.display()
        );
    }

    #[test]
    fn run_shell_tool_definition_snapshot_matches_contract() {
        let actual = serde_json::to_string_pretty(&tool_definition_snapshot()).unwrap() + "\n";
        assert_snapshot(
            "src/tools/snapshots/run_shell_tool_definition.json",
            &actual,
        );
    }

    #[test]
    fn run_shell_error_format_snapshot_matches_contract() {
        let actual = serde_json::to_string_pretty(&json!({
            "message": invalid_arguments_message("expected value at line 1 column 1"),
            "expectedFormat": expected_format()
        }))
        .unwrap()
            + "\n";
        assert_snapshot("src/tools/snapshots/run_shell_error_format.json", &actual);
    }
}
