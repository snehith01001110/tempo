//! Thin wrappers over operating-system calls. The only `unsafe` in this crate lives here.
#![allow(unsafe_code)]

pub(crate) mod alloc;
pub(crate) mod music_understanding;
pub(crate) mod realtime;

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

/// Lowers another process of ours (an analysis worker) to macOS background priority, as
/// [`enter_background_priority`] does for the calling one. A no-op elsewhere. Returns whether
/// the call succeeded.
pub(crate) fn background_process(pid: u32) -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: setpriority takes plain integers and touches no memory we own;
        // PRIO_DARWIN_PROCESS with a pid targets that process, a child of ours.
        let rc = unsafe { libc::setpriority(libc::PRIO_DARWIN_PROCESS, pid, libc::PRIO_DARWIN_BG) };
        rc == 0
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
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

/// Marks a worker process already running under its QoS clamp (see
/// [`enter_utility_priority`]), so it does not re-execute itself again.
#[cfg(target_os = "macos")]
const CLAMPED_MARK: &str = "DJ_WORKER_QOS_CLAMPED";

/// Puts the whole process, every thread it has and will have, under macOS's utility QoS
/// clamp: below anything interactive or real-time, above background (which is throttled about
/// four times, PF-02). A clamp can only be set when a process starts, so this replaces the
/// process with itself, same pid, arguments and environment, started under the clamp; it
/// returns only if that failed (`false`), or at once (`true`) in the process it started. Call
/// it first thing in `main`'s path, before any thread or file is opened. A no-op returning
/// `false` elsewhere. Threads do not inherit a thread's own QoS, which is why the process-wide
/// clamp is used (proved in the PF-02 record).
pub(crate) fn enter_utility_priority() -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        if std::env::var_os(CLAMPED_MARK).is_some() {
            return true;
        }
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let Ok(path) = CString::new(exe.as_os_str().as_bytes()) else {
            return false;
        };
        let Ok(args) = std::env::args_os()
            .map(|a| CString::new(a.as_bytes()))
            .collect::<Result<Vec<_>, _>>()
        else {
            return false;
        };
        let Ok(mut envs) = std::env::vars_os()
            .map(|(k, v)| {
                let mut b = k.as_bytes().to_vec();
                b.push(b'=');
                b.extend_from_slice(v.as_bytes());
                CString::new(b)
            })
            .collect::<Result<Vec<_>, _>>()
        else {
            return false;
        };
        let Ok(mark) = CString::new(format!("{CLAMPED_MARK}=1")) else {
            return false;
        };
        envs.push(mark);
        let mut argv: Vec<*mut libc::c_char> = args.iter().map(|a| a.as_ptr().cast_mut()).collect();
        argv.push(std::ptr::null_mut());
        let mut envp: Vec<*mut libc::c_char> = envs.iter().map(|e| e.as_ptr().cast_mut()).collect();
        envp.push(std::ptr::null_mut());
        let mut attr: libc::posix_spawnattr_t = std::ptr::null_mut();
        // SAFETY: `attr` is a valid out-pointer; init allocates the attribute object, which is
        // destroyed below on every path after a successful init.
        if unsafe { libc::posix_spawnattr_init(&mut attr) } != 0 {
            return false;
        }
        // SAFETY: `attr` was initialised above; the flag and the QoS class are plain values.
        // POSIX_SPAWN_SETEXEC makes posix_spawn replace this process (as execve does) instead of
        // starting a child. `path`, every pointer in `argv` and `envp` (each array ending in a
        // null) point into CStrings that outlive the call. On success the call does not return.
        let rc = unsafe {
            let mut rc = libc::posix_spawnattr_setflags(
                &mut attr,
                libc::POSIX_SPAWN_SETEXEC as libc::c_short,
            );
            if rc == 0 {
                rc = libc::posix_spawnattr_set_qos_class_np(
                    &mut attr,
                    libc::qos_class_t::QOS_CLASS_UTILITY,
                );
            }
            if rc == 0 {
                let mut pid: libc::pid_t = 0;
                rc = libc::posix_spawn(
                    &mut pid,
                    path.as_ptr(),
                    std::ptr::null(),
                    &attr,
                    argv.as_ptr(),
                    envp.as_ptr(),
                );
            }
            libc::posix_spawnattr_destroy(&mut attr);
            rc
        };
        let _ = rc;
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Reads an integer sysctl by name (macOS), `None` when it does not exist.
#[cfg(target_os = "macos")]
fn sysctl_u64(name: &std::ffi::CStr) -> Option<u64> {
    let mut value = 0u64;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: `name` is a valid C string; `value` is a writable buffer of `len` bytes and `len`
    // is updated to the bytes written (4 or 8 for the integer sysctls read here); no new value
    // is set (null, 0).
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    match (rc, len) {
        (0, 8) => Some(value),
        // A 32-bit value lands in the low bytes on this little-endian machine.
        (0, 4) => Some(value & 0xFFFF_FFFF),
        _ => None,
    }
}

