//! The WebView2 processes that draw the window. The renderer is where the master password
//! and shown secrets pass through, so each process gets the app's DACLs as soon as we hear
//! of it, and all of them end with the window.
//!
//! A handle opened before the DACL keeps its rights, so we keep one per process: to wait
//! for it and end it, and to know the process stays the one we protected.

use super::dacl::{protect_process_handle, protect_threads_of};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_ACCESS_RIGHTS,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};

const WRITE_DAC: u32 = 0x0004_0000;
/// What we keep: change the DACL once, walk the threads, read the start time, wait, end.
const KEEP: u32 = WRITE_DAC
    | PROCESS_SYNCHRONIZE.0
    | PROCESS_TERMINATE.0
    | PROCESS_QUERY_INFORMATION.0
    | PROCESS_QUERY_LIMITED_INFORMATION.0;
/// How long a terminated process gets to be gone.
const AFTER_TERMINATE: Duration = Duration::from_secs(2);
/// Exit code of a process we ended.
const ENDED: u32 = 0x0B5C;

struct Owned(HANDLE);

// SAFETY: a process handle, usable from any thread.
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: opened by us and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Owned {
    fn open(pid: u32) -> io::Result<Owned> {
        // SAFETY: plain call; the handle is owned right after.
        let handle = unsafe { OpenProcess(PROCESS_ACCESS_RIGHTS(KEEP), false, pid) }?;
        Ok(Owned(handle))
    }

    fn exited(&self, wait: Duration) -> bool {
        let ms = wait.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: a live handle with SYNCHRONIZE.
        (unsafe { WaitForSingleObject(self.0, ms) }) == WAIT_OBJECT_0
    }

    /// Creation time in 100 ns units, 0 when unknown.
    fn created(&self) -> u64 {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: a live handle with QUERY_LIMITED_INFORMATION; four out pointers.
        match unsafe { GetProcessTimes(self.0, created, exited, kernel, user) } {
            Ok(()) => (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime),
            Err(_) => 0,
        }
    }
}

struct Tracked {
    pid: u32,
    created: u64,
    handle: Arc<Owned>,
}

/// What `end` did, for timing and tests.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    pub exited: usize,
    pub terminated: usize,
    /// Still running after being terminated. Should never happen.
    pub stuck: usize,
}

/// The processes of one WebView2 environment.
#[derive(Default)]
pub struct Processes {
    list: Mutex<Vec<Tracked>>,
}

impl Processes {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Tracked>> {
        self.list.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Gives process `pid` our process and thread DACLs and keeps a handle to it.
    /// A process already known only gets its new threads covered.
    pub fn protect(&self, pid: u32) -> io::Result<()> {
        let mut list = self.list();
        let handle = match list.iter().find(|t| t.pid == pid) {
            Some(known) => known.handle.clone(),
            None => {
                let handle = Owned::open(pid)?;
                protect_process_handle(handle.0)?;
                let created = handle.created();
                let handle = Arc::new(handle);
                list.push(Tracked {
                    pid,
                    created,
                    handle: handle.clone(),
                });
                handle
            }
        };
        drop(list);
        protect_threads_of(handle.0);
        Ok(())
    }

    /// Protects children the known processes started since, and new threads of all.
    pub fn sweep(&self) {
        for pid in self.new_children() {
            let _ = self.protect(pid);
        }
        self.sweep_threads();
    }

    /// Protects new threads of the known processes. Cheaper than `sweep`: no snapshot of
    /// the system's processes.
    pub fn sweep_threads(&self) {
        let handles: Vec<Arc<Owned>> = self.list().iter().map(|t| t.handle.clone()).collect();
        for handle in handles {
            protect_threads_of(handle.0);
        }
    }

    pub fn pids(&self) -> Vec<u32> {
        self.list().iter().map(|t| t.pid).collect()
    }

    pub fn running(&self) -> usize {
        self.list()
            .iter()
            .filter(|t| !t.handle.exited(Duration::ZERO))
            .count()
    }

    /// Processes whose parent is one we know and that started after it. The start time
    /// rules out a process that merely inherited a reused parent id.
    fn new_children(&self) -> Vec<u32> {
        let list = self.list();
        let mut found = Vec::new();
        for (pid, parent) in process_parents() {
            if list.iter().any(|t| t.pid == pid) {
                continue;
            }
            let Some(parent) = list.iter().find(|t| t.pid == parent) else {
                continue;
            };
            let Ok(child) = Owned::open(pid) else {
                continue;
            };
            if parent.created != 0 && child.created() >= parent.created {
                found.push(pid);
            }
        }
        found
    }

    /// Waits up to `wait` for every process to exit, then terminates the rest, children
    /// started meanwhile included. Forgets them all. Safe to call from two threads.
    pub fn end(&self, wait: Duration) -> Ended {
        let deadline = Instant::now() + wait;
        let mut ended = Ended::default();
        // Exited processes stay listed until the end: their ids cannot be reused while we
        // hold a handle, so their late children are still recognised.
        let mut done: Vec<u32> = Vec::new();
        loop {
            self.sweep();
            let open: Vec<(u32, Arc<Owned>)> = self
                .list()
                .iter()
                .filter(|t| !done.contains(&t.pid))
                .map(|t| (t.pid, t.handle.clone()))
                .collect();
            if open.is_empty() {
                break;
            }
            let late = Instant::now() >= deadline;
            if late {
                for (_, handle) in &open {
                    // SAFETY: a live handle with PROCESS_TERMINATE.
                    let _ = unsafe { TerminateProcess(handle.0, ENDED) };
                }
            }
            for (pid, handle) in open {
                if late {
                    if handle.exited(AFTER_TERMINATE) {
                        ended.terminated += 1;
                    } else {
                        ended.stuck += 1;
                    }
                    done.push(pid);
                } else if handle.exited(deadline.saturating_duration_since(Instant::now())) {
                    ended.exited += 1;
                    done.push(pid);
                }
            }
        }
        self.list().retain(|t| !done.contains(&t.pid));
        ended
    }
}

/// Every process with its parent id.
fn process_parents() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    // SAFETY: a snapshot of all processes, closed below.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return out;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` has its size set, as the walk requires.
    let mut more = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while more {
        out.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: as above.
        more = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
    }
    // SAFETY: opened above.
    let _ = unsafe { CloseHandle(snap) };
    out
}

