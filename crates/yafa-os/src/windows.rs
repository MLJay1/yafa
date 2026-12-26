use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;

use directories::BaseDirs;
use walkdir::WalkDir;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, LocalFree,
};
use windows_sys::Win32::Graphics::Gdi::{
    AddFontResourceW, DEFAULT_CHARSET, EnumFontFamiliesExW, GetDC, LOGFONTW, ReleaseDC,
    RemoveFontResourceW, TEXTMETRICW,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW,
    RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_FONTCHANGE,
};
use yafa_core::{FontFormat, parse_font_file};

use crate::error::{OsError, Result};
use crate::sync::{files_match, remove_dir_if_empty};
use crate::types::{
    ActivationFailure, ActivationReport, ActivationTarget, DeactivationReport, ManagedActiveFont,
    OsFontManager, SystemFontEntry, SystemFontOrigin,
};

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
        let label = target
            .display_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&target.filename);
        let format_tag = match target.format {
            FontFormat::Ttf => "TrueType",
            FontFormat::Otf => "OpenType",
        };
        format!("{label} ({format_tag}) [yafa]")
    }

    /// Copies, registers and loads one font. Returns `None` if it was already active.
    /// Leaves no partial copy or registry value behind on failure.
    fn activate_one(
        &self,
        hkey: HKEY,
        target: &ActivationTarget,
        existing_reg_paths: &HashSet<String>,
    ) -> Result<Option<PathBuf>> {
        let family_dir = self.yafa_fonts_dir.join(&target.family_slug);
        fs::create_dir_all(&family_dir).map_err(|e| OsError::io(&family_dir, e))?;

        let active_path = family_dir.join(&target.filename);
        let was_present = active_path.exists();
        if was_present && existing_reg_paths.contains(&normalize_win_path(&active_path)) {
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

        Ok(Some(active_path))
    }

    fn remove_registry_entries_for_path(&self, active_path: &Path) -> Result<()> {
        let target_norm = normalize_win_path(active_path);
        let Some(hkey) = open_reg_key(
            HKEY_CURRENT_USER,
            &self.registry_subkey,
            KEY_READ | KEY_WRITE,
        )?
        else {
            return Ok(());
        };
        let _guard = RegKeyGuard(hkey);

        let mut to_delete = Vec::new();
        for (name, value) in enum_reg_string_values(hkey)? {
            if normalize_win_path(Path::new(&value)) == target_norm {
                to_delete.push(name);
            }
        }

        for name in to_delete {
            let wide_name = to_wide_null(&name);
            let status = unsafe { RegDeleteValueW(hkey, wide_name.as_ptr()) };
            if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
                return Err(OsError::Win32 {
                    operation: "RegDeleteValueW",
                    code: status,
                });
            }
        }

        Ok(())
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

        let existing_reg_paths: HashSet<String> = enum_reg_string_values(hkey)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, val)| normalize_win_path(Path::new(&val)))
            .collect();

        for target in targets {
            match self.activate_one(hkey, target, &existing_reg_paths) {
                Ok(Some(active_path)) => report.activated.push(active_path),
                Ok(None) => report.skipped_already_active += 1,
                Err(err) => report.failed.push(ActivationFailure {
                    family_slug: target.family_slug.clone(),
                    filename: target.filename.clone(),
                    reason: err.to_string(),
                }),
            }
        }

        if !report.activated.is_empty() {
            self.flush_os_cache()?;
        }

        Ok(report)
    }

    fn deactivate_fonts(&self, targets: &[(String, String)]) -> Result<DeactivationReport> {
        let mut report = DeactivationReport::default();
        if targets.is_empty() {
            return Ok(report);
        }

        let mut any_changed = false;
        for (family_slug, filename) in targets {
            let family_dir = self.yafa_fonts_dir.join(family_slug);
            let active_path = family_dir.join(filename);
            let wide_path = to_wide_null(&active_path);

            unsafe {
                RemoveFontResourceW(wide_path.as_ptr());
            }
            if let Err(err) = self.remove_registry_entries_for_path(&active_path) {
                report.failed.push(ActivationFailure {
                    family_slug: family_slug.clone(),
                    filename: filename.clone(),
                    reason: err.to_string(),
                });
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
                any_changed = true;
            } else {
                let _ = remove_dir_if_empty(&family_dir);
                any_changed = true;
            }
        }

        if any_changed {
            self.flush_os_cache()?;
        }

        Ok(report)
    }

    fn list_active_managed(&self) -> Result<Vec<ManagedActiveFont>> {
        let mut entries = Vec::new();
        if !self.yafa_fonts_dir.exists() {
            return Ok(entries);
        }

        for fam_entry in
            fs::read_dir(&self.yafa_fonts_dir).map_err(|e| OsError::io(&self.yafa_fonts_dir, e))?
        {
            let fam_entry = fam_entry.map_err(|e| OsError::io(&self.yafa_fonts_dir, e))?;
            let fam_path = fam_entry.path();
            if !fam_path.is_dir() {
                continue;
            }
            let Some(family_slug) = fam_path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
            else {
                continue;
            };

            for file_entry in fs::read_dir(&fam_path).map_err(|e| OsError::io(&fam_path, e))? {
                let file_entry = file_entry.map_err(|e| OsError::io(&fam_path, e))?;
                let active_path = file_entry.path();
                if !active_path.is_file() {
                    continue;
                }
                let Some(filename) = active_path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                else {
                    continue;
                };
                entries.push(ManagedActiveFont {
                    family_slug: family_slug.clone(),
                    filename,
                    active_path,
                });
            }
        }

        Ok(entries)
    }

    fn discover_system_fonts(&self) -> Result<Vec<SystemFontEntry>> {
        let excluded_prefix = normalize_win_path(&self.yafa_fonts_dir);
        let excluded_prefix_sep = format!("{excluded_prefix}\\");
        let windows_fonts_dir = windows_system_fonts_dir();
        let windows_fonts_norm = normalize_win_path(&windows_fonts_dir);
        let windows_fonts_sep = format!("{windows_fonts_norm}\\");
        let mut candidate_paths: Vec<PathBuf> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        let mut push_path = |path: PathBuf| {
            let norm = normalize_win_path(&path);
            if norm == excluded_prefix || norm.starts_with(&excluded_prefix_sep) {
                return;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if !FontFormat::is_supported_font_extension(&ext) {
                return;
            }
            if seen.insert(norm) && path.is_file() {
                candidate_paths.push(path);
            }
        };

        // 1. Standard system fonts folder.
        if windows_fonts_dir.is_dir() {
            for entry in WalkDir::new(&windows_fonts_dir).max_depth(2) {
                if let Ok(e) = entry
                    && e.file_type().is_file()
                {
                    push_path(e.into_path());
                }
            }
        }

        // 2. User fonts folder (excluding `yafa\`).
        if let Some(base) = BaseDirs::new() {
            let user_fonts = base
                .cache_dir()
                .join("Microsoft")
                .join("Windows")
                .join("Fonts");
            if user_fonts.is_dir() {
                for entry in WalkDir::new(&user_fonts).max_depth(2) {
                    if let Ok(e) = entry
                        && e.file_type().is_file()
                    {
                        push_path(e.into_path());
                    }
                }
            }
        }

        // 3. HKLM and HKCU font registry entries.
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
                        push_path(resolved);
                    }
                }
            }
        }

        let mut results = Vec::new();
        for path in candidate_paths {
            let Ok(faces) = parse_font_file(&path) else {
                continue;
            };
            let origin = classify_windows_font_origin(&path, &windows_fonts_sep);
            for face in faces {
                results.push(SystemFontEntry {
                    family_name: face.family_name,
                    subfamily_name: face.subfamily_name,
                    designer: face.designer,
                    foundry: face.manufacturer,
                    path: path.clone(),
                    format: face.format,
                    is_variable: face.is_variable,
                    axes: face.axes,
                    weight: face.weight,
                    style: face.style,
                    origin,
                });
            }
        }

        Ok(results)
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
            let value = String::from_utf16_lossy(&words);
            values.push((name, value));
        }

        index += 1;
    }

    Ok(values)
}