/// Number of performance cores (macOS `hw.perflevel0.physicalcpu`), else the logical cores.
pub(crate) fn performance_cores() -> usize {
    #[cfg(target_os = "macos")]
    if let Some(n) = sysctl_u64(c"hw.perflevel0.physicalcpu").filter(|&n| n > 0) {
        return n as usize;
    }
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

/// Physical memory in bytes (macOS `hw.memsize`), `None` when unknown.
pub(crate) fn physical_memory() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        sysctl_u64(c"hw.memsize")
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Resource use of process `pid` as macOS counts it (`proc_pid_rusage`, version 2): its
/// physical footprint in bytes (what Activity Monitor shows as memory, and what the system
/// counts against it under memory pressure) and its page-ins (major page faults: pages read
/// back from disk or the compressor). `None` elsewhere or when the process cannot be read.
pub(crate) fn process_usage(pid: u32) -> Option<ProcessUsage> {
    #[cfg(target_os = "macos")]
    {
        let pid = libc::c_int::try_from(pid).ok()?;
        // SAFETY: rusage_info_v2 is plain data; all-zero is a valid value.
        let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is a writable rusage_info_v2, the layout RUSAGE_INFO_V2 asks for; the
        // call writes only into it.
        let rc =
            unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut info).cast()) };
        (rc == 0).then_some(ProcessUsage {
            footprint_bytes: info.ri_phys_footprint,
            pageins: info.ri_pageins,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        None
    }
}

/// CPU time the calling thread has used, seconds (`CLOCK_THREAD_CPUTIME_ID`); `None` when the
/// clock cannot be read.
pub(crate) fn thread_cpu_s() -> Option<f64> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a writable timespec; the call writes only into it.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut ts) };
    (rc == 0).then_some(ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9)
}

/// What [`process_usage`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProcessUsage {
    /// Physical footprint, bytes.
    pub(crate) footprint_bytes: u64,
    /// Page-ins (major page faults) since the process started.
    pub(crate) pageins: u64,
}

/// The system's memory pressure level (macOS `kern.memorystatus_vm_pressure_level`: 1
/// normal, 2 warning, 4 critical), `None` elsewhere.
pub(crate) fn memory_pressure_level() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        sysctl_u64(c"kern.memorystatus_vm_pressure_level")
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Stops (`true`) or continues (`false`) process `pid` with SIGSTOP or SIGCONT: how a heavy
/// job in another process waits for one with more right of way (PF-07). Returns whether the
/// signal was sent.
pub(crate) fn pause_process(pid: u32, stop: bool) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    let signal = if stop { libc::SIGSTOP } else { libc::SIGCONT };
    // SAFETY: kill takes plain integers; `pid` is a child this process started and still
    // holds (not yet waited for), so it cannot name another process.
    unsafe { libc::kill(pid, signal) == 0 }
}

/// Asks process `pid` (an analysis worker of ours) to end with SIGTERM, continuing it first
/// with SIGCONT in case the scheduler stopped it (a stopped process holds SIGTERM pending).
/// Returns whether the signal was sent.
pub(crate) fn end_process(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: kill takes plain integers; `pid` is a child this process started and still
    // holds (not yet waited for), so it cannot name another process.
    unsafe { libc::kill(pid, libc::SIGCONT) == 0 && libc::kill(pid, libc::SIGTERM) == 0 }
}

/// Set by [`on_end_signal`]: SIGTERM or SIGHUP arrived.
static END_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The handler of SIGTERM and SIGHUP in an analysis worker: it only sets [`END_ASKED`] (an
/// atomic store, safe in a signal handler); the worker's watch thread does the rest.
extern "C" fn on_end_signal(_signal: libc::c_int) {
    END_ASKED.store(true, std::sync::atomic::Ordering::Release);
}

/// Catches SIGTERM and SIGHUP in this process (an analysis worker) so that it can end cleanly
/// (see [`end_asked`]) instead of where it stands; this also replaces an "ignore" disposition
/// inherited from whoever started it. SIGHUP is what the system sends a stopped worker whose
/// parent died (its process group is then orphaned), with SIGCONT. Returns whether both
/// handlers were installed.
pub(crate) fn catch_end_signals() -> bool {
    let handler: extern "C" fn(libc::c_int) = on_end_signal;
    let mut ok = true;
    for signal in [libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: sigaction is plain data; all-zero is a valid value, then filled in. The
        // handler only stores to an atomic, which is async-signal-safe. SA_RESTART keeps the
        // system calls the worker is in (reads, the database) from failing with EINTR.
        let rc = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handler as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&raw mut action.sa_mask);
            libc::sigaction(signal, &raw const action, std::ptr::null_mut())
        };
        ok &= rc == 0;
    }
    ok
}

/// Whether SIGTERM or SIGHUP arrived since [`catch_end_signals`].
pub(crate) fn end_asked() -> bool {
    END_ASKED.load(std::sync::atomic::Ordering::Acquire)
}

/// Ends this process at once with `code` (`_exit`): no exit handlers run, so nothing another
/// thread is using (a model, Apple's frameworks) is torn down under it.
pub(crate) fn exit_now(code: i32) -> ! {
    // SAFETY: _exit takes a plain integer and does not return; it skips exit handlers on
    // purpose (see above). Open files close; a database write in progress is rolled back by
    // SQLite's journal at the next open.
    unsafe { libc::_exit(code) }
}

/// Ignores SIGTERM in this process from now on: the engine, once the app that started it has
/// gone, finishes saving the set even if the app's SIGTERM comes first (the app ends it by
/// force a few seconds later). Its analysis workers catch SIGTERM themselves
/// ([`catch_end_signals`]), so the disposition they inherit does not matter.
pub(crate) fn ignore_sigterm() {
    // SAFETY: signal with SIG_IGN installs no handler code, only the "ignore" disposition for
    // this process.
    unsafe {
        libc::signal(libc::SIGTERM, libc::SIG_IGN);
    }
}