#[cfg(test)]
mod tests {
    use super::super::dacl::tests::give_up_debug_privilege;
    use super::*;
    use std::process::{Child, Command};
    use windows::Win32::System::Threading::{OpenThread, PROCESS_VM_READ, THREAD_SET_CONTEXT};

    /// `ping` waiting about `seconds`; under `cmd` when it should have a child.
    fn sleeper(seconds: u32, with_child: bool) -> Child {
        let count = (seconds + 1).to_string();
        let mut command = if with_child {
            let mut c = Command::new("cmd");
            c.args(["/d", "/c", "ping", "-n", &count, "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("ping");
            c.args(["-n", &count, "127.0.0.1"]);
            c
        };
        command.stdout(std::process::Stdio::null()).spawn().unwrap()
    }

    fn can_open(pid: u32, rights: u32) -> bool {
        match unsafe { OpenProcess(PROCESS_ACCESS_RIGHTS(rights), false, pid) } {
            Ok(h) => {
                let _ = unsafe { CloseHandle(h) };
                true
            }
            Err(_) => false,
        }
    }

    fn any_thread_open(pid: u32, rights: u32) -> bool {
        super::super::dacl::threads_of(pid).into_iter().any(|id| {
            match unsafe {
                OpenThread(
                    windows::Win32::System::Threading::THREAD_ACCESS_RIGHTS(rights),
                    false,
                    id,
                )
            } {
                Ok(h) => {
                    let _ = unsafe { CloseHandle(h) };
                    true
                }
                Err(_) => false,
            }
        })
    }

    #[test]
    fn protected_processes_refuse_reads_and_end_on_request() {
        give_up_debug_privilege();
        let mut child = sleeper(30, true);
        let pid = child.id();
        // cmd needs a moment to start ping, longer on a busy machine.
        let started = Instant::now();
        while !process_parents().iter().any(|&(_, parent)| parent == pid) {
            assert!(started.elapsed() < Duration::from_secs(10), "no child");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(can_open(pid, PROCESS_VM_READ.0), "readable before");
        let processes = Processes::default();
        processes.protect(pid).unwrap();
        processes.sweep();
        assert!(!can_open(pid, PROCESS_VM_READ.0), "VM_READ denied after");
        assert!(!can_open(pid, WRITE_DAC), "the DACL cannot be undone");
        assert!(
            !any_thread_open(pid, THREAD_SET_CONTEXT.0),
            "threads refuse SET_CONTEXT"
        );
        assert!(can_open(pid, PROCESS_QUERY_LIMITED_INFORMATION.0));
        let pids = processes.pids();
        assert!(pids.len() >= 2, "the grandchild was found too: {pids:?}");
        for &p in &pids {
            assert!(!can_open(p, PROCESS_VM_READ.0), "{p} protected");
        }
        let start = Instant::now();
        let ended = processes.end(Duration::from_millis(200));
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(ended.stuck, 0);
        assert_eq!(ended.terminated + ended.exited, pids.len(), "{ended:?}");
        assert!(
            ended.terminated >= 1,
            "the sleepers had to be ended: {ended:?}"
        );
        assert!(processes.pids().is_empty());
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(ENDED as i32));
        for p in pids {
            assert!(
                !can_open(p, PROCESS_QUERY_LIMITED_INFORMATION.0) || p == pid,
                "{p} gone"
            );
        }
    }

    #[test]
    fn processes_that_exit_in_time_are_not_terminated() {
        let mut child = sleeper(1, false);
        let processes = Processes::default();
        processes.protect(child.id()).unwrap();
        let ended = processes.end(Duration::from_secs(10));
        assert_eq!(
            ended,
            Ended {
                exited: 1,
                terminated: 0,
                stuck: 0
            }
        );
        assert_eq!(child.wait().unwrap().code(), Some(0));
    }

    #[test]
    fn unrelated_processes_are_left_alone() {
        let mut ours = sleeper(30, false);
        let mut other = sleeper(30, false);
        let processes = Processes::default();
        processes.protect(ours.id()).unwrap();
        processes.sweep();
        // Without a console to share, ping brings a conhost of its own.
        assert!(processes.pids().contains(&ours.id()));
        assert!(!processes.pids().contains(&other.id()));
        processes.end(Duration::ZERO);
        assert!(ours.try_wait().unwrap().is_some() || ours.wait().is_ok());
        assert!(
            other.try_wait().unwrap().is_none(),
            "another process keeps running"
        );
        assert!(can_open(other.id(), PROCESS_VM_READ.0), "and readable");
        let _ = other.kill();
        let _ = other.wait();
    }

    #[test]
    fn a_missing_process_is_an_error() {
        let processes = Processes::default();
        let mut child = sleeper(0, false);
        let pid = child.id();
        child.wait().unwrap();
        drop(child);
        assert!(processes.protect(pid).is_err() || processes.pids() == vec![pid]);
        assert!(processes.protect(0).is_err(), "the idle process");
    }
}
