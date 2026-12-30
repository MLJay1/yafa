//! Removes fonts that were installed for everyone on this computer.
//!
//! That needs administrator rights, so Yafa starts itself a second time with them. Windows asks
//! the user first. The second Yafa has no window and only does this one thing.
//!
//! Other programs of the user must not be able to misuse it. So it only takes names of files in
//! the font folder of Windows, it doesn't trust the list if that was changed on the way, and it
//! looks at each file again itself. It reports nothing: the first Yafa sees which files are gone.

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::ptr;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_SHARING_VIOLATION, ERROR_USER_MAPPED_FILE, GetLastError,
    HWND, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetExitCodeProcess, INFINITE, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, SW_HIDE,
};
use yafa_core::sha256_hex;

use crate::error::{OsError, Result};
use crate::font_files::is_font_file;
use crate::trash::move_to_trash;
use crate::win_path::to_wide_null;
use crate::windows::{
    DEFAULT_FONTS_REG_SUBKEY, came_with_windows, unregister_and_remove, windows_dir,
};

const TASK_ARG: &str = "--remove-fonts-for-everyone";

const DONE: u32 = 0;
const REFUSED: u32 = 2;

/// Longer lists don't come from Yafa.
const MAX_LIST_BYTES: u64 = 4 * 1024 * 1024;

/// How long other programs get to close a file after they have been told that a font is gone.
const PAUSES: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];

/// Does what [`remove_for_everyone`] has started this program for, and returns its exit code.
/// `None` if it was started in the usual way.
pub fn run_admin_task() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != TASK_ARG {
        return None;
    }
    let (list, hash) = (args.next(), args.next());
    let is_done = list
        .zip(hash)
        .and_then(|(list, hash)| read_list(Path::new(&list), &hash))
        .is_some_and(|names| remove_from_windows(&names).is_ok());
    Some(if is_done { DONE } else { REFUSED } as i32)
}

/// Asks the user for administrator rights, and removes the files if they agree.
pub(crate) fn remove_for_everyone(paths: &[PathBuf]) -> Result<()> {
    let names: Vec<&str> = paths
        .iter()
        .filter_map(|path| path.file_name()?.to_str())
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    let list = names.join("\n");
    let file = std::env::temp_dir().join(format!("yafa-fonts-{}.txt", std::process::id()));
    fs::write(&file, &list).map_err(|err| OsError::io(&file, err))?;
    let mut args = OsString::from(format!("{TASK_ARG} \""));
    args.push(&file);
    args.push(format!("\" {}", sha256_hex(list.as_bytes())));
    // Windows wants a thread of its own for this, with COM ready to use.
    let run = std::thread::spawn(move || run_as_admin(&args));
    let code = run
        .join()
        .unwrap_or_else(|_| Err(OsError::Config("asking for permission failed".into())));
    let _ = fs::remove_file(&file);
    match code? {
        DONE => Ok(()),
        _ => Err(OsError::Config(
            "the fonts for everyone could not be removed".into(),
        )),
    }
}

/// Runs this program again with administrator rights, waits for it and returns its exit code.
fn run_as_admin(args: &OsString) -> Result<u32> {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };

    let program = std::env::current_exe().map_err(|err| OsError::io("yafa.exe", err))?;
    let (verb, program, args) = (
        to_wide_null("runas"),
        to_wide_null(program),
        to_wide_null(args),
    );
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: own_window(),
        lpVerb: verb.as_ptr(),
        lpFile: program.as_ptr(),
        lpParameters: args.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: All texts end with a zero and outlive the call. The handle is closed once.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let is_started = ShellExecuteExW(&mut info) != 0;
        let problem = GetLastError();
        if com.is_ok() {
            CoUninitialize();
        }
        if !is_started || info.hProcess.is_null() {
            return Err(match problem {
                ERROR_CANCELLED => OsError::NotPermitted,
                code => OsError::Win32 {
                    operation: "ShellExecuteExW",
                    code,
                },
            });
        }
        let mut code = REFUSED;
        let has_ended = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0;
        let is_known = has_ended && GetExitCodeProcess(info.hProcess, &mut code) != 0;
        CloseHandle(info.hProcess);
        Ok(if is_known { code } else { REFUSED })
    }
}

