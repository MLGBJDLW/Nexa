//! Index ordinary Start Menu applications. Never run a shortcut, resolve
//! network links, import arguments or interpret shell commands.
use super::InstalledApplication;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STGM_READ,
    },
    UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, IShellLinkW,
        SHGetKnownFolderItem, ShellLink, KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY,
    },
};

fn shell_text(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let value = unsafe { text.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(text.0.cast())) };
    value
}

/// AppsFolder supplies the localized labels Windows itself displays.
/// Accept names only for a verified executable, never a shell command or
/// protocol activation string. Multiple labels may name the same file.
fn windows_app_names(out: &mut Vec<InstalledApplication>) {
    let mut packages = Vec::new();
    const APP_ID: windows::Win32::Foundation::PROPERTYKEY =
        windows::Win32::Foundation::PROPERTYKEY {
            fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
            pid: 5,
        };
    // System.Link.TargetParsingPath (PKEY_Link_TargetParsingPath).
    const TARGET: windows::Win32::Foundation::PROPERTYKEY =
        windows::Win32::Foundation::PROPERTYKEY {
            fmtid: windows::core::GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
            pid: 2,
        };
    let Ok(folder) = (unsafe {
        SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
    }) else {
        return;
    };
    let Ok(items) = (unsafe { folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) })
    else {
        return;
    };
    loop {
        let mut batch = [None];
        if unsafe { items.Next(&mut batch, None) }.is_err() {
            break;
        }
        let Some(item) = batch[0].take() else {
            break;
        };
        let Ok(details) = item.cast::<IShellItem2>() else {
            continue;
        };
        let Some(name) = (unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) })
            .ok()
            .and_then(shell_text)
        else {
            continue;
        };
        if name.is_empty() || name.len() > 180 || name.chars().any(char::is_control) {
            continue;
        }
        if let Some(id) = (unsafe { details.GetString(&APP_ID) })
            .ok()
            .and_then(shell_text)
            .filter(|id| valid_package_id(id))
        {
            packages.push((name.clone(), id));
            continue;
        }
        let Some(path) = (unsafe { details.GetString(&TARGET) })
            .ok()
            .and_then(shell_text)
        else {
            continue;
        };
        if path.starts_with(['\\', '/']) || !path.to_ascii_lowercase().ends_with(".exe") {
            continue;
        }
        let Some(mut app) = InstalledApplication::from_registered_path(&path, "Windows AppsFolder")
        else {
            continue;
        };
        if name.is_empty() || name.len() > 180 || name.chars().any(char::is_control) {
            continue;
        }
        // Windows' localized product name may be unrelated to the
        // executable stem. Reject wrappers and maintenance programs.
        if !maintenance(&app.executable_name, &name)
            && !matches!(
                app.executable_name.to_ascii_lowercase().as_str(),
                "cmd.exe"
                    | "powershell.exe"
                    | "pwsh.exe"
                    | "wscript.exe"
                    | "cscript.exe"
                    | "mshta.exe"
                    | "rundll32.exe"
                    | "explorer.exe"
            )
        {
            app.name = name;
            out.push(app);
        }
    }
    if let Ok(mut entries) = PACKAGES.lock() {
        *entries = packages;
    }
}

static PACKAGES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub(in crate::tools) const NOTEPAD: &str = "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App";
pub(in crate::tools) const CALCULATOR: &str = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
pub(in crate::tools) const PAINT: &str = "Microsoft.Paint_8wekyb3d8bbwe!App";
pub(in crate::tools) const TERMINAL: &str = "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
pub(in crate::tools) const SETTINGS: &str =
    "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
pub(in crate::tools) const STORE: &str = "Microsoft.WindowsStore_8wekyb3d8bbwe!App";

fn aliases(id: &str) -> &'static [&'static str] {
    match id {
        NOTEPAD => &["notepad", "记事本", "記事本", "windowsnotepad"],
        CALCULATOR => &["calc", "calculator", "计算器", "計算器", "計算機"],
        PAINT => &["mspaint", "paint", "画图", "绘图"],
        TERMINAL => &[
            "terminal",
            "windowsterminal",
            "终端",
            "終端機",
            "windows终端",
            "wt",
        ],
        SETTINGS => &["settings", "windowssettings", "设置", "windows设置", "設定"],
        STORE => &[
            "microsoftstore",
            "windowsstore",
            "应用商店",
            "微软商店",
            "微软应用商店",
        ],
        _ => &[],
    }
}

