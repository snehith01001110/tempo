//! Thin wrappers over operating-system calls. The only `unsafe` in this crate lives here.
#![allow(unsafe_code)]

/// Lowers the whole process to macOS background priority: throttled CPU and I/O, so analysis
/// can never compete with audio. A no-op elsewhere. Returns whether the call succeeded.
pub(crate) fn enter_background_priority() -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: setpriority takes plain integers and touches no memory we own;
        // PRIO_DARWIN_PROCESS with who = 0 targets the calling process.
        let rc = unsafe { libc::setpriority(libc::PRIO_DARWIN_PROCESS, 0, libc::PRIO_DARWIN_BG) };
        rc == 0
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Lowers the calling thread to macOS background priority (throttled CPU and I/O), so work on
/// it never competes with audio. A no-op elsewhere. Returns whether the call succeeded.
pub(crate) fn enter_background_priority_thread() -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: setpriority takes plain integers and touches no memory we own;
        // PRIO_DARWIN_THREAD with who = 0 targets the calling thread.
        let rc = unsafe { libc::setpriority(libc::PRIO_DARWIN_THREAD, 0, libc::PRIO_DARWIN_BG) };
        rc == 0
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}
