use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;

use directories::BaseDirs;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, FILETIME, LocalFree,
};
use windows_sys::Win32::Graphics::Gdi::{
    AddFontResourceW, DEFAULT_CHARSET, EnumFontFamiliesExW, GetDC, LOGFONTW, ReleaseDC,
    RemoveFontResourceW, TEXTMETRICW,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW,
    RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW,
};
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_FONTCHANGE,
};
use yafa_core::FontFormat;

use crate::error::{OsError, Result};
use crate::font_files::{files_in, is_font_file, list_managed};
use crate::sync::{files_match, remove_dir_if_empty};
use crate::types::{
    ActivationFailure, ActivationReport, ActivationTarget, DeactivationReport, ManagedActiveFont,
    OsFontManager, Removal, SystemFontOrigin, not_removable,
};
use crate::win_path::{self, to_wide_null};

pub const DEFAULT_FONTS_REG_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts";

/// Well-known locale-independent SID for `NT SERVICE\TrustedInstaller`, which owns
/// Windows OS-bundled fonts under `%WINDIR%\Fonts`.
const TRUSTED_INSTALLER_SID: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

/// Windows per-user font activation manager.
///
/// Copies active files into `%LOCALAPPDATA%\Microsoft\Windows\Fonts\yafa\` (keeping
/// `YafaFonts/library/` 100% unlocked), registers them in `HKCU`, calls
/// `AddFontResourceW` / `RemoveFontResourceW`, and broadcasts `WM_FONTCHANGE`.
#[derive(Debug, Clone)]
pub struct WindowsFontManager {
    yafa_fonts_dir: PathBuf,
    registry_subkey: String,
}

impl WindowsFontManager {
    /// Creates a manager targeting the standard Windows per-user fonts folder and HKCU key.
    pub fn new() -> Result<Self> {
        let base = BaseDirs::new()
            .ok_or_else(|| OsError::Config("could not determine LOCALAPPDATA directory".into()))?;
        let yafa_fonts_dir = base
            .cache_dir()
            .join("Microsoft")
            .join("Windows")
            .join("Fonts")
            .join("yafa");
        Ok(Self {
            yafa_fonts_dir,
            registry_subkey: DEFAULT_FONTS_REG_SUBKEY.to_string(),
        })
    }

    /// Creates a manager with an explicit fonts folder and HKCU registry subkey (useful for tests).
    pub fn with_config(yafa_fonts_dir: PathBuf, registry_subkey: impl Into<String>) -> Self {
        Self {
            yafa_fonts_dir,
            registry_subkey: registry_subkey.into(),
        }
    }

    pub fn yafa_fonts_dir(&self) -> &Path {
        &self.yafa_fonts_dir
    }

    pub fn registry_subkey(&self) -> &str {
        &self.registry_subkey
    }

    fn registry_value_name(target: &ActivationTarget) -> String {
        let raw_label = target
            .display_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&target.filename);
        let label = raw_label.replace('\0', "");
        let slug = target.family_slug.replace('\0', "");
        let file = target.filename.replace('\0', "");
        let format_tag = match target.format {
            FontFormat::Ttf => "TrueType",
            FontFormat::Otf => "OpenType",
        };
        format!("{label} ({format_tag}) [yafa:{slug}/{file}]")
    }

    /// Copies, registers and loads one font. Returns `None` if it was already active.
    /// Leaves no partial copy or registry value behind on failure.
    fn activate_one(
        &self,
        hkey: HKEY,
        target: &ActivationTarget,
        existing_reg_paths: &mut HashSet<String>,
    ) -> Result<Option<PathBuf>> {
        let family_dir = self.yafa_fonts_dir.join(&target.family_slug);
        fs::create_dir_all(&family_dir).map_err(|e| OsError::io(&family_dir, e))?;

        let active_path = family_dir.join(&target.filename);
        let norm_active_path = win_path::key(&active_path);
        let was_present = active_path.exists();
        if was_present && existing_reg_paths.contains(&norm_active_path) {
            return Ok(None);
        }

        let discard_new_copy = || {
            if !was_present {
                let _ = fs::remove_file(&active_path);
                let _ = remove_dir_if_empty(&family_dir);
            }
        };

        // A copy left over from a locked deactivation may be outdated. If it is still locked,
        // keep using it; the next sync notices the difference and tries again.
        let needs_copy =
            !was_present || !files_match(&target.source_path, &active_path).unwrap_or(true);
        if needs_copy
            && let Err(err) = fs::copy(&target.source_path, &active_path)
            && !was_present
        {
            discard_new_copy();
            return Err(OsError::io(&active_path, err));
        }

        let value_name = Self::registry_value_name(target);
        if let Err(err) = set_reg_sz(hkey, &value_name, &active_path.to_string_lossy()) {
            discard_new_copy();
            return Err(err);
        }

        let wide_path = to_wide_null(&active_path);
        let added = unsafe { AddFontResourceW(wide_path.as_ptr()) };
        if added == 0 {
            let wide_name = to_wide_null(&value_name);
            unsafe {
                RegDeleteValueW(hkey, wide_name.as_ptr());
            }
            discard_new_copy();
            return Err(OsError::Config("Windows rejected this font file".into()));
        }

        existing_reg_paths.insert(norm_active_path);
        Ok(Some(active_path))
    }
}

