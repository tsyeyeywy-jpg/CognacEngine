//! Congac's own processes in the background. What prepares shaders ends with the launcher, however that ends: left alone it goes on holding the shader
//! cache, where nobody sees it, and every preparation after it fails ("pipelines.bin ... is being used by another process"). One that an older
//! launcher left behind is found here and ended.
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};

/// A handle that goes with its owner.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: ours, once.
        unsafe { CloseHandle(self.0) };
    }
}

/// A process, and all it starts, for as long as this lives.
pub struct Job {
    _handle: Owned,
}

impl Job {
    /// Nothing where Windows refuses it: then the process lives as it did without one.
    pub fn with(child: &Child) -> Option<Job> {
        // SAFETY: a job without a name; the limits live for the call; the child's own handle.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }
            let handle = Owned(handle);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(handle.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32);
            (set != 0 && AssignProcessToJobObject(handle.0, child.as_raw_handle()) != 0).then_some(Job { _handle: handle })
        }
    }
}

/// The game this launcher started last; nought: none.
static GAME: AtomicU32 = AtomicU32::new(0);

pub fn game_began(pid: u32) {
    GAME.store(pid, Relaxed);
}

/// A process of a program file of ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Running {
    pid: u32,
    /// Somebody sees a window of it.
    window: bool,
    /// So many seconds ago it was started.
    age: u64,
}

/// Without a window for so long it is no game that starts.
const STARTS: u64 = 60;

/// Which of `all` are preparations nobody waits for any more. An error: the game runs (`game`: the one started from here), or may be about to.
fn leftovers(all: &[Running], game: u32) -> Result<Vec<u32>, &'static str> {
    if all.iter().any(|p| p.window || p.pid == game) {
        return Err("Congac Native is running. Close the game first.");
    }
    if all.iter().any(|p| p.age < STARTS) {
        return Err("Another congac-native.exe has just been started. Wait a minute or close it, then try again.");
    }
    Ok(all.iter().map(|p| p.pid).collect())
}

/// Ends preparations of this program that an earlier launcher left behind, never a game. How many there were.
pub fn end_leftovers(program: &Path, data: &Path) -> Result<usize, String> {
    let all = running(program);
    // (A game keeps its lock for as long as it lives, also when its window is gone and it still writes.)
    if !all.is_empty() && crate::runner::game_holds_data(data) {
        return Err("Congac Native is running. Close the game first.".into());
    }
    let left = leftovers(&all, GAME.load(Relaxed))?;
    for &pid in &left {
        // SAFETY: a process found by its own file just now; the handle is checked.
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
            if handle.is_null() {
                continue;
            }
            let handle = Owned(handle);
            if TerminateProcess(handle.0, 1) == 0 {
                return Err(format!("congac-native.exe (PID {pid}) still holds the shader cache. End it in Task Manager, then try again."));
            }
            // (Its files are free once it is gone.)
            WaitForSingleObject(handle.0, 10_000);
        }
    }
    Ok(left.len())
}

fn running(program: &Path) -> Vec<Running> {
    use windows::Win32::{Foundation::CloseHandle, System::Diagnostics::ToolHelp::*};
    let (Ok(program), Some(name)) = (program.canonicalize(), program.file_name()) else { return Vec::new() };
    let name = name.to_string_lossy().to_lowercase();
    let mut pids = Vec::new();
    // SAFETY: the snapshot is owned here, the entry has the documented size.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return Vec::new() };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut entry).is_ok();
        while more {
            if String::from_utf16_lossy(&entry.szExeFile).trim_end_matches('\0').to_lowercase() == name {
                pids.push(entry.th32ProcessID);
            }
            more = Process32NextW(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
    }
    if pids.is_empty() {
        return Vec::new();
    }
    let windows = with_windows();
    let of = |pid| {
        let (file, age) = known(pid)?;
        // (Another copy of Congac elsewhere is not ours to end: it has a cache of its own.)
        (file.canonicalize().ok()? == program).then_some(Running { pid, window: windows.contains(&pid), age })
    };
    pids.into_iter().filter_map(of).collect()
}

/// The file a process was started from, and how many seconds ago.
fn known(pid: u32) -> Option<(PathBuf, u64)> {
    // SAFETY: a checked handle; room of the size that is said; times of our own.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let handle = Owned(handle);
        let (mut path, mut len) = (vec![0u16; 32_768], 32_768u32);
        if QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut len) == 0 {
            return None;
        }
        path.truncate(len as usize);
        let [mut began, mut ended, mut kernel, mut user, mut now] = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 5];
        if GetProcessTimes(handle.0, &mut began, &mut ended, &mut kernel, &mut user) == 0 {
            return None;
        }
        GetSystemTimeAsFileTime(&mut now);
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        Some((std::ffi::OsString::from_wide(&path).into(), ticks(now).saturating_sub(ticks(began)) / 10_000_000))
    }
}

/// The processes that show a window.
fn with_windows() -> Vec<u32> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: `all` is the list below, which nobody else has while the windows are gone through.
        unsafe {
            if IsWindowVisible(window) != 0 {
                let mut pid = 0;
                GetWindowThreadProcessId(window, &mut pid);
                (&mut *(all as *mut Vec<u32>)).push(pid);
            }
        }
        1
    }
    let mut all = Vec::<u32>::new();
    // SAFETY: the list outlives the call, which ends before this does.
    unsafe { EnumWindows(Some(each), &raw mut all as LPARAM) };
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_old_preparation_without_a_window_is_ended() {
        let of = |pid, window, age| Running { pid, window, age };
        assert_eq!(leftovers(&[], 0), Ok(vec![]));
        assert_eq!(leftovers(&[of(5, false, 600), of(6, false, 61)], 0), Ok(vec![5, 6]));
        // The game, and the process that compiles for it.
        assert!(leftovers(&[of(5, true, 600), of(6, false, 600)], 0).is_err());
        // One started from here that has no window yet, and one somebody else has just started.
        assert!(leftovers(&[of(5, false, 600)], 5).is_err());
        assert!(leftovers(&[of(5, false, 10)], 0).is_err());
    }

    #[test]
    fn a_game_that_still_writes_is_not_ended() {
        use std::os::windows::fs::OpenOptionsExt;
        use crate::runner::game_holds_data;
        let data = std::env::temp_dir().join(format!("congac-plays-{}", std::process::id()));
        let title = data.join("7952987A");
        std::fs::create_dir_all(&title).unwrap();
        // Classic's, and Native's.
        for folder in [&data, &title] {
            assert!(!game_holds_data(&data));
            let held = std::fs::File::options().write(true).create(true).truncate(true).share_mode(0).open(folder.join("playing")).unwrap();
            assert!(game_holds_data(&data));
            drop(held);
        }
        // (Left behind by a PC that lost its power.)
        assert!(!game_holds_data(&data));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_process_is_known_by_its_own_file() {
        let own = std::env::current_exe().unwrap();
        assert!(running(&own).iter().any(|p| p.pid == std::process::id()));
        assert!(running(&own.with_file_name("nobody-runs-this.exe")).is_empty());
    }

    #[test]
    fn what_a_job_holds_ends_with_it() {
        let mut child = std::process::Command::new("cmd").args(["/c", "ping -n 60 127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let job = Job::with(&child).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        drop(job);
        let began = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(began.elapsed().as_secs() < 10, "it still runs");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