fn to_wide_null(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

fn normalize_win_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn windows_system_fonts_dir() -> PathBuf {
    std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts")
}

/// Classifies a discovered Windows font as built-in OS (`OsBundled`) or pre-existing
/// user/third-party (`UserInstalled`).
///
/// - Fonts outside `%WINDIR%\Fonts` (e.g. `%LOCALAPPDATA%\Microsoft\Windows\Fonts` or custom
///   HKCU paths) are always `UserInstalled`.
/// - Fonts inside `%WINDIR%\Fonts` owned by `NT SERVICE\TrustedInstaller` are `OsBundled`;
///   files owned by users, Administrators, or third-party installers (`SYSTEM`) are `UserInstalled`.
fn classify_windows_font_origin(path: &Path, windows_fonts_sep: &str) -> SystemFontOrigin {
    let norm = normalize_win_path(path);
    if !norm.starts_with(windows_fonts_sep) {
        return SystemFontOrigin::UserInstalled;
    }

    match is_owned_by_trusted_installer(path) {
        Some(true) | None => SystemFontOrigin::OsBundled,
        Some(false) => SystemFontOrigin::UserInstalled,
    }
}

fn is_owned_by_trusted_installer(path: &Path) -> Option<bool> {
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
        let mut sid_str_ptr: *mut u16 = ptr::null_mut();
        let ok = unsafe { ConvertSidToStringSidW(owner_sid, &mut sid_str_ptr) };
        if ok != 0 && !sid_str_ptr.is_null() {
            let mut len = 0usize;
            unsafe {
                while *sid_str_ptr.add(len) != 0 {
                    len += 1;
                }
            }
            let slice = unsafe { std::slice::from_raw_parts(sid_str_ptr, len) };
            let sid_str = String::from_utf16_lossy(slice);
            unsafe {
                LocalFree(sid_str_ptr as _);
            }
            Some(sid_str.eq_ignore_ascii_case(TRUSTED_INSTALLER_SID))
        } else {
            None
        }
    } else {
        None
    };

    unsafe {
        LocalFree(sd as _);
    }
    result
}
