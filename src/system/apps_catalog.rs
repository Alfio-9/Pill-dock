//! Native Windows Start Menu / App catalog backed by `FOLDERID_AppsFolder` (`shell:AppsFolder`).
//!
//! Shared by both PillStart and Launcher so app enumeration happens once on a
//! background STA thread (never blocking UI startup or popup opening):
//! - Localized display names (`SIGDN_NORMALDISPLAY`) — no raw `dfrgui` / English filenames
//! - Automatically excludes `Startup`, hidden/system items, and `NoStartPage` entries
//! - Includes both Win32 desktop apps and Microsoft Store / UWP apps (AUMIDs)

use crate::system::windows_tracker::launch_app;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, SHGetKnownFolderItem,
    KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Debug, Clone)]
pub struct CatalogApp {
    /// Normalized unique identifier (`shell:AppsFolder\<id>` lowercase) used for pin/hide matching.
    pub id: String,
    pub name: String,
    pub name_lower: String,
    /// Launch target passed to `launch_catalog_app` (typically `shell:AppsFolder\<AUMID>`).
    pub launch_target: String,
    /// True for uninstallers, updaters, recovery helpers, and legacy admin tools.
    pub is_noise: bool,
}

#[derive(Default)]
struct CatalogState {
    loaded: bool,
    apps: Vec<CatalogApp>,
}

/// Cheaply cloneable handle to the shared background-loaded application catalog.
#[derive(Clone, Default)]
pub struct SharedAppsCatalog {
    inner: Arc<RwLock<CatalogState>>,
}

impl SharedAppsCatalog {
    /// Spawns a single background STA thread to enumerate `FOLDERID_AppsFolder`
    /// and posts `notify_msg` to `notify_hwnd` once ready.
    pub fn start(notify_hwnd: HWND, notify_msg: u32) -> Self {
        let catalog = Self::default();
        catalog.refresh_async(notify_hwnd, notify_msg);
        catalog
    }

    pub fn refresh_async(&self, notify_hwnd: HWND, notify_msg: u32) {
        let inner = Arc::clone(&self.inner);
        let hwnd_raw = notify_hwnd.0 as isize;
        let _ = thread::Builder::new()
            .name("pilldock-apps-catalog".to_string())
            .spawn(move || {
                let com_ok =
                    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                let apps = enumerate_apps_folder_or_fallback();
                if com_ok {
                    unsafe { CoUninitialize() };
                }
                if let Ok(mut guard) = inner.write() {
                    guard.apps = apps;
                    guard.loaded = true;
                }
                if hwnd_raw != 0 {
                    unsafe {
                        let h = HWND(hwnd_raw as *mut std::ffi::c_void);
                        let _ = PostMessageW(h, notify_msg, WPARAM(0), LPARAM(0));
                    }
                }
            });
    }

    pub fn is_loaded(&self) -> bool {
        self.inner.read().map(|s| s.loaded).unwrap_or(false)
    }

    pub fn snapshot(&self) -> Vec<CatalogApp> {
        self.inner
            .read()
            .map(|s| s.apps.clone())
            .unwrap_or_default()
    }
}

/// Launches either a `shell:AppsFolder\<id>` entry (UWP/Store/Win32 via `explorer.exe`)
/// or a classic executable/shortcut/URI via `windows_tracker::launch_app`.
pub fn launch_catalog_app(launch_target: &str, args: &str) {
    launch_app(launch_target, args);
}

pub fn normalize_app_id(id: &str) -> String {
    id.trim().replace('/', "\\").to_lowercase()
}

/// Identifies system clutter, uninstallers, updaters, and legacy admin shortcuts that
/// users typically want hidden from Start when "Nascondi utility di sistema e updater" is enabled.
pub fn is_system_utility_noise(name_lower: &str, parsing_id: &str) -> bool {
    const NAME_SUBSTRINGS: &[&str] = &[
        "uninstall",
        "disinstall",
        "rimuovi",
        "readme",
        "leggimi",
        "release notes",
        "note di rilascio",
        "changelog",
        "license",
        "licenza",
        "app recovery",
        "aggiornamenti",
        "updater",
        "update tool",
        "window spy",
        "administrative tools",
        "strumenti di amministrazione",
        "component services",
        "servizi componenti",
        "odbc data sources",
        "origini dati odbc",
        "iscsi initiator",
        "iniziatore iscsi",
        "recovery drive",
        "unità di ripristino",
        "windows memory diagnostic",
        "diagnostica memoria windows",
        "defragment",
        "deframmenta",
        "ottimizza unità",
        "disk cleanup",
        "pulizia disco",
        "character map",
        "mappa caratteri",
        "steps recorder",
        "registrazione azioni",
        "live captions",
        "help",
        "website",
        "visit website",
        "sito web",
        "documentation",
        "manual",
        "report a bug",
        "bug report",
        "crash reporter",
        "diagnostic",
        "telemetry",
    ];
    if NAME_SUBSTRINGS.iter().any(|kw| name_lower.contains(kw)) {
        return true;
    }

    let id_lower = parsing_id.to_ascii_lowercase();
    const ID_SUBSTRINGS: &[&str] = &[
        "dfrgui",
        "comexp.msc",
        "odbcad32",
        "iscsicpl",
        "mdsched",
        "cleanmgr",
        "charmap",
        "psr.exe",
        "recdisc",
        "recoverydrive",
        "unins000",
        "uninstall",
        "updater",
        "apprecovery",
        "\\startup\\",
    ];
    ID_SUBSTRINGS.iter().any(|kw| id_lower.contains(kw))
}

