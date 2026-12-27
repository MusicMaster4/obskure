//! Where DLLs may come from, and which legacy ways of loading code into a process are off.

use std::ffi::c_void;
use std::io;
use windows::Win32::System::LibraryLoader::{
    SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::SystemServices::{
    PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY, PROCESS_MITIGATION_IMAGE_LOAD_POLICY,
};
use windows::Win32::System::Threading::{
    ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy, SetProcessMitigationPolicy,
};

/// Image load policy bits: `NoRemoteImages`, `NoLowMandatoryLabelImages`.
const NO_REMOTE_OR_LOW_IMAGES: u32 = 0b11;
/// Extension point policy bit: `DisableExtensionPoints` (AppInit DLLs, Winsock LSPs,
/// global window hooks, legacy IMEs).
const DISABLE_EXTENSION_POINTS: u32 = 0b1;

/// DLLs load from System32 and the app folder only, never the current folder or PATH.
pub fn limit_dll_search() -> io::Result<()> {
    // SAFETY: a process-wide flag, no pointers.
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_APPLICATION_DIR)
    }?;
    Ok(())
}

pub fn set_mitigations() -> io::Result<()> {
    let mut image = PROCESS_MITIGATION_IMAGE_LOAD_POLICY::default();
    image.Anonymous.Flags = NO_REMOTE_OR_LOW_IMAGES;
    let mut points = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY::default();
    points.Anonymous.Flags = DISABLE_EXTENSION_POINTS;
    // SAFETY: each pointer and size describe a live policy struct of the matching kind.
    unsafe {
        SetProcessMitigationPolicy(
            ProcessImageLoadPolicy,
            std::ptr::from_ref(&image).cast::<c_void>(),
            std::mem::size_of_val(&image),
        )?;
        SetProcessMitigationPolicy(
            ProcessExtensionPointDisablePolicy,
            std::ptr::from_ref(&points).cast::<c_void>(),
            std::mem::size_of_val(&points),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessMitigationPolicy};

    /// Applies the policies to this test process, which does not mind, and reads them back.
    #[test]
    fn policies_take_effect() {
        limit_dll_search().unwrap();
        set_mitigations().unwrap();
        let mut image = PROCESS_MITIGATION_IMAGE_LOAD_POLICY::default();
        let mut points = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY::default();
        // SAFETY: as in `set_mitigations`, reading into live structs.
        unsafe {
            GetProcessMitigationPolicy(
                GetCurrentProcess(),
                ProcessImageLoadPolicy,
                std::ptr::from_mut(&mut image).cast(),
                std::mem::size_of_val(&image),
            )
            .unwrap();
            GetProcessMitigationPolicy(
                GetCurrentProcess(),
                ProcessExtensionPointDisablePolicy,
                std::ptr::from_mut(&mut points).cast(),
                std::mem::size_of_val(&points),
            )
            .unwrap();
            assert_eq!(
                image.Anonymous.Flags & NO_REMOTE_OR_LOW_IMAGES,
                NO_REMOTE_OR_LOW_IMAGES
            );
            assert_eq!(
                points.Anonymous.Flags & DISABLE_EXTENSION_POINTS,
                DISABLE_EXTENSION_POINTS
            );
        }
    }
}