pub(in crate::tools) fn system_alias(name: &str, id: &str) -> bool {
    aliases(id).contains(&super::names::key(name).as_str())
}

fn valid_package_id(id: &str) -> bool {
    id.len() <= 256
        && id.split_once('!').is_some_and(|(family, app)| {
            family.contains('_')
                && !app.is_empty()
                && [family, app].iter().all(|s| {
                    s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
                })
        })
}

/// Only return an application ID read from AppsFolder. Never interpret
/// model-provided text as an activation ID or shell URI.
pub(in crate::tools) fn packaged(name: &str) -> Result<Option<String>, super::LookupError> {
    let entries = PACKAGES.lock().map_err(|_| super::LookupError::Changed)?;
    package_match(&entries, name)
}

fn package_match(
    entries: &[(String, String)],
    name: &str,
) -> Result<Option<String>, super::LookupError> {
    let query = super::names::key(name);
    if query.is_empty() {
        return Ok(None);
    }
    let mut found = None;
    for (_, id) in entries.iter().filter(|(label, id)| {
        super::names::key(label) == query || aliases(id).contains(&query.as_str())
    }) {
        if found.as_ref().is_some_and(|prior| prior != id) {
            return Err(super::LookupError::Ambiguous);
        }
        found = Some(id.clone());
    }
    Ok(found)
}

pub(in crate::tools) fn activate_package(id: &str) -> Result<u32, String> {
    use windows::Win32::UI::Shell::{
        ApplicationActivationManager, IApplicationActivationManager, AO_NONE,
    };
    if !valid_package_id(id) {
        return Err("Invalid registered application".into());
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let result = (|| -> windows::core::Result<u32> {
            let manager: IApplicationActivationManager = CoCreateInstance(
                &ApplicationActivationManager,
                None,
                windows::Win32::System::Com::CLSCTX_ALL,
            )?;
            manager.ActivateApplication(&HSTRING::from(id), windows::core::PCWSTR::null(), AO_NONE)
        })();
        CoUninitialize();
        result.map_err(|e| e.to_string())
    }
}

fn maintenance(exe: &str, label: &str) -> bool {
    let name = label.to_lowercase();
    let file = exe.to_lowercase();
    [
        "unins",
        "setup",
        "update",
        "repair",
        "remove",
        "卸载",
        "解除安装",
    ]
    .iter()
    .any(|s| file.starts_with(s) || name.starts_with(s))
        || file.contains("uninstall")
        || name.contains("卸载")
}

/// Squirrel shortcuts point at an updater. Resolve the installed product
/// in a local version directory, without ever running Update.exe or its args.
fn squirrel_product(updater: &Path, args: &str, label: &str) -> Option<InstalledApplication> {
    let operand = args.trim().strip_prefix("--processStart ")?;
    if !updater.is_absolute() || !updater.is_file() {
        return None;
    }
    let operand = operand.trim();
    let file = operand
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(operand);
    let exe = file.to_ascii_lowercase();
    if !matches!(exe.as_str(), "discord.exe" | "slack.exe" | "postman.exe")
        || super::names::key(label) != super::names::key(file)
    {
        return None;
    }
    let root = updater.parent()?.canonicalize().ok()?;
    if super::names::key(root.file_name()?.to_str()?) != super::names::key(file) {
        return None;
    }
    let (_, product) = std::fs::read_dir(&root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name.to_str()?.strip_prefix("app-")?;
            let version: Vec<u32> = version
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            if !(3..=4).contains(&version.len())
                || entry.metadata().ok()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            {
                return None;
            }
            let candidate = entry.path().join(file);
            (candidate.is_file() && candidate.canonicalize().ok()? == candidate)
                .then_some((version, candidate))
        })
        .max_by(|a, b| a.0.cmp(&b.0))?;
    let mut app =
        InstalledApplication::from_registered_path(product.to_str()?, "Windows Start Menu")?;
    app.name = label.to_owned();
    Some(app)
}

