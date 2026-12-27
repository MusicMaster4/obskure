//! DACLs that keep other processes of this user out of the vault process: no reading or
//! writing its memory, no new threads in it, no handles duplicated out of it, and no
//! hijacking its threads, which would get the same result another way.
//!
//! The owner of an object may always rewrite its DACL unless an OWNER RIGHTS entry says
//! otherwise, so each DACL carries one that grants only READ_CONTROL.

use std::ffi::c_void;
use std::io;
use std::sync::OnceLock;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WIN32_ERROR};
use windows::Win32::Security::Authorization::{SetSecurityInfo, SE_KERNEL_OBJECT};
use windows::Win32::Security::{
    AddAccessAllowedAce, AddAccessDeniedAce, CreateWellKnownSid, GetTokenInformation,
    InitializeAcl, TokenUser, WinCreatorOwnerRightsSid, WinLocalSystemSid, ACL, ACL_REVISION,
    DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSID, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetThreadId, OpenProcessToken, OpenThread,
    PROCESS_ALL_ACCESS, PROCESS_CREATE_THREAD, PROCESS_DUP_HANDLE, PROCESS_VM_OPERATION,
    PROCESS_VM_READ, PROCESS_VM_WRITE, THREAD_ACCESS_RIGHTS, THREAD_ALL_ACCESS,
    THREAD_DIRECT_IMPERSONATION, THREAD_GET_CONTEXT, THREAD_IMPERSONATE,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_CONTEXT, THREAD_SET_INFORMATION,
    THREAD_SET_LIMITED_INFORMATION, THREAD_SET_THREAD_TOKEN, THREAD_SUSPEND_RESUME,
};

const READ_CONTROL: u32 = 0x0002_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const WRITE_OWNER: u32 = 0x0008_0000;

/// Denied to this user on the process.
pub const PROCESS_DENIED: u32 = PROCESS_VM_READ.0
    | PROCESS_VM_WRITE.0
    | PROCESS_VM_OPERATION.0
    | PROCESS_CREATE_THREAD.0
    | PROCESS_DUP_HANDLE.0
    | WRITE_DAC
    | WRITE_OWNER;

/// Denied to this user on every thread.
pub const THREAD_DENIED: u32 = THREAD_SUSPEND_RESUME.0
    | THREAD_GET_CONTEXT.0
    | THREAD_SET_CONTEXT.0
    | THREAD_SET_INFORMATION.0
    | THREAD_SET_LIMITED_INFORMATION.0
    | THREAD_SET_THREAD_TOKEN.0
    | THREAD_IMPERSONATE.0
    | THREAD_DIRECT_IMPERSONATION.0
    | WRITE_DAC
    | WRITE_OWNER;

/// A DACL in memory: deny `denied` to the user, READ_CONTROL to the owner, the rest of
/// `all` to the user and to SYSTEM.
struct Dacl(Vec<u32>);

impl Dacl {
    fn new(denied: u32, all: u32) -> io::Result<Dacl> {
        let user = user_sid()?;
        let system = well_known(WinLocalSystemSid)?;
        let owner = well_known(WinCreatorOwnerRightsSid)?;
        let mut buf = vec![0u32; 256];
        let acl = buf.as_mut_ptr().cast::<ACL>();
        // SAFETY: `acl` points at 1 KiB, more than the header and four small entries need;
        // the SIDs live until the end of this block and are copied into the ACL.
        unsafe {
            InitializeAcl(acl, (buf.len() * 4) as u32, ACL_REVISION)?;
            AddAccessDeniedAce(acl, ACL_REVISION, denied, sid(&user))?;
            AddAccessAllowedAce(acl, ACL_REVISION, READ_CONTROL, sid(&owner))?;
            AddAccessAllowedAce(acl, ACL_REVISION, all, sid(&user))?;
            AddAccessAllowedAce(acl, ACL_REVISION, all, sid(&system))?;
        }
        Ok(Dacl(buf))
    }

    /// Replaces the DACL of a kernel object, ignoring inherited entries.
    fn apply(&self, handle: HANDLE) -> io::Result<()> {
        // SAFETY: `handle` is open with WRITE_DAC; the ACL outlives the call.
        let status = unsafe {
            SetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(self.0.as_ptr().cast::<ACL>()),
                None,
            )
        };
        win32(status)
    }
}

fn win32(status: WIN32_ERROR) -> io::Result<()> {
    if status.is_ok() {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status.0 as i32))
    }
}

fn sid(bytes: &[u32]) -> PSID {
    PSID(bytes.as_ptr() as *mut c_void)
}

fn well_known(kind: windows::Win32::Security::WELL_KNOWN_SID_TYPE) -> io::Result<Vec<u32>> {
    let mut buf = vec![0u32; 17];
    let mut len = (buf.len() * 4) as u32;
    // SAFETY: `buf` holds `len` bytes, enough for any SID.
    unsafe { CreateWellKnownSid(kind, None, Some(PSID(buf.as_mut_ptr().cast())), &mut len) }?;
    Ok(buf)
}

