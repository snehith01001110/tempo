//! Real-time scheduling for the render thread (PF-05, ADR 0038): a Mach time-constraint
//! policy, and membership of the output device's audio workgroup.
//!
//! Proved first with the smallest program on macOS 27 (Apple silicon): `thread_policy_set`
//! with `THREAD_TIME_CONSTRAINT_POLICY` returns `KERN_SUCCESS` for an ordinary thread of an
//! unprivileged process, and `thread_policy_get` reads the values back; the default output
//! device's `kAudioDevicePropertyIOThreadOSWorkgroup` is a workgroup that a thread of ours can
//! join and leave (`os_workgroup_join` returns 0).

use std::time::Duration;

/// Gives the calling thread a time-constraint policy: in every `period` it needs `computation`
/// of processor time, finished within `constraint` of the period's start. Returns whether the
/// kernel accepted it; when it did not, the thread keeps its ordinary policy.
pub(crate) fn enter_time_constraint(
    period: Duration,
    computation: Duration,
    constraint: Duration,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        let mut timebase = mac::Timebase { numer: 0, denom: 0 };
        // SAFETY: mach_timebase_info writes the two integers of the struct we pass it.
        if unsafe { mac::mach_timebase_info(&raw mut timebase) } != 0 || timebase.numer == 0 {
            return false;
        }
        // Mach absolute time units: ns × denom / numer (125/3 on Apple silicon: 24 MHz).
        let ticks = |d: Duration| -> u32 {
            let t = d.as_nanos() * u128::from(timebase.denom) / u128::from(timebase.numer);
            u32::try_from(t).unwrap_or(u32::MAX)
        };
        let mut policy = libc::thread_time_constraint_policy {
            period: ticks(period),
            computation: ticks(computation),
            constraint: ticks(constraint),
            preemptible: 1,
        };
        // SAFETY: pthread_self is always valid for the calling thread, and
        // pthread_mach_thread_np only reads it.
        let thread = unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) };
        // SAFETY: `policy` is a live thread_time_constraint_policy and the count is its size in
        // integers, as the flavour requires; the kernel only reads it.
        let rc = unsafe {
            libc::thread_policy_set(
                thread,
                libc::THREAD_TIME_CONSTRAINT_POLICY as libc::thread_policy_flavor_t,
                (&raw mut policy).cast::<libc::integer_t>(),
                libc::THREAD_TIME_CONSTRAINT_POLICY_COUNT,
            )
        };
        rc == libc::KERN_SUCCESS
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (period, computation, constraint);
        false
    }
}

/// Membership of the default output device's audio workgroup, for the thread that joined. It
/// leaves when dropped, on the same thread (the type is neither `Send` nor `Sync`).
pub(crate) struct Workgroup {
    #[cfg(target_os = "macos")]
    group: *mut std::ffi::c_void,
    #[cfg(target_os = "macos")]
    token: Box<mac::JoinToken>,
}

/// Joins the default output device's audio workgroup from the calling thread, so the system
/// schedules its work with the device's own I/O thread. `None` when the device offers none or
/// joining fails.
pub(crate) fn join_output_workgroup() -> Option<Workgroup> {
    #[cfg(target_os = "macos")]
    {
        mac::join()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

impl Drop for Workgroup {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        // SAFETY: `group` is the retained workgroup this thread joined with `token`, and the
        // type cannot leave the joining thread; it is left once and released once.
        unsafe {
            mac::os_workgroup_leave(self.group, &raw mut *self.token);
            mac::os_release(self.group);
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    /// `AudioObjectPropertyAddress`.
    #[repr(C)]
    struct PropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    /// `os_workgroup_join_token_s`: a signature and 36 opaque bytes (`os/workgroup_object.h`).
    #[repr(C)]
    pub(super) struct JoinToken {
        sig: u32,
        opaque: [u8; 36],
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const PropertyAddress,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
    }

    /// `mach_timebase_info_data_t`.
    #[repr(C)]
    pub(super) struct Timebase {
        pub(super) numer: u32,
        pub(super) denom: u32,
    }

    unsafe extern "C" {
        pub(super) fn mach_timebase_info(info: *mut Timebase) -> libc::kern_return_t;
        fn os_workgroup_join(group: *mut c_void, token: *mut JoinToken) -> i32;
        pub(super) fn os_workgroup_leave(group: *mut c_void, token: *mut JoinToken);
        pub(super) fn os_release(object: *mut c_void);
    }

    const fn code(s: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*s)
    }
    const SYSTEM_OBJECT: u32 = 1;
    const SCOPE_GLOBAL: u32 = code(b"glob");
    const DEFAULT_OUTPUT_DEVICE: u32 = code(b"dOut");
    const IO_THREAD_WORKGROUP: u32 = code(b"oswg");

    /// Reads one fixed-size global property of a CoreAudio object.
    fn property<T: Copy>(object: u32, selector: u32, empty: T) -> Option<T> {
        let address = PropertyAddress {
            selector,
            scope: SCOPE_GLOBAL,
            element: 0,
        };
        let mut value = empty;
        let mut size = u32::try_from(size_of::<T>()).ok()?;
        // SAFETY: `value` is a live T and `size` its size in bytes; CoreAudio writes at most
        // `size` bytes and reports how many it wrote.
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                &raw const address,
                0,
                std::ptr::null(),
                &raw mut size,
                (&raw mut value).cast::<c_void>(),
            )
        };
        (status == 0 && size as usize == size_of::<T>()).then_some(value)
    }

    pub(super) fn join() -> Option<super::Workgroup> {
        let device = property(SYSTEM_OBJECT, DEFAULT_OUTPUT_DEVICE, 0u32)?;
        // The property hands over a retained os_workgroup_t: released in Workgroup's drop, or
        // here when joining fails.
        let group = property(device, IO_THREAD_WORKGROUP, std::ptr::null_mut::<c_void>())?;
        if group.is_null() {
            return None;
        }
        let mut token = Box::new(JoinToken {
            sig: 0,
            opaque: [0; 36],
        });
        // SAFETY: `group` is a live workgroup we hold a reference to; `token` is a writable
        // token that stays at one address (boxed) until the matching leave.
        let rc = unsafe { os_workgroup_join(group, &raw mut *token) };
        if rc != 0 {
            // SAFETY: releases the reference the property handed over, once.
            unsafe { os_release(group) };
            return None;
        }
        Some(super::Workgroup { group, token })
    }
}