fn read(path: &Path) -> Option<InstalledApplication> {
    let label = path.file_stem()?.to_str()?.trim();
    if label.is_empty() || label.len() > 128 || label.contains(['\n', '\r']) {
        return None;
    }
    let mut raw = [0u16; 2048];
    let mut args = [0u16; 2048];
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .ok()?;
        link.GetArguments(&mut args).ok()?;
        // Ask ShellLink for the expanded local target. Unresolved variables
        // and network paths still fail the registered-path checks below.
        link.GetPath(&mut raw, std::ptr::null_mut(), 0).ok()?;
    }
    let target = String::from_utf16(&raw[..raw.iter().position(|&v| v == 0)?]).ok()?;
    if target.starts_with(['\\', '/']) {
        return None;
    }
    let exe = Path::new(&target).file_name()?.to_str()?.to_lowercase();
    if exe == "update.exe" {
        let params = String::from_utf16(&args[..args.iter().position(|&v| v == 0)?]).ok()?;
        return squirrel_product(Path::new(&target), &params, label);
    }
    if maintenance(&exe, label) {
        return None;
    }
    let mut app = InstalledApplication::from_registered_path(&target, "Windows Start Menu")?;
    // Some official shortcuts (e.g. Weixin) have optional startup flags.
    // Accept the bare executable only when its own name matches the label.
    // Never follow arguments to a script, shell or secondary program.
    if args[0] != 0 && !super::names::matches(&app, label) {
        return None;
    }
    app.name = label.to_owned();
    Some(app)
}

pub(super) fn append(out: &mut Vec<InstalledApplication>) {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    let _apartment = Apartment;
    let mut todo: Vec<_> = ["ProgramData", "APPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|root| {
            (
                PathBuf::from(root).join(r"Microsoft\Windows\Start Menu\Programs"),
                0,
            )
        })
        .collect();
    // The pinned taskbar is a second source even for apps that do not
    // publish a conventional Start Menu item.
    if let Some(root) = std::env::var_os("APPDATA") {
        todo.push((
            PathBuf::from(root)
                .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"),
            6,
        ));
    }
    while let Some((dir, depth)) = todo.pop() {
        let Ok(files) = std::fs::read_dir(dir) else {
            continue;
        };
        for file in files.flatten() {
            let Ok(meta) = file.metadata() else {
                continue;
            };
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                continue;
            }
            let path = file.path();
            if meta.is_dir() && depth < 6 {
                todo.push((path, depth + 1));
            } else if meta.is_file()
                && path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("lnk"))
            {
                if let Some(app) = read(&path) {
                    out.push(app);
                }
            }
        }
    }
    windows_app_names(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squirrel_shortcuts_only_resolve_the_matching_local_product() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Slack");
        for name in ["app-1.2.9", "app-1.2.10", "app-invalid"] {
            let version = root.join(name);
            std::fs::create_dir_all(&version).unwrap();
            std::fs::write(version.join("slack.exe"), b"test").unwrap();
        }
        let updater = root.join("Update.exe");
        std::fs::write(&updater, b"test").unwrap();
        let app = squirrel_product(&updater, r#"--processStart "slack.exe""#, "Slack").unwrap();
        assert!(app.executable.ends_with(r"app-1.2.10\slack.exe"));
        assert!(app.launch_args().is_empty());
        for args in [
            r"--processStart ..\slack.exe",
            "--processStart slack.exe --extra",
            "--processStart cmd.exe",
            "--update slack.exe",
        ] {
            assert!(squirrel_product(&updater, args, "Slack").is_none());
        }
        assert!(squirrel_product(&updater, "--processStart slack.exe", "Postman").is_none());
    }

    #[test]
    fn packaged_aliases_use_registered_ids_and_do_not_hide_ambiguity() {
        let terminal = "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".to_owned();
        let settings =
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"
                .to_owned();
        let mut apps = vec![
            ("终端".into(), terminal.clone()),
            ("Windows 设置".into(), settings.clone()),
        ];
        assert_eq!(package_match(&apps, "Terminal"), Ok(Some(terminal)));
        assert_eq!(package_match(&apps, "设置"), Ok(Some(settings)));
        assert_eq!(package_match(&apps, "Paint"), Ok(None));
        apps.push(("Terminal".into(), "AnotherApp_xyz!App".into()));
        assert_eq!(
            package_match(&apps, "terminal"),
            Err(crate::tools::desktop_app_catalog::LookupError::Ambiguous)
        );
    }
}
