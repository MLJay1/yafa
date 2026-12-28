//! Cross-platform file and directory deletion to the OS trash / Recycle Bin.

use std::fs;
use std::path::Path;

use crate::error::{OsError, Result};

/// Moves `path` (a file, symlink, or directory) to the OS trash / Recycle Bin.
///
/// Returns an error if `path` does not exist or if the platform trash operation fails.
pub fn move_to_trash(path: &Path) -> Result<()> {
    // Verify the entry itself exists (including symlinks) before invoking platform APIs.
    fs::symlink_metadata(path).map_err(|e| OsError::io(path, e))?;
    move_to_trash_platform(path)
}

/// Strips Windows extended-length prefixes (`\\?\` and `\\?\UNC\`) and normalizes
/// path separators to backslashes.
pub(crate) fn normalize_windows_path_str(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    let mut normalized = stripped.replace('/', "\\");
    // Strip trailing backslashes except for drive roots like `C:\`.
    while normalized.ends_with('\\') && normalized.len() > 3 {
        normalized.pop();
    }
    normalized
}

#[cfg(test)]
fn normalize_windows_trash_path(path: &Path) -> Result<String> {
    let abs = std::path::absolute(path).map_err(|e| OsError::io(path, e))?;
    Ok(normalize_windows_path_str(&abs))
}

#[cfg(test)]
fn encode_double_null_utf16(s: &str) -> Result<Vec<u16>> {
    if s.contains('\0') {
        return Err(OsError::Config(
            "path contains an interior NUL character".into(),
        ));
    }
    Ok(s.encode_utf16().chain([0u16, 0u16]).collect())
}