/// The window of Yafa if it is in front, so that the question of Windows appears there as well
/// and not only as a blinking button in the taskbar.
fn own_window() -> HWND {
    // SAFETY: `process` is valid for the call, and any window handle is allowed.
    unsafe {
        let window = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        if process == GetCurrentProcessId() {
            window
        } else {
            ptr::null_mut()
        }
    }
}

/// The names in the list, unless it is not the one that the hash belongs to.
fn read_list(file: &Path, hash: &std::ffi::OsStr) -> Option<Vec<String>> {
    if fs::metadata(file).ok()?.len() > MAX_LIST_BYTES {
        return None;
    }
    let list = fs::read(file).ok()?;
    let expected = to_wide_null(sha256_hex(&list));
    if !hash
        .encode_wide()
        .eq(expected[..expected.len() - 1].iter().copied())
    {
        return None;
    }
    let list = String::from_utf8(list).ok()?;
    Some(list.lines().map(str::to_string).collect())
}

fn remove_from_windows(names: &[String]) -> Result<()> {
    let windows = windows_dir();
    // The Recycle Bin doesn't take files from the font folder itself, because Windows shows that
    // one as a list of fonts. Users can't change what is in this one.
    let passage = windows
        .join("Temp")
        .join(format!("yafa-{}", std::process::id()));
    fs::create_dir(&passage).map_err(|err| OsError::io(&passage, err))?;
    let fonts = FontsForEveryone {
        folder: &windows.join("Fonts"),
        root: HKEY_LOCAL_MACHINE,
        subkey: DEFAULT_FONTS_REG_SUBKEY,
        passage: &passage,
    };
    fonts.remove(names, &mut move_to_trash, &mut std::thread::sleep);
    // Fails if something is left in it, which must not be lost.
    let _ = fs::remove_dir(&passage);
    Ok(())
}

struct FontsForEveryone<'a> {
    folder: &'a Path,
    /// Where they are registered.
    root: HKEY,
    subkey: &'a str,
    /// Files go through this folder on their way to the Recycle Bin.
    passage: &'a Path,
}