impl OsFontManager for WindowsFontManager {
    fn activate_fonts(&self, targets: &[ActivationTarget]) -> Result<ActivationReport> {
        let mut report = ActivationReport::default();
        if targets.is_empty() {
            return Ok(report);
        }

        fs::create_dir_all(&self.yafa_fonts_dir)
            .map_err(|e| OsError::io(&self.yafa_fonts_dir, e))?;

        let hkey = create_or_open_reg_key(HKEY_CURRENT_USER, &self.registry_subkey)?;
        let _guard = RegKeyGuard(hkey);

        let mut existing_reg_paths: HashSet<String> = enum_reg_string_values(hkey)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, val)| win_path::key(Path::new(&val)))
            .collect();

        for target in targets {
            match self.activate_one(hkey, target, &mut existing_reg_paths) {
                Ok(Some(active_path)) => report.activated.push(active_path),
                Ok(None) => report.skipped_already_active += 1,
                Err(err) => report.failed.push(ActivationFailure {
                    family_slug: target.family_slug.clone(),
                    filename: target.filename.clone(),
                    reason: err.to_string(),
                }),
            }
        }

        Ok(report)
    }

    fn deactivate_fonts(&self, targets: &[(String, String)]) -> Result<DeactivationReport> {
        let mut report = DeactivationReport::default();
        if targets.is_empty() {
            return Ok(report);
        }

        // Open and enumerate HKCU once for the entire batch instead of O(N * M) per font.
        let reg_key = open_reg_key(
            HKEY_CURRENT_USER,
            &self.registry_subkey,
            KEY_READ | KEY_WRITE,
        )?;
        let _reg_guard = reg_key.map(RegKeyGuard);
        let mut reg_names_by_path: HashMap<String, Vec<String>> = HashMap::new();
        if let Some(hkey) = reg_key {
            for (name, value) in enum_reg_string_values(hkey)? {
                reg_names_by_path
                    .entry(win_path::key(Path::new(&value)))
                    .or_default()
                    .push(name);
            }
        }

        for (family_slug, filename) in targets {
            let family_dir = self.yafa_fonts_dir.join(family_slug);
            let active_path = family_dir.join(filename);
            let wide_path = to_wide_null(&active_path);

            unsafe {
                RemoveFontResourceW(wide_path.as_ptr());
            }
            if let Some(hkey) = reg_key
                && let Some(names) = reg_names_by_path.remove(&win_path::key(&active_path))
            {
                for name in names {
                    let wide_name = to_wide_null(&name);
                    let status = unsafe { RegDeleteValueW(hkey, wide_name.as_ptr()) };
                    if !matches!(status, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND) {
                        report.failed.push(ActivationFailure {
                            family_slug: family_slug.clone(),
                            filename: filename.clone(),
                            reason: OsError::Win32 {
                                operation: "RegDeleteValueW",
                                code: status,
                            }
                            .to_string(),
                        });
                    }
                }
            }

            if active_path.exists() {
                match fs::remove_file(&active_path) {
                    Ok(()) => {
                        let _ = remove_dir_if_empty(&family_dir);
                        report.deactivated.push(active_path);
                    }
                    Err(_) => {
                        // Locked by an open app; caller persists this into `pending_cleanup`.
                        report.pending_cleanup.push(active_path);
                    }
                }
            } else {
                let _ = remove_dir_if_empty(&family_dir);
            }
        }

        Ok(report)
    }

    fn list_active_managed(&self) -> Result<Vec<ManagedActiveFont>> {
        // Open HKCU once so `sync_active_fonts` can detect on-disk copies whose registry entry
        // is missing (e.g. after a `cache.db` reset or failed reactivation).
        let registered_paths: HashSet<String> =
            open_reg_key(HKEY_CURRENT_USER, &self.registry_subkey, KEY_READ)
                .ok()
                .flatten()
                .map(|hkey| {
                    let _guard = RegKeyGuard(hkey);
                    enum_reg_string_values(hkey)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(_, val)| win_path::key(Path::new(&val)))
                        .collect()
                })
                .unwrap_or_default();

        list_managed(&self.yafa_fonts_dir, |path| {
            registered_paths.contains(&win_path::key(path))
        })
    }

    fn system_font_files(&self) -> Result<Vec<(PathBuf, SystemFontOrigin)>> {
        let excluded_prefix = win_path::key(&self.yafa_fonts_dir);
        let excluded_prefix_sep = format!("{excluded_prefix}\\");
        let windows_fonts_dir = windows_system_fonts_dir();
        let windows_fonts_norm = win_path::key(&windows_fonts_dir);
        let windows_fonts_sep = format!("{windows_fonts_norm}\\");
        let mut candidate_paths: Vec<PathBuf> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        let mut push_path = |path: PathBuf, known_file: bool| {
            let norm = win_path::key(&path);
            if norm == excluded_prefix || norm.starts_with(&excluded_prefix_sep) {
                return;
            }
            if !is_font_file(&path) {
                return;
            }
            if seen.insert(norm) && (known_file || path.is_file()) {
                candidate_paths.push(path);
            }
        };

        // 1. Standard system fonts folder and user fonts folder (excluding `yafa\`).
        let user_fonts_dir =
            BaseDirs::new().map(|base| base.cache_dir().join(r"Microsoft\Windows\Fonts"));
        for dir in [Some(&windows_fonts_dir), user_fonts_dir.as_ref()]
            .into_iter()
            .flatten()
        {
            for path in files_in(dir, 2) {
                push_path(path, true);
            }
        }

        // 2. HKLM and HKCU font registry entries.
        for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            if let Ok(Some(hkey)) = open_reg_key(root, DEFAULT_FONTS_REG_SUBKEY, KEY_READ) {
                let _guard = RegKeyGuard(hkey);
                if let Ok(values) = enum_reg_string_values(hkey) {
                    for (_, raw_path) in values {
                        let p = PathBuf::from(&raw_path);
                        let resolved = if p.is_absolute() {
                            p
                        } else {
                            windows_fonts_dir.join(p)
                        };
                        push_path(resolved, false);
                    }
                }
            }
        }

        Ok(candidate_paths
            .into_iter()
            .map(|path| {
                let origin = classify_windows_font_origin(&path, &windows_fonts_sep);
                (path, origin)
            })
            .collect())
    }

    /// Yafa's own fonts leave no trace in it, although they are registered in the same place.
    fn system_fonts_stamp(&self) -> Option<u64> {
        let mut stamp = DefaultHasher::new();
        let user_fonts = self.yafa_fonts_dir.parent()?;
        for folder in [windows_system_fonts_dir().as_path(), user_fonts] {
            let time = fs::metadata(folder).and_then(|meta| meta.modified());
            time.ok().hash(&mut stamp);
        }
        if let Some(hkey) =
            open_reg_key(HKEY_LOCAL_MACHINE, DEFAULT_FONTS_REG_SUBKEY, KEY_READ).ok()?
        {
            last_change(RegKeyGuard(hkey).0).hash(&mut stamp);
        }
        if let Some(hkey) = open_reg_key(HKEY_CURRENT_USER, &self.registry_subkey, KEY_READ).ok()? {
            let _guard = RegKeyGuard(hkey);
            let own = format!("{}\\", win_path::key(&self.yafa_fonts_dir));
            let values = enum_reg_string_values(hkey).ok()?.into_iter();
            let mut paths: Vec<String> = values
                .map(|(_, path)| win_path::key(Path::new(&path)))
                .filter(|path| !path.starts_with(&own))
                .collect();
            paths.sort();
            paths.hash(&mut stamp);
        }
        Some(stamp.finish())
    }

    /// Directly in the font folder of the user is where Windows puts the fonts that are not
    /// installed for all users. Subfolders belong to other font managers.
    fn removal_of(&self, path: &Path) -> Removal {
        let Some(folder) = path.parent().map(win_path::key) else {
            return Removal::Never;
        };
        if Some(&folder) == self.yafa_fonts_dir.parent().map(win_path::key).as_ref() {
            Removal::Allowed
        } else if folder == win_path::key(&windows_system_fonts_dir()) && !came_with_windows(path) {
            Removal::NeedsAdmin
        } else {
            Removal::Never
        }
    }

    fn remove_system_font(
        &self,
        path: &Path,
        trash: &mut dyn FnMut(&Path) -> Result<()>,
    ) -> Result<()> {
        if self.removal_of(path) != Removal::Allowed {
            return Err(not_removable(path));
        }
        let folder = windows_system_fonts_dir();
        unregister_and_remove(
            HKEY_CURRENT_USER,
            &self.registry_subkey,
            &folder,
            path,
            trash,
        )
    }

    fn remove_for_everyone(&self, paths: &[PathBuf]) -> Result<()> {
        let is_not_ours =
            |path: &&PathBuf| path.exists() && self.removal_of(path) != Removal::NeedsAdmin;
        match paths.iter().find(is_not_ours) {
            Some(path) => Err(not_removable(path)),
            None => crate::admin::remove_for_everyone(paths),
        }
    }

    fn flush_os_cache(&self) -> Result<()> {
        unsafe {
            let mut _result = 0usize;
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_FONTCHANGE,
                0,
                0,
                SMTO_ABORTIFHUNG,
                500,
                &mut _result,
            );
        }
        Ok(())
    }
}