fn enumerate_apps_folder_or_fallback() -> Vec<CatalogApp> {
    if let Some(apps) = enumerate_apps_folder() {
        if !apps.is_empty() {
            return apps;
        }
    }
    fallback_scan_start_lnk()
}

fn enumerate_apps_folder() -> Option<Vec<CatalogApp>> {
    unsafe {
        let folder: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None).ok()?;
        let enumerator: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems).ok()?;

        let mut apps = Vec::new();
        let mut seen_ids = HashSet::new();
        let mut seen_names = HashSet::new();
        let mut batch: [Option<IShellItem>; 32] = Default::default();

        loop {
            let mut fetched = 0u32;
            let hr = enumerator.Next(&mut batch, Some(&mut fetched));
            if fetched == 0 {
                break;
            }
            for slot in batch.iter_mut().take(fetched as usize) {
                let Some(item) = slot.take() else {
                    continue;
                };
                let Some(name) = shell_display_name(&item, SIGDN_NORMALDISPLAY) else {
                    continue;
                };
                let name = name.trim().to_string();
                if name.is_empty() {
                    continue;
                }
                let Some(parsing_id) = shell_display_name(&item, SIGDN_PARENTRELATIVEPARSING) else {
                    continue;
                };
                let parsing_id = parsing_id.trim();
                if parsing_id.is_empty() {
                    continue;
                }

                let launch_target = format!("shell:AppsFolder\\{}", parsing_id);
                let id = normalize_app_id(&launch_target);
                let name_lower = name.to_lowercase();
                if !seen_ids.insert(id.clone()) || !seen_names.insert(name_lower.clone()) {
                    continue;
                }
                let is_noise = is_system_utility_noise(&name_lower, parsing_id);
                apps.push(CatalogApp {
                    id,
                    name,
                    name_lower,
                    launch_target,
                    is_noise,
                });
            }
            if hr.is_err() || (fetched as usize) < batch.len() {
                break;
            }
        }

        apps.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
        Some(apps)
    }
}

unsafe fn shell_display_name(
    item: &IShellItem,
    sigdn: windows::Win32::UI::Shell::SIGDN,
) -> Option<String> {
    let pwstr = item.GetDisplayName(sigdn).ok()?;
    let s = pwstr.to_string().ok();
    CoTaskMemFree(Some(pwstr.0 as *const std::ffi::c_void));
    s
}

/// Safe fallback if `FOLDERID_AppsFolder` is unavailable: scans Start Menu `.lnk`
/// while explicitly excluding `Startup` folders.
fn fallback_scan_start_lnk() -> Vec<CatalogApp> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(pd) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs"));
    }

    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for root in roots {
        collect_lnk_clean(&root, &mut seen, &mut apps, 0);
    }
    apps.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
    apps
}

fn collect_lnk_clean(
    dir: &Path,
    seen: &mut HashSet<String>,
    out: &mut Vec<CatalogApp>,
    depth: u8,
) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let folder_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if folder_name == "startup" || folder_name == "esecuzione automatica" {
                continue;
            }
            collect_lnk_clean(&path, seen, out, depth + 1);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let name_lower = stem.to_lowercase();
            let pstr = path.to_string_lossy().to_string();
            let id = normalize_app_id(&pstr);
            if seen.insert(name_lower.clone()) {
                let is_noise = is_system_utility_noise(&name_lower, &pstr);
                out.push(CatalogApp {
                    id,
                    name: stem.to_string(),
                    name_lower,
                    launch_target: pstr,
                    is_noise,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_filter_catches_uninstallers_updaters_and_legacy_tools() {
        assert!(is_system_utility_noise("aggiornamenti ea app", "EA.Updater"));
        assert!(is_system_utility_noise("app recovery", "EA.AppRecovery"));
        assert!(is_system_utility_noise("component services", "comexp.msc"));
        assert!(is_system_utility_noise("ottimizza unità", "dfrgui.exe"));
        assert!(is_system_utility_noise("window spy", "AutoHotkey.WindowSpy"));
        assert!(is_system_utility_noise("disinstalla discord", "Discord.Uninst"));
        assert!(!is_system_utility_noise("calcolatrice", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
        assert!(!is_system_utility_noise("spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(!is_system_utility_noise("visual studio code", "Microsoft.VisualStudioCode"));
    }

    #[test]
    fn normalize_app_id_lowercases_and_unifies_slashes() {
        assert_eq!(
            normalize_app_id("  shell:AppsFolder/Microsoft.WindowsStore_8wekyb3d8bbwe!App "),
            "shell:appsfolder\\microsoft.windowsstore_8wekyb3d8bbwe!app"
        );
    }
}