#[cfg(target_os = "windows")]
fn move_to_trash_platform(path: &Path) -> Result<()> {
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_ADDUNDORECORD,
        FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IShellItem,
        SHCreateItemFromParsingName,
    };
    use windows::core::HSTRING;

    let abs = std::path::absolute(path).map_err(|e| OsError::io(path, e))?;
    let path_str = normalize_windows_path_str(&abs);

    let run_sta = move || -> Result<()> {
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }

        let init_hr =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let _com = match init_hr {
            S_OK | S_FALSE => ComGuard(true),
            RPC_E_CHANGED_MODE => {
                // Calling thread is already MTA; run IFileOperation on a dedicated STA thread.
                let path_owned = path_str.clone();
                return std::thread::spawn(move || -> Result<()> {
                    let hr = unsafe {
                        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
                    };
                    let _guard = ComGuard(hr == S_OK || hr == S_FALSE);
                    recycle_with_ifile_operation(&path_owned)
                })
                .join()
                .map_err(|_| OsError::Config("Recycle Bin helper thread panicked".into()))?;
            }
            err => {
                return Err(OsError::Win32 {
                    operation: "CoInitializeEx",
                    code: err.0 as u32,
                });
            }
        };

        recycle_with_ifile_operation(&path_str)
    };

    fn recycle_with_ifile_operation(path_str: &str) -> Result<()> {
        use std::sync::{Arc, Mutex};
        use windows::Win32::Foundation::E_ABORT;
        use windows::Win32::UI::Shell::{
            IFileOperationProgressSink, IFileOperationProgressSink_Impl,
            TSF_DELETE_RECYCLE_IF_POSSIBLE,
        };
        use windows::core::{HRESULT, PCWSTR, Ref, implement};

        #[derive(Default)]
        struct SinkState {
            refused_permanent: bool,
            delete_hr: Option<HRESULT>,
        }

        #[implement(IFileOperationProgressSink)]
        struct RecycleOnlySink {
            state: Arc<Mutex<SinkState>>,
        }

        impl IFileOperationProgressSink_Impl for RecycleOnlySink_Impl {
            fn StartOperations(&self) -> windows::core::Result<()> {
                Ok(())
            }
            fn FinishOperations(&self, _hrresult: HRESULT) -> windows::core::Result<()> {
                Ok(())
            }
            fn PreRenameItem(
                &self,
                _dwflags: u32,
                _psiitem: Ref<IShellItem>,
                _psznewname: &PCWSTR,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn PostRenameItem(
                &self,
                _dwflags: u32,
                _psiitem: Ref<IShellItem>,
                _psznewname: &PCWSTR,
                _hrrename: HRESULT,
                _psinewlycreated: Ref<IShellItem>,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn PreMoveItem(
                &self,
                _dwflags: u32,
                _psiitem: Ref<IShellItem>,
                _psidestinationfolder: Ref<IShellItem>,
                _psznewname: &PCWSTR,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn PostMoveItem(
                &self,
                _dwflags: u32,
                _psiitem: Ref<IShellItem>,
                _psidestinationfolder: Ref<IShellItem>,
                _psznewname: &PCWSTR,
                _hrmove: HRESULT,
                _psinewlycreated: Ref<IShellItem>,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn PreCopyItem(
                &self,
                _dwflags: u32,
                _psiitem: Ref<IShellItem>,
                _psidestinationfolder: Ref<IShellItem>,
                _psznewname: &PCWSTR,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn PostCopyItem(
                &self,
                _dwflags: u32,
                _psiitem: Ref<IShellItem>,
                _psidestinationfolder: Ref<IShellItem>,
                _psznewname: &PCWSTR,
                _hrcopy: HRESULT,
                _psinewlycreated: Ref<IShellItem>,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn PreDeleteItem(
                &self,
                dwflags: u32,
                _psiitem: Ref<IShellItem>,
            ) -> windows::core::Result<()> {
                // Refuse permanent deletion on volumes without a Recycle Bin (UNC/USB/disabled).
                if (dwflags & (TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32)) == 0 {
                    self.state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .refused_permanent = true;
                    return Err(E_ABORT.into());
                }
                Ok(())
            }
            fn PostDeleteItem(
                &self,
                _dwflags: u32,
                _psiitem: Ref<IShellItem>,
                hrdelete: HRESULT,
                _psinewlycreated: Ref<IShellItem>,
            ) -> windows::core::Result<()> {
                if hrdelete.is_err() {
                    self.state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .delete_hr = Some(hrdelete);
                }
                Ok(())
            }
            fn PreNewItem(
                &self,
                _dwflags: u32,
                _psidestinationfolder: Ref<IShellItem>,
                _psznewname: &PCWSTR,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn PostNewItem(
                &self,
                _dwflags: u32,
                _psidestinationfolder: Ref<IShellItem>,
                _psznewname: &PCWSTR,
                _psztemplatename: &PCWSTR,
                _dwfileattributes: u32,
                _hrnew: HRESULT,
                _psinewitem: Ref<IShellItem>,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn UpdateProgress(
                &self,
                _iworktotal: u32,
                _iworksofar: u32,
            ) -> windows::core::Result<()> {
                Ok(())
            }
            fn ResetTimer(&self) -> windows::core::Result<()> {
                Ok(())
            }
            fn PauseTimer(&self) -> windows::core::Result<()> {
                Ok(())
            }
            fn ResumeTimer(&self) -> windows::core::Result<()> {
                Ok(())
            }
        }

        let wide_path = HSTRING::from(path_str);
        let item: IShellItem =
            unsafe { SHCreateItemFromParsingName(&wide_path, None) }.map_err(|e| {
                OsError::Win32 {
                    operation: "SHCreateItemFromParsingName",
                    code: e.code().0 as u32,
                }
            })?;
        let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }
            .map_err(|e| OsError::Win32 {
                operation: "CoCreateInstance(FileOperation)",
                code: e.code().0 as u32,
            })?;

        let sink_state = Arc::new(Mutex::new(SinkState::default()));
        let sink: IFileOperationProgressSink = RecycleOnlySink {
            state: Arc::clone(&sink_state),
        }
        .into();

        let flags = FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_NOERRORUI
            | FOF_SILENT
            | FOFX_RECYCLEONDELETE
            | FOFX_ADDUNDORECORD
            | FOFX_EARLYFAILURE;
        unsafe { op.SetOperationFlags(flags) }.map_err(|e| OsError::Win32 {
            operation: "IFileOperation::SetOperationFlags",
            code: e.code().0 as u32,
        })?;
        unsafe { op.DeleteItem(&item, Some(&sink)) }.map_err(|e| OsError::Win32 {
            operation: "IFileOperation::DeleteItem",
            code: e.code().0 as u32,
        })?;
        let perform_res = unsafe { op.PerformOperations() };

        let outcome = sink_state.lock().unwrap_or_else(|e| e.into_inner());
        if outcome.refused_permanent {
            return Err(OsError::Config(format!(
                "refused to permanently delete '{path_str}' because this drive has no Recycle Bin"
            )));
        }
        if let Some(hr) = outcome.delete_hr {
            return Err(OsError::Win32 {
                operation: "IFileOperation::PostDeleteItem",
                code: hr.0 as u32,
            });
        }
        perform_res.map_err(|e| OsError::Win32 {
            operation: "IFileOperation::PerformOperations",
            code: e.code().0 as u32,
        })?;
        let aborted = unsafe { op.GetAnyOperationsAborted() }.map_err(|e| OsError::Win32 {
            operation: "IFileOperation::GetAnyOperationsAborted",
            code: e.code().0 as u32,
        })?;
        if aborted.as_bool() {
            return Err(OsError::Config(format!(
                "moving '{path_str}' to the Recycle Bin was aborted"
            )));
        }
        Ok(())
    }

    run_sta()
}

#[cfg(not(target_os = "windows"))]
fn move_to_trash_platform(path: &Path) -> Result<()> {
    let trash_root = freedesktop_trash_root()?;
    move_to_trash_in_dir(path, &trash_root)
}

#[cfg(not(target_os = "windows"))]
fn freedesktop_trash_root() -> Result<std::path::PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return Ok(std::path::PathBuf::from(xdg).join("Trash"));
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return Ok(std::path::PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("Trash"));
    }
    directories::BaseDirs::new()
        .map(|base| base.data_local_dir().join("Trash"))
        .ok_or_else(|| OsError::Config("could not determine user Trash directory".into()))
}

/// Moves `path` into a FreeDesktop.org-compliant trash directory (`trash_root/{files,info}`).
#[cfg(any(not(target_os = "windows"), test))]
pub(crate) fn move_to_trash_in_dir(path: &Path, trash_root: &Path) -> Result<()> {
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    fs::symlink_metadata(path).map_err(|e| OsError::io(path, e))?;
    let abs_path = std::path::absolute(path).map_err(|e| OsError::io(path, e))?;
    let base_name = abs_path
        .file_name()
        .ok_or_else(|| {
            OsError::Config(format!(
                "cannot move path without a file name to trash: '{}'",
                path.display()
            ))
        })?
        .to_string_lossy()
        .into_owned();

    let files_dir = trash_root.join("files");
    let info_dir = trash_root.join("info");
    fs::create_dir_all(&files_dir).map_err(|e| OsError::io(&files_dir, e))?;
    fs::create_dir_all(&info_dir).map_err(|e| OsError::io(&info_dir, e))?;

    let (dest_path, info_path, mut info_file) =
        claim_unique_trash_entry(&files_dir, &info_dir, &base_name)?;

    let encoded_path = percent_encode_trash_path(&abs_path);
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let deletion_date = format_unix_timestamp_iso8601(secs);
    let trashinfo = format!("[Trash Info]\nPath={encoded_path}\nDeletionDate={deletion_date}\n");

    if let Err(err) = info_file
        .write_all(trashinfo.as_bytes())
        .and_then(|()| info_file.flush())
    {
        drop(info_file);
        let _ = fs::remove_file(&info_path);
        return Err(OsError::io(&info_path, err));
    }
    drop(info_file);

    if let Err(err) = move_entry_or_copy(path, &dest_path) {
        // Keep `.trashinfo` if the copy already landed in trash so nothing is orphaned or lost.
        if dest_path.symlink_metadata().is_err() {
            let _ = fs::remove_file(&info_path);
        }
        return Err(OsError::io(path, err));
    }

    Ok(())
}

#[cfg(any(not(target_os = "windows"), test))]
fn claim_unique_trash_entry(
    files_dir: &Path,
    info_dir: &Path,
    base_name: &str,
) -> Result<(std::path::PathBuf, std::path::PathBuf, fs::File)> {
    let mut suffix: u64 = 1;
    loop {
        let candidate = if suffix == 1 {
            base_name.to_string()
        } else {
            format!("{base_name}.{suffix}")
        };
        let dest_path = files_dir.join(&candidate);
        let info_path = info_dir.join(format!("{candidate}.trashinfo"));

        if dest_path.symlink_metadata().is_ok() || info_path.symlink_metadata().is_ok() {
            suffix += 1;
            continue;
        }

        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&info_path)
        {
            Ok(file) => return Ok((dest_path, info_path, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                suffix += 1;
            }
            Err(err) => return Err(OsError::io(&info_path, err)),
        }
    }
}

#[cfg(any(not(target_os = "windows"), test))]
fn move_entry_or_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err) if is_cross_device_error(&err) => {
            if let Err(copy_err) = copy_recursive(src, dst) {
                let _ = remove_entry(dst);
                return Err(copy_err);
            }
            // Do not delete `dst` if removing `src` fails: `remove_dir_all` may have already
            // deleted part of `src`, so `dst` is the only intact copy of those files.
            remove_entry(src)?;
            Ok(())
        }
        Err(err) => Err(err),
    }
}

#[cfg(any(not(target_os = "windows"), test))]
fn is_cross_device_error(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(unix)]
    {
        // Linux/BSD EXDEV == 18.
        if err.raw_os_error() == Some(18) {
            return true;
        }
    }
    false
}