/// Takes a font away from all programs and lets `remove` have its file. If that fails, everything
/// is as before. File names without a folder in the registry refer to `fonts_folder`.
pub(crate) fn unregister_and_remove(
    root: HKEY,
    subkey: &str,
    fonts_folder: &Path,
    path: &Path,
    remove: &mut dyn FnMut(&Path) -> Result<()>,
) -> Result<()> {
    // Every program that loaded the font as well has to let go of it once.
    const MAX_LOADED: usize = 32;

    let reg_key = open_reg_key(root, subkey, KEY_READ | KEY_WRITE)?;
    let _guard = reg_key.map(RegKeyGuard);
    let mut entries = Vec::new();
    if let Some(hkey) = reg_key {
        entries = enum_reg_string_values(hkey)?;
        let key = win_path::key(path);
        entries.retain(|(_, value)| win_path::key(&fonts_folder.join(value)) == key);
    }

    let unregister = || {
        for (name, _) in &entries {
            let wide_name = to_wide_null(name);
            let status =
                unsafe { RegDeleteValueW(reg_key.unwrap_or_default(), wide_name.as_ptr()) };
            if !matches!(status, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND) {
                return Err(OsError::Win32 {
                    operation: "RegDeleteValueW",
                    code: status,
                });
            }
        }
        Ok(())
    };
    let wide_path = to_wide_null(path);
    let mut was_loaded = false;
    let result = unregister().and_then(|()| {
        for _ in 0..MAX_LOADED {
            if unsafe { RemoveFontResourceW(wide_path.as_ptr()) } == 0 {
                break;
            }
            was_loaded = true;
        }
        remove(path)
    });
    if result.is_err() {
        if let Some(hkey) = reg_key {
            for (name, value) in &entries {
                let _ = set_reg_sz(hkey, name, value);
            }
        }
        if was_loaded {
            unsafe { AddFontResourceW(wide_path.as_ptr()) };
        }
    }
    result
}