impl FontsForEveryone<'_> {
    /// Removes those of the files that no program has open. The others stay as they were.
    fn remove(
        &self,
        names: &[String],
        trash: &mut dyn FnMut(&Path) -> Result<()>,
        pause: &mut dyn FnMut(Duration),
    ) {
        let mut files: Vec<PathBuf> = names.iter().filter_map(|name| self.find(name)).collect();
        let mut pauses = PAUSES.into_iter();
        loop {
            files.retain(|file| {
                let mut take = |file: &Path| self.take(file, trash);
                let removed =
                    unregister_and_remove(self.root, self.subkey, self.folder, file, &mut take);
                matches!(removed, Err(OsError::InUse))
            });
            match pauses.next() {
                Some(duration) if !files.is_empty() => pause(duration),
                _ => break,
            }
        }
    }

    /// The file of that name, if it is a font that didn't come with Windows.
    fn find(&self, name: &str) -> Option<PathBuf> {
        let mut parts = Path::new(name).components();
        let (Some(Component::Normal(only)), None) = (parts.next(), parts.next()) else {
            return None;
        };
        let file = self.folder.join(only);
        // A colon would lead to a hidden part of a file.
        let is_plain = only == name && !name.contains(':');
        let is_file = fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file());
        (is_plain && is_file && is_font_file(&file) && !came_with_windows(&file)).then_some(file)
    }

    fn take(&self, file: &Path, trash: &mut dyn FnMut(&Path) -> Result<()>) -> Result<()> {
        let taken = self.passage.join(file.file_name().unwrap_or_default());
        fs::rename(file, &taken).map_err(|err| {
            match err.raw_os_error().map(|code| code as u32) {
                Some(ERROR_SHARING_VIOLATION | ERROR_USER_MAPPED_FILE) => OsError::InUse,
                _ => OsError::io(file, err),
            }
        })?;
        trash(&taken).inspect_err(|_| {
            let _ = fs::rename(&taken, file);
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use tempfile::TempDir;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};

    use super::*;
    use crate::windows::tests_support::{read_values, write_value};

    #[test]
    fn only_fonts_from_the_list_leave_the_folder_for_everyone() {
        // Never in the real place for all users.
        let key = format!(r"SOFTWARE\yafa-test-admin-{}", std::process::id());
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join("Fonts");
        let (passage, bin) = (dir.path().join("passage"), dir.path().join("bin"));
        for dir in [&folder, &passage, &bin] {
            fs::create_dir_all(dir).unwrap();
        }
        let files = [
            "Gone.ttf",
            "Busy.ttf",
            "NoBin.otf",
            "Other.ttf",
            "CascadiaCode.ttf",
            "notes.txt",
        ];
        for name in files {
            fs::write(folder.join(name), name).unwrap();
            write_value(HKEY_CURRENT_USER, &key, &format!("{name} (Test)"), name);
        }
        fs::write(dir.path().join("Outside.ttf"), "").unwrap();

        let fonts = FontsForEveryone {
            folder: &folder,
            root: HKEY_CURRENT_USER,
            subkey: &key,
            passage: &passage,
        };
        // Everything that doesn't belong in such a list is left alone.
        let list = [
            "Gone.ttf",
            "Busy.ttf",
            "NoBin.otf",
            "CascadiaCode.ttf",
            "notes.txt",
            "Missing.ttf",
            r"..\Outside.ttf",
            "../Outside.ttf",
            "Other.ttf:hidden.ttf",
            "",
        ];
        let absolute = dir.path().join("Outside.ttf");
        let mut names: Vec<String> = list.iter().map(|name| name.to_string()).collect();
        names.push(absolute.to_str().unwrap().to_string());

        let pauses = Cell::new(0);
        let mut trash = |file: &Path| {
            let name = file.file_name().unwrap();
            assert!(file.starts_with(&passage));
            if name == "NoBin.otf" {
                return Err(OsError::Config("no Recycle Bin".into()));
            }
            if name == "Busy.ttf" && pauses.get() < 2 {
                return Err(OsError::InUse);
            }
            fs::rename(file, bin.join(name)).unwrap();
            Ok(())
        };
        let mut pause = |_| pauses.set(pauses.get() + 1);
        fonts.remove(&names, &mut trash, &mut pause);

        let in_folder = |dir: &Path| {
            let files = fs::read_dir(dir).unwrap();
            let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
            let mut names: Vec<String> = names.collect();
            names.sort();
            names
        };
        let left = ["CascadiaCode.ttf", "NoBin.otf", "Other.ttf", "notes.txt"];
        assert_eq!(in_folder(&folder), left);
        assert_eq!(in_folder(&bin), ["Busy.ttf", "Gone.ttf"]);
        assert!(in_folder(&passage).is_empty());
        assert!(absolute.exists());
        // What stays is still registered.
        let mut registered = read_values(HKEY_CURRENT_USER, &key);
        registered.sort();
        assert_eq!(registered, left);

        let wide = to_wide_null(&key);
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide.as_ptr()) };
    }

    #[test]
    fn a_list_that_was_changed_on_the_way_is_refused() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("list.txt");
        fs::write(&file, "One.ttf\nTwo.ttf").unwrap();
        let hash = OsString::from(sha256_hex(b"One.ttf\nTwo.ttf"));
        assert_eq!(read_list(&file, &hash).unwrap(), ["One.ttf", "Two.ttf"]);
        fs::write(&file, "One.ttf\nThree.ttf").unwrap();
        assert_eq!(read_list(&file, &hash), None);
        assert_eq!(read_list(&file, &OsString::new()), None);
    }
}
