//! AudioToolbox's `ExtAudioFile` and the OS build number, wrapped. The only `unsafe` in this
//! crate lives here (ADR 0039). macOS only; elsewhere every call reports "not available".
#![allow(unsafe_code)]

use std::path::Path;

/// What the file says about its audio, read before decoding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FileFormat {
    /// Native sample rate (for HE-AAC, the rate after spectral band replication).
    pub(crate) sample_rate_hz: f64,
    /// Channels.
    pub(crate) channels: u32,
    /// The codec's four-character code (`aac `, `aach`, `aacp`, `alac`, ...).
    pub(crate) format_id: [u8; 4],
    /// Whether the file has a packet table (priming and remainder frames), which
    /// `ExtAudioFile` uses to trim the encoder delay and padding.
    pub(crate) packet_table: bool,
    /// The frames the packet table says the file decodes to, when it has one: a hint for
    /// sizing buffers, never trusted as the length.
    pub(crate) frames: Option<u64>,
}

/// A failed AudioToolbox call: its `OSStatus`, and what was being done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OsError {
    /// The call's status code.
    pub(crate) status: i32,
    /// What was being done.
    pub(crate) what: &'static str,
}

impl std::fmt::Display for OsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = self.status.to_be_bytes();
        if code.iter().all(|b| b.is_ascii_graphic()) {
            write!(
                f,
                "{}: status '{}'",
                self.what,
                String::from_utf8_lossy(&code)
            )
        } else {
            write!(f, "{}: status {}", self.what, self.status)
        }
    }
}

#[cfg(target_os = "macos")]
mod sys {
    use std::ffi::{c_char, c_int, c_void};

    pub(super) type OsStatus = i32;
    pub(super) type ExtAudioFileRef = *mut c_void;
    pub(super) type AudioFileId = *mut c_void;
    pub(super) type CfUrlRef = *const c_void;

    /// `AudioStreamBasicDescription`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(super) struct Asbd {
        pub(super) sample_rate: f64,
        pub(super) format_id: u32,
        pub(super) format_flags: u32,
        pub(super) bytes_per_packet: u32,
        pub(super) frames_per_packet: u32,
        pub(super) bytes_per_frame: u32,
        pub(super) channels_per_frame: u32,
        pub(super) bits_per_channel: u32,
        pub(super) reserved: u32,
    }

    /// `AudioBuffer`.
    #[repr(C)]
    pub(super) struct AudioBuffer {
        pub(super) number_channels: u32,
        pub(super) data_byte_size: u32,
        pub(super) data: *mut c_void,
    }

    /// `AudioBufferList` with one buffer (interleaved samples).
    #[repr(C)]
    pub(super) struct AudioBufferList {
        pub(super) number_buffers: u32,
        pub(super) buffers: [AudioBuffer; 1],
    }

    /// `AudioFilePacketTableInfo`.
    #[repr(C)]
    #[derive(Default)]
    pub(super) struct PacketTableInfo {
        pub(super) valid_frames: i64,
        pub(super) priming_frames: i32,
        pub(super) remainder_frames: i32,
    }

    const fn code(c: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*c)
    }

    pub(super) const EXT_FILE_DATA_FORMAT: u32 = code(b"ffmt");
    pub(super) const EXT_CLIENT_DATA_FORMAT: u32 = code(b"cfmt");
    pub(super) const EXT_AUDIO_FILE: u32 = code(b"afil");
    pub(super) const FILE_PACKET_TABLE_INFO: u32 = code(b"pnfo");
    pub(super) const FORMAT_LINEAR_PCM: u32 = code(b"lpcm");
    pub(super) const FLAG_IS_FLOAT: u32 = 1;
    pub(super) const FLAG_IS_PACKED: u32 = 8;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        pub(super) fn CFURLCreateFromFileSystemRepresentation(
            allocator: *const c_void,
            buffer: *const u8,
            buf_len: isize,
            is_directory: u8,
        ) -> CfUrlRef;
        pub(super) fn CFRelease(cf: *const c_void);
    }

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        pub(super) fn ExtAudioFileOpenURL(url: CfUrlRef, file: *mut ExtAudioFileRef) -> OsStatus;
        pub(super) fn ExtAudioFileDispose(file: ExtAudioFileRef) -> OsStatus;
        pub(super) fn ExtAudioFileGetProperty(
            file: ExtAudioFileRef,
            id: u32,
            size: *mut u32,
            data: *mut c_void,
        ) -> OsStatus;
        pub(super) fn ExtAudioFileSetProperty(
            file: ExtAudioFileRef,
            id: u32,
            size: u32,
            data: *const c_void,
        ) -> OsStatus;
        pub(super) fn ExtAudioFileRead(
            file: ExtAudioFileRef,
            frames: *mut u32,
            data: *mut AudioBufferList,
        ) -> OsStatus;
        pub(super) fn AudioFileGetProperty(
            file: AudioFileId,
            id: u32,
            size: *mut u32,
            data: *mut c_void,
        ) -> OsStatus;
    }

    unsafe extern "C" {
        pub(super) fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }
}