/// This process's user SID, copied out of the token.
fn user_sid() -> io::Result<Vec<u32>> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle for this process; the token is closed below.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
    let mut buf = vec![0u32; 64];
    let mut len = 0u32;
    // SAFETY: `buf` holds 256 bytes, room for TOKEN_USER and its SID.
    let got = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            (buf.len() * 4) as u32,
            &mut len,
        )
    };
    // SAFETY: opened above.
    let _ = unsafe { CloseHandle(token) };
    got?;
    // SAFETY: GetTokenInformation filled a TOKEN_USER whose SID points into `buf`.
    let user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
    let start = user.User.Sid.0 as usize - buf.as_ptr() as usize;
    Ok(buf[start / 4..].to_vec())
}

static PROCESS_DACL: OnceLock<Dacl> = OnceLock::new();

/// Built before any thread can need it: the callback below runs under the loader lock,
/// where allocating or loading a library is unwise.
static THREAD_DACL: OnceLock<Dacl> = OnceLock::new();

fn built(cell: &'static OnceLock<Dacl>, denied: u32, all: u32) -> io::Result<&'static Dacl> {
    if let Some(dacl) = cell.get() {
        return Ok(dacl);
    }
    let dacl = Dacl::new(denied, all)?;
    Ok(cell.get_or_init(|| dacl))
}

/// Sets the process DACL. Handles this process holds to itself keep full access.
pub fn protect_process() -> io::Result<()> {
    // SAFETY: the pseudo handle always has full access to this process.
    protect_process_handle(unsafe { GetCurrentProcess() })
}

/// Gives the process behind `handle`, opened with WRITE_DAC, the DACL of this one.
pub fn protect_process_handle(handle: HANDLE) -> io::Result<()> {
    built(&PROCESS_DACL, PROCESS_DENIED, PROCESS_ALL_ACCESS.0)?.apply(handle)
}

/// Sets the thread DACL on every thread now, and on each new thread as it starts.
pub fn protect_threads() {
    std::hint::black_box(&ON_THREAD);
    // SAFETY: the pseudo handle always has full access to this process.
    protect_threads_of(unsafe { GetCurrentProcess() });
}

#[link(name = "ntdll")]
extern "system" {
    /// Opens the thread of `process` after `thread` (the first when null).
    fn NtGetNextThread(
        process: HANDLE,
        thread: HANDLE,
        access: u32,
        attributes: u32,
        flags: u32,
        next: *mut HANDLE,
    ) -> i32;
}

/// Gives the thread DACL to every thread of `process` (opened with
/// PROCESS_QUERY_INFORMATION) that still lets this user change its DACL. Threads already
/// covered refuse WRITE_DAC and are skipped, so calling it again only covers new threads.
/// Walks that one process, never a snapshot of the whole system. Returns how many it
/// covered.
pub fn protect_threads_of(process: HANDLE) -> usize {
    let Ok(dacl) = built(&THREAD_DACL, THREAD_DENIED, THREAD_ALL_ACCESS.0) else {
        return 0;
    };
    let mut covered = 0;
    let mut current = HANDLE::default();
    loop {
        let mut next = HANDLE::default();
        // SAFETY: `process` is live; `current` is null or a thread handle from the last call.
        let status = unsafe {
            NtGetNextThread(
                process,
                current,
                THREAD_QUERY_LIMITED_INFORMATION.0,
                0,
                0,
                &mut next,
            )
        };
        if !current.0.is_null() {
            // SAFETY: opened by the previous call.
            let _ = unsafe { CloseHandle(current) };
        }
        if status < 0 {
            break;
        }
        current = next;
        // SAFETY: a thread handle with QUERY_LIMITED_INFORMATION.
        let id = unsafe { GetThreadId(next) };
        // SAFETY: opened only to change its DACL, closed below.
        if let Ok(handle) = unsafe { OpenThread(THREAD_ACCESS_RIGHTS(WRITE_DAC), false, id) } {
            covered += usize::from(dacl.apply(handle).is_ok());
            // SAFETY: opened above.
            let _ = unsafe { CloseHandle(handle) };
        }
    }
    covered
}

/// The ids of the threads of process `pid`, from a snapshot of the whole system.
#[cfg(test)]
pub fn threads_of(pid: u32) -> Vec<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
    };
    let mut ids = Vec::new();
    // SAFETY: a snapshot of all threads, closed below.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return ids;
    };
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` has its size set, as the walk requires.
    let mut more = unsafe { Thread32First(snap, &mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == pid {
            ids.push(entry.th32ThreadID);
        }
        more = unsafe { Thread32Next(snap, &mut entry) }.is_ok();
    }
    let _ = unsafe { CloseHandle(snap) };
    ids
}

const DLL_THREAD_ATTACH: u32 = 2;

/// Runs on every new thread before its own code. The loader calls TLS callbacks listed
/// in `.CRT$XL*` for each thread it starts.
unsafe extern "system" fn on_thread(_module: *mut c_void, reason: u32, _reserved: *mut c_void) {
    if reason == DLL_THREAD_ATTACH {
        if let Some(dacl) = THREAD_DACL.get() {
            // SAFETY: the pseudo handle always has full access to this thread.
            let _ = dacl.apply(unsafe { GetCurrentThread() });
        }
    }
}

#[used]
#[link_section = ".CRT$XLY"]
static ON_THREAD: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) = on_thread;

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_ACCESS_RIGHTS};

    #[test]
    fn dacls_build_and_name_this_user() {
        let user = user_sid().unwrap();
        // Revision 1, at least one sub-authority.
        assert_eq!(user[0] & 0xff, 1);
        assert!(Dacl::new(PROCESS_DENIED, PROCESS_ALL_ACCESS.0).is_ok());
        assert!(Dacl::new(THREAD_DENIED, THREAD_ALL_ACCESS.0).is_ok());
        assert_eq!(PROCESS_DENIED & 0x0010, 0x0010, "VM_READ");
        assert_eq!(
            PROCESS_DENIED & 0x1000,
            0,
            "QUERY_LIMITED_INFORMATION stays, the host checks our image"
        );
    }

    /// CI runs as an administrator with the debug privilege on, which no DACL stops. The
    /// promise is about ordinary programs, so the test gives it up first.
    pub(crate) fn give_up_debug_privilege() {
        use windows::Win32::Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES,
            SE_PRIVILEGE_REMOVED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token = HANDLE::default();
        let mut state = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Attributes: SE_PRIVILEGE_REMOVED,
                ..Default::default()
            }],
        };
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token).unwrap();
            LookupPrivilegeValueW(
                None,
                windows::core::w!("SeDebugPrivilege"),
                &mut state.Privileges[0].Luid,
            )
            .unwrap();
            // Succeeds without doing anything when the token never had it.
            AdjustTokenPrivileges(token, false, Some(&state), 0, None, None).unwrap();
            let _ = CloseHandle(token);
        }
    }

    /// Applies the process DACL in a child process and checks this process can no longer
    /// read its memory but can still ask for its image name.
    #[test]
    fn a_protected_child_refuses_memory_reads() {
        if std::env::var_os("OBSKURE_DACL_CHILD").is_some() {
            return;
        }
        give_up_debug_privilege();
        let exe = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(exe)
            .args([
                "--exact",
                "harden::dacl::tests::child_protects_and_waits",
                "--nocapture",
                "--include-ignored",
            ])
            .env("OBSKURE_DACL_CHILD", "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = child.stdout.take().unwrap();
        let mut seen = String::new();
        let mut buf = [0u8; 256];
        use std::io::Read;
        while !seen.contains("protected") {
            let n = out.read(&mut buf).unwrap();
            assert!(n > 0, "child ended: {seen}");
            seen.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        let pid = child.id();
        let open = |rights: u32| unsafe { OpenProcess(PROCESS_ACCESS_RIGHTS(rights), false, pid) };
        let denied = open(PROCESS_VM_READ.0);
        let limited = open(0x1000);
        let threads = threads_of(pid);
        let hijackable: Vec<u32> = threads
            .iter()
            .copied()
            .filter(
                |&id| match unsafe { OpenThread(THREAD_SET_CONTEXT, false, id) } {
                    Ok(h) => {
                        let _ = unsafe { CloseHandle(h) };
                        true
                    }
                    Err(_) => false,
                },
            )
            .collect();
        let _ = child.kill();
        let _ = child.wait();
        assert!(denied.is_err(), "VM_READ must be denied");
        assert!(
            threads.len() >= 2,
            "main thread and the late one: {threads:?}"
        );
        assert!(
            hijackable.is_empty(),
            "threads open to SET_CONTEXT: {hijackable:?}"
        );
        let limited = limited.expect("QUERY_LIMITED_INFORMATION is allowed");
        unsafe { CloseHandle(limited) }.unwrap();
    }

    #[test]
    #[ignore = "run by a_protected_child_refuses_memory_reads"]
    fn child_protects_and_waits() {
        if std::env::var_os("OBSKURE_DACL_CHILD").is_none() {
            return;
        }
        protect_process().unwrap();
        protect_threads();
        // A thread started afterwards gets its DACL from the TLS callback.
        let late = std::thread::spawn(|| std::thread::sleep(std::time::Duration::from_secs(20)));
        std::thread::sleep(std::time::Duration::from_millis(100));
        println!("protected");
        late.join().unwrap();
    }
}