/// Checks whether Windows GDI currently enumerates `family_name` as a loaded font family.
pub fn is_font_family_loaded_in_gdi(family_name: &str) -> bool {
    struct SearchState {
        found: bool,
    }

    unsafe extern "system" fn enum_cb(
        _lf: *const LOGFONTW,
        _ntm: *const TEXTMETRICW,
        _font_type: u32,
        lparam: isize,
    ) -> i32 {
        let state = unsafe { &mut *(lparam as *mut SearchState) };
        state.found = true;
        0 // stop enumeration
    }

    let hdc = unsafe { GetDC(ptr::null_mut()) };
    if hdc.is_null() {
        return false;
    }

    let mut lf: LOGFONTW = unsafe { std::mem::zeroed() };
    lf.lfCharSet = DEFAULT_CHARSET;
    let wide_name: Vec<u16> = OsStr::new(family_name).encode_wide().collect();
    let copy_len = wide_name.len().min(lf.lfFaceName.len() - 1);
    lf.lfFaceName[..copy_len].copy_from_slice(&wide_name[..copy_len]);

    let mut state = SearchState { found: false };
    unsafe {
        EnumFontFamiliesExW(
            hdc,
            &lf,
            Some(enum_cb),
            (&mut state as *mut SearchState) as isize,
            0,
        );
        ReleaseDC(ptr::null_mut(), hdc);
    }

    state.found
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn create_or_open_reg_key(root: HKEY, subkey: &str) -> Result<HKEY> {
    let wide_subkey = to_wide_null(subkey);
    let mut hkey: HKEY = ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            wide_subkey.as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            ptr::null(),
            &mut hkey,
            ptr::null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(OsError::Win32 {
            operation: "RegCreateKeyExW",
            code: status,
        });
    }
    Ok(hkey)
}