/// The running system's build (`26A434`), from `kern.osversion`; `None` if it cannot be read
/// or not on macOS.
pub(crate) fn os_build() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let name = c"kern.osversion";
        let mut buf = [0u8; 64];
        let mut len = buf.len();
        // SAFETY: `name` is a NUL-terminated string; `buf` is writable for `len` bytes and
        // `len` is passed by pointer as sysctlbyname expects; no new value is set (null, 0).
        let rc = unsafe {
            sys::sysctlbyname(
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                &raw mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 {
            return None;
        }
        let text = buf.get(..len.min(buf.len()))?;
        let text = text.split(|&b| b == 0).next()?;
        let s = std::str::from_utf8(text).ok()?.trim();
        (!s.is_empty()).then(|| s.to_owned())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// An open audio file, decoding to interleaved `f32` at its own rate.
pub(crate) struct ExtFile {
    #[cfg(target_os = "macos")]
    file: sys::ExtAudioFileRef,
    format: FileFormat,
}

impl ExtFile {
    /// Opens `path` and sets the client format to interleaved 32-bit float at the file's own
    /// sample rate and channel count, so `ExtAudioFile` decodes, and trims the encoder delay
    /// and padding by the file's packet table, without resampling or mixing.
    #[cfg(target_os = "macos")]
    pub(crate) fn open(path: &Path) -> Result<Self, OsError> {
        use std::os::unix::ffi::OsStrExt;
        let bytes = path.as_os_str().as_bytes();
        let fail = |status, what| OsError { status, what };
        // SAFETY: `bytes` is valid for `bytes.len()` bytes for the duration of the call; a
        // null allocator means the default one. The returned URL is released below.
        let url = unsafe {
            sys::CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                0,
            )
        };
        if url.is_null() {
            return Err(fail(-1, "making a file URL"));
        }
        let mut file: sys::ExtAudioFileRef = std::ptr::null_mut();
        // SAFETY: `url` is a valid CFURL; `file` is a valid out-pointer.
        let st = unsafe { sys::ExtAudioFileOpenURL(url, &raw mut file) };
        // SAFETY: `url` came from a Create function and is released once; ExtAudioFile keeps
        // its own reference if it needs one.
        unsafe { sys::CFRelease(url) };
        if st != 0 || file.is_null() {
            return Err(fail(st, "opening the file"));
        }
        // From here `this` owns `file` and disposes of it on every return.
        let mut this = Self {
            file,
            format: FileFormat {
                sample_rate_hz: 0.0,
                channels: 0,
                format_id: [0; 4],
                packet_table: false,
                frames: None,
            },
        };
        let mut asbd = sys::Asbd::default();
        let mut size = std::mem::size_of::<sys::Asbd>() as u32;
        // SAFETY: `asbd` is a writable AudioStreamBasicDescription of `size` bytes.
        let st = unsafe {
            sys::ExtAudioFileGetProperty(
                this.file,
                sys::EXT_FILE_DATA_FORMAT,
                &raw mut size,
                (&raw mut asbd).cast(),
            )
        };
        if st != 0 {
            return Err(fail(st, "reading the file's format"));
        }
        let mut audio_file: sys::AudioFileId = std::ptr::null_mut();
        let mut size = std::mem::size_of::<sys::AudioFileId>() as u32;
        // SAFETY: `audio_file` is a writable pointer-sized slot of `size` bytes; the
        // AudioFileID it receives is owned by the ExtAudioFile and not released here.
        let st = unsafe {
            sys::ExtAudioFileGetProperty(
                this.file,
                sys::EXT_AUDIO_FILE,
                &raw mut size,
                (&raw mut audio_file).cast(),
            )
        };
        let (mut packet_table, mut frames) = (false, None);
        if st == 0 && !audio_file.is_null() {
            let mut info = sys::PacketTableInfo::default();
            let mut size = std::mem::size_of::<sys::PacketTableInfo>() as u32;
            // SAFETY: `audio_file` is the open file's AudioFileID; `info` is a writable
            // AudioFilePacketTableInfo of `size` bytes.
            let st = unsafe {
                sys::AudioFileGetProperty(
                    audio_file,
                    sys::FILE_PACKET_TABLE_INFO,
                    &raw mut size,
                    (&raw mut info).cast(),
                )
            };
            packet_table = st == 0;
            frames = (st == 0 && info.valid_frames > 0).then_some(info.valid_frames as u64);
        }
        let channels = asbd.channels_per_frame;
        if channels == 0 || asbd.sample_rate <= 0.0 {
            return Err(fail(0, "the file has no audio channels"));
        }
        let client = sys::Asbd {
            sample_rate: asbd.sample_rate,
            format_id: sys::FORMAT_LINEAR_PCM,
            format_flags: sys::FLAG_IS_FLOAT | sys::FLAG_IS_PACKED,
            bytes_per_packet: 4 * channels,
            frames_per_packet: 1,
            bytes_per_frame: 4 * channels,
            channels_per_frame: channels,
            bits_per_channel: 32,
            reserved: 0,
        };
        // SAFETY: `client` is a valid AudioStreamBasicDescription of the size given.
        let st = unsafe {
            sys::ExtAudioFileSetProperty(
                this.file,
                sys::EXT_CLIENT_DATA_FORMAT,
                std::mem::size_of::<sys::Asbd>() as u32,
                (&raw const client).cast(),
            )
        };
        if st != 0 {
            return Err(fail(st, "setting the decoded format"));
        }
        this.format = FileFormat {
            sample_rate_hz: asbd.sample_rate,
            channels,
            format_id: asbd.format_id.to_be_bytes(),
            packet_table,
            frames,
        };
        Ok(this)
    }

    /// Not available off macOS.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn open(_path: &Path) -> Result<Self, OsError> {
        Err(OsError {
            status: 0,
            what: "AudioToolbox exists only on macOS",
        })
    }

    /// What the file holds.
    pub(crate) fn format(&self) -> FileFormat {
        self.format
    }

    /// Decodes up to `buf.len() / channels` frames into `buf` (interleaved). Returns the
    /// number of frames decoded: 0 at the end of the file.
    #[cfg(target_os = "macos")]
    pub(crate) fn read(&mut self, buf: &mut [f32]) -> Result<usize, OsError> {
        let channels = self.format.channels as usize;
        let frames = buf.len() / channels.max(1);
        let mut n = u32::try_from(frames).unwrap_or(u32::MAX);
        let mut list = sys::AudioBufferList {
            number_buffers: 1,
            buffers: [sys::AudioBuffer {
                number_channels: self.format.channels,
                data_byte_size: n.saturating_mul(4 * self.format.channels),
                data: buf.as_mut_ptr().cast(),
            }],
        };
        // SAFETY: the list describes `buf`, writable for `n * channels` floats (n frames of
        // the interleaved client format set in `open`); `n` is in/out as ExtAudioFileRead
        // expects; `self.file` is open.
        let st = unsafe { sys::ExtAudioFileRead(self.file, &raw mut n, &raw mut list) };
        if st != 0 {
            return Err(OsError {
                status: st,
                what: "decoding",
            });
        }
        Ok((n as usize).min(frames))
    }

    /// Not available off macOS.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn read(&mut self, _buf: &mut [f32]) -> Result<usize, OsError> {
        Ok(0)
    }
}

impl Drop for ExtFile {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        // SAFETY: `self.file` was opened by ExtAudioFileOpenURL and is disposed of once, here.
        unsafe {
            sys::ExtAudioFileDispose(self.file);
        }
    }
}