#[cfg(any(not(target_os = "windows"), test))]
fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        {
            let target = fs::read_link(src)?;
            std::os::unix::fs::symlink(target, dst)?;
            return Ok(());
        }
        #[cfg(not(unix))]
        {
            fs::copy(src, dst)?;
            return Ok(());
        }
    }
    if meta.is_dir() {
        fs::create_dir(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        fs::copy(src, dst)?;
    }
    Ok(())
}

#[cfg(any(not(target_os = "windows"), test))]
fn remove_entry(path: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Percent-encodes a filesystem path for FreeDesktop `.trashinfo` (`Path=` field),
/// preserving RFC 3986 unreserved characters and `/`.
#[cfg(any(not(target_os = "windows"), test))]
fn percent_encode_trash_path(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().replace('\\', "/").into_bytes();

    percent_encode_path_bytes(&bytes)
}

#[cfg(any(not(target_os = "windows"), test))]
fn percent_encode_path_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

/// Formats a UTC Unix timestamp (seconds since 1970-01-01T00:00:00Z) as `YYYY-MM-DDTHH:MM:SS`.
#[cfg(any(not(target_os = "windows"), test))]
fn format_unix_timestamp_iso8601(secs_since_epoch: u64) -> String {
    let days = (secs_since_epoch / 86_400) as i64;
    let rem = secs_since_epoch % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil_from_days algorithm (exact for proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };

    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    use super::{
        encode_double_null_utf16, format_unix_timestamp_iso8601, move_to_trash,
        move_to_trash_in_dir, normalize_windows_path_str, normalize_windows_trash_path,
        percent_encode_path_bytes,
    };

    #[test]
    fn move_to_trash_errors_on_missing_path() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("does_not_exist.ttf");
        let err = move_to_trash(&missing).expect_err("missing path should fail");
        assert!(err.to_string().contains("does_not_exist.ttf"), "{err}");
    }

    #[test]
    fn normalizes_windows_paths_and_strips_extended_prefixes() {
        assert_eq!(
            normalize_windows_path_str(Path::new(r"\\?\C:\Users\Alice\Fonts\Inter.ttf")),
            r"C:\Users\Alice\Fonts\Inter.ttf"
        );
        assert_eq!(
            normalize_windows_path_str(Path::new(r"\\?\UNC\server\share\Fonts\Inter.ttf")),
            r"\\server\share\Fonts\Inter.ttf"
        );
        assert_eq!(
            normalize_windows_path_str(Path::new("C:/Users/Alice/Fonts/Inter.ttf")),
            r"C:\Users\Alice\Fonts\Inter.ttf"
        );
        assert_eq!(
            normalize_windows_path_str(Path::new(r"C:\Users\Alice\Fonts\")),
            r"C:\Users\Alice\Fonts"
        );
        assert_eq!(normalize_windows_path_str(Path::new(r"C:\")), r"C:\");
    }

    #[test]
    fn normalize_windows_trash_path_makes_relative_paths_absolute() {
        let normalized = normalize_windows_trash_path(Path::new("relative/font.ttf")).unwrap();
        assert!(!normalized.starts_with(r"\\?\"));
        assert!(normalized.ends_with(r"\relative\font.ttf"), "{normalized}");
    }

    #[test]
    fn encodes_utf16_with_double_nul_terminator() {
        let encoded = encode_double_null_utf16(r"C:\a\é.ttf").unwrap();
        let len = encoded.len();
        assert!(len >= 2);
        assert_eq!(encoded[len - 1], 0);
        assert_eq!(encoded[len - 2], 0);
        assert_ne!(encoded[len - 3], 0);
        assert_eq!(
            String::from_utf16(&encoded[..len - 2]).unwrap(),
            r"C:\a\é.ttf"
        );

        assert!(encode_double_null_utf16("bad\0path").is_err());
    }

    #[test]
    fn percent_encodes_freedesktop_paths() {
        assert_eq!(
            percent_encode_path_bytes(b"/home/user/My Fonts/Inter Regular.ttf"),
            "/home/user/My%20Fonts/Inter%20Regular.ttf"
        );
        assert_eq!(
            percent_encode_path_bytes("/tmp/100%#?café.otf".as_bytes()),
            "/tmp/100%25%23%3Fcaf%C3%A9.otf"
        );
    }

    #[test]
    fn formats_iso8601_timestamps_accurately() {
        assert_eq!(format_unix_timestamp_iso8601(0), "1970-01-01T00:00:00");
        // 2000-02-29T12:34:56Z (century leap year)
        assert_eq!(
            format_unix_timestamp_iso8601(951_827_696),
            "2000-02-29T12:34:56"
        );
        // 2024-02-29T23:59:59Z
        assert_eq!(
            format_unix_timestamp_iso8601(1_709_251_199),
            "2024-02-29T23:59:59"
        );
        // 2026-01-01T00:00:00Z
        assert_eq!(
            format_unix_timestamp_iso8601(1_767_225_600),
            "2026-01-01T00:00:00"
        );
    }

    #[test]
    fn freedesktop_trash_moves_files_dirs_and_handles_collisions() {
        let workspace = TempDir::new().unwrap();
        let trash_root = workspace.path().join("Trash");

        // 1. Move a file with spaces in its name.
        let file1 = workspace.path().join("My Font.ttf");
        fs::write(&file1, b"font-bytes-1").unwrap();
        move_to_trash_in_dir(&file1, &trash_root).unwrap();

        assert!(!file1.exists());
        let trashed1 = trash_root.join("files").join("My Font.ttf");
        let info1 = trash_root.join("info").join("My Font.ttf.trashinfo");
        assert_eq!(fs::read(&trashed1).unwrap(), b"font-bytes-1");
        let info1_text = fs::read_to_string(&info1).unwrap();
        assert!(
            info1_text.starts_with("[Trash Info]\nPath="),
            "{info1_text}"
        );
        assert!(
            info1_text.contains("My%20Font.ttf\nDeletionDate="),
            "{info1_text}"
        );

        // 2. Move another file with the same name -> gets `.2` suffix.
        let file2 = workspace.path().join("My Font.ttf");
        fs::write(&file2, b"font-bytes-2").unwrap();
        move_to_trash_in_dir(&file2, &trash_root).unwrap();

        assert!(!file2.exists());
        assert_eq!(
            fs::read(trash_root.join("files").join("My Font.ttf.2")).unwrap(),
            b"font-bytes-2"
        );
        assert!(
            trash_root
                .join("info")
                .join("My Font.ttf.2.trashinfo")
                .is_file()
        );

        // 3. Move a third file when an orphan `.trashinfo` already occupies `.3` -> gets `.4`.
        fs::write(
            trash_root.join("info").join("My Font.ttf.3.trashinfo"),
            b"orphan",
        )
        .unwrap();
        let file3 = workspace.path().join("My Font.ttf");
        fs::write(&file3, b"font-bytes-3").unwrap();
        move_to_trash_in_dir(&file3, &trash_root).unwrap();

        assert!(!file3.exists());
        assert_eq!(
            fs::read(trash_root.join("files").join("My Font.ttf.4")).unwrap(),
            b"font-bytes-3"
        );
        assert!(
            trash_root
                .join("info")
                .join("My Font.ttf.4.trashinfo")
                .is_file()
        );

        // 4. Move a nested directory.
        let dir_to_trash = workspace.path().join("inter-family");
        fs::create_dir_all(dir_to_trash.join("sub")).unwrap();
        fs::write(dir_to_trash.join("sub").join("Inter.otf"), b"otf-data").unwrap();
        move_to_trash_in_dir(&dir_to_trash, &trash_root).unwrap();

        assert!(!dir_to_trash.exists());
        assert_eq!(
            fs::read(
                trash_root
                    .join("files")
                    .join("inter-family")
                    .join("sub")
                    .join("Inter.otf")
            )
            .unwrap(),
            b"otf-data"
        );
        assert!(
            trash_root
                .join("info")
                .join("inter-family.trashinfo")
                .is_file()
        );
    }

    #[test]
    fn freedesktop_trash_errors_on_missing_path() {
        let workspace = TempDir::new().unwrap();
        let trash_root = workspace.path().join("Trash");
        let missing = workspace.path().join("missing.otf");

        assert!(move_to_trash_in_dir(&missing, &trash_root).is_err());
        assert!(!trash_root.exists());
    }
}