fn open_reg_key(root: HKEY, subkey: &str, access: u32) -> Result<Option<HKEY>> {
    let wide_subkey = to_wide_null(subkey);
    let mut hkey: HKEY = ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, wide_subkey.as_ptr(), 0, access, &mut hkey) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(OsError::Win32 {
            operation: "RegOpenKeyExW",
            code: status,
        });
    }
    Ok(Some(hkey))
}

fn set_reg_sz(hkey: HKEY, name: &str, value: &str) -> Result<()> {
    let wide_name = to_wide_null(name);
    let wide_value = to_wide_null(value);
    let byte_len = (wide_value.len() * std::mem::size_of::<u16>()) as u32;
    let status = unsafe {
        RegSetValueExW(
            hkey,
            wide_name.as_ptr(),
            0,
            REG_SZ,
            wide_value.as_ptr() as *const u8,
            byte_len,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(OsError::Win32 {
            operation: "RegSetValueExW",
            code: status,
        });
    }
    Ok(())
}

fn enum_reg_string_values(hkey: HKEY) -> Result<Vec<(String, String)>> {
    let mut values = Vec::new();
    let mut index = 0u32;
    let mut name_buf = vec![0u16; 1024];
    let mut data_buf = vec![0u8; 4096];

    loop {
        let mut name_len = name_buf.len() as u32;
        let mut data_len = data_buf.len() as u32;
        let mut value_type = 0u32;

        let status = unsafe {
            RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null_mut(),
                &mut value_type,
                data_buf.as_mut_ptr(),
                &mut data_len,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status == ERROR_MORE_DATA {
            if name_len as usize >= name_buf.len() - 1 {
                name_buf.resize(name_buf.len().saturating_mul(2), 0);
            }
            if data_len as usize > data_buf.len() {
                data_buf.resize(data_len as usize, 0);
            } else {
                data_buf.resize(data_buf.len().saturating_mul(2), 0);
            }
            continue;
        }
        if status != ERROR_SUCCESS {
            index += 1;
            continue;
        }

        if value_type == REG_SZ || value_type == REG_EXPAND_SZ {
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let word_count = (data_len as usize) / 2;
            let words: Vec<u16> = data_buf[..word_count * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|&w| w != 0)
                .collect();
            let raw_value = String::from_utf16_lossy(&words);
            let value = if value_type == REG_EXPAND_SZ {
                expand_env_strings(&raw_value).unwrap_or(raw_value)
            } else {
                raw_value
            };
            values.push((name, value));
        }

        index += 1;
    }

    Ok(values)
}

fn expand_env_strings(input: &str) -> Option<String> {
    let wide = to_wide_null(input);
    let required = unsafe { ExpandEnvironmentStringsW(wide.as_ptr(), ptr::null_mut(), 0) };
    if required == 0 {
        return None;
    }
    let mut buf = vec![0u16; required as usize];
    let written = unsafe { ExpandEnvironmentStringsW(wide.as_ptr(), buf.as_mut_ptr(), required) };
    if written == 0 || written > required {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Asks Windows, because every program can change the environment variables of the user.
pub(crate) fn windows_dir() -> PathBuf {
    let mut buffer = [0_u16; 512];
    // SAFETY: The size is the one of the buffer.
    let len =
        unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    match buffer.get(..len) {
        Some(path) if len > 0 => PathBuf::from(OsString::from_wide(path)),
        _ => PathBuf::from(r"C:\Windows"),
    }
}

fn windows_system_fonts_dir() -> PathBuf {
    windows_dir().join("Fonts")
}

/// When something in this key was changed last.
fn last_change(hkey: HKEY) -> Option<(u32, u32)> {
    let mut time = FILETIME::default();
    let none = ptr::null_mut;
    // SAFETY: Everything but the time may be left out.
    let status = unsafe {
        RegQueryInfoKeyW(
            hkey,
            ptr::null_mut(),
            none(),
            ptr::null(),
            none(),
            none(),
            none(),
            none(),
            none(),
            none(),
            none(),
            &mut time,
        )
    };
    (status == ERROR_SUCCESS).then_some((time.dwHighDateTime, time.dwLowDateTime))
}

/// Classifies a discovered Windows font as built-in OS (`OsBundled`) or pre-existing
/// user/third-party (`UserInstalled`).
///
/// - Fonts outside `%WINDIR%\Fonts` (e.g. `%LOCALAPPDATA%\Microsoft\Windows\Fonts` or custom
///   HKCU paths) are always `UserInstalled`.
/// - Fonts inside `%WINDIR%\Fonts` are `OsBundled` if they [`came_with_windows`].
fn classify_windows_font_origin(path: &Path, windows_fonts_sep: &str) -> SystemFontOrigin {
    let norm = win_path::key(path);
    if !norm.starts_with(windows_fonts_sep) {
        return SystemFontOrigin::UserInstalled;
    }

    if came_with_windows(path) {
        SystemFontOrigin::OsBundled
    } else {
        SystemFontOrigin::UserInstalled
    }
}

/// Whether a file in the font folder of Windows is a part of Windows. Those belong to
/// `NT SERVICE\TrustedInstaller`, while the files of users, administrators and installers
/// (`SYSTEM`) don't. In case of doubt it is a part of Windows.
pub(crate) fn came_with_windows(path: &Path) -> bool {
    // These have the wrong owner.
    const OTHERS: [&str; 2] = ["cascadiacode.ttf", "cascadiamono.ttf"];
    let name = path.file_name().unwrap_or_default();
    OTHERS.iter().any(|other| name.eq_ignore_ascii_case(other))
        || is_owned_by_trusted_installer(path) != Some(false)
}

/// Process-lifetime parsed binary SID for `NT SERVICE\TrustedInstaller`, avoiding per-file
/// UTF-16/UTF-8 string allocations during `%WINDIR%\Fonts` ownership checks.
struct CachedSid(usize);

fn trusted_installer_sid() -> Option<PSID> {
    static SID: OnceLock<Option<CachedSid>> = OnceLock::new();
    let cached = SID.get_or_init(|| {
        let wide = to_wide_null(TRUSTED_INSTALLER_SID);
        let mut sid: PSID = ptr::null_mut();
        let ok = unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut sid) };
        if ok != 0 && !sid.is_null() {
            Some(CachedSid(sid as usize))
        } else {
            None
        }
    });
    cached.as_ref().map(|s| s.0 as PSID)
}

fn is_owned_by_trusted_installer(path: &Path) -> Option<bool> {
    let ti_sid = trusted_installer_sid()?;
    let wide = to_wide_null(path);
    let mut owner_sid: PSID = ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
    let status = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner_sid,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut sd,
        )
    };
    if status != ERROR_SUCCESS || sd.is_null() {
        return None;
    }

    let result = if !owner_sid.is_null() {
        Some(unsafe { EqualSid(owner_sid, ti_sid) } != 0)
    } else {
        None
    };

    unsafe {
        LocalFree(sd as _);
    }
    result
}

#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    pub(crate) fn write_value(root: HKEY, subkey: &str, name: &str, value: &str) {
        let hkey = RegKeyGuard(create_or_open_reg_key(root, subkey).unwrap());
        set_reg_sz(hkey.0, name, value).unwrap();
    }

    pub(crate) fn read_values(root: HKEY, subkey: &str) -> Vec<String> {
        let hkey = RegKeyGuard(open_reg_key(root, subkey, KEY_READ).unwrap().unwrap());
        let values = enum_reg_string_values(hkey.0).unwrap();
        values.into_iter().map(|(_, value)| value).collect()
    }
}
