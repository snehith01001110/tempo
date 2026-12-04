# ADR 0044: The output device's own rate and channels, a converter in the callback, paced reopens

Status: Accepted (2026-12-03). Amends ADR 0015 (the live process) and ADR 0038 (the device
buffer).

## Context

The owner switched macOS's output to a Bluetooth speaker while a set played. The console said
the engine's clock had stopped, and the engine logged
`output device: output stream error: Sample rate 48000 Hz is not supported` twice a second
for as long as it ran. The speaker (A2DP) runs at 44,100 Hz only.

What happened, from the code and `cpal` 0.18's CoreAudio backend:

- The engine opened the default device at `engine.sample_rate_hz` (48 kHz), stereo, always.
  `cpal` sets the device's nominal rate to the one asked for and fails when the device does
  not offer it (`set_sample_rate` → `UnsupportedConfig`).
- A stream on the default device follows the system's output: CoreAudio reroutes it and `cpal`
  reports `DeviceChanged` through the error callback. The engine treated every error as a lost
  device, so it dropped a stream that was still playing and reopened at 48 kHz, which the new
  device refused. The retry ran every `reopen_retry_ms` (500 ms), forever, logging each time.
- The same error callback also carries overload reports (`Xrun`): each one closed and
  reopened a working stream.

## Decision

**The engine's rate does not change.** It renders at `engine.sample_rate_hz` whatever the
device runs at, so offline and live renders stay identical sample for sample and every
analysis and timeline number keeps its meaning.

**The device is opened at a format it offers** (`dj_engine::adapt::choose_format`). The rate:
the engine's when the device offers it (no conversion, as before); else the rate the device
runs at now; else the offered rate nearest the engine's (the higher on a tie). The channels:
two when offered at that rate; else the count the device runs at; else the most it offers.
Bluetooth A2DP opens at 44.1 kHz stereo, hands-free at 16 or 24 kHz mono, an interface that
only offers eight channels at eight.

**A converter sits between the ring and the device** (`DeviceAdapter`, in the callback). Same
rate and stereo: the frames pass straight through, untouched. Another rate: `rubato`'s
synchronous FFT resampler (already a dependency, used to load tracks), fixed chunks of at
least 512 device frames, allocated when the stream is built; the callback allocates nothing,
takes no lock and never fails (a resampler error plays silence). Measured (unit tests,
48 kHz to 44.1, 88.2, 96, 24 and 16 kHz): flat within 0.0001 dB up to 0.9 of the lower
Nyquist (20 kHz at most), signal to residual at least 134 dB, a tone above the device's
Nyquist left at −137 dB or lower. Its delay is 11 to 32 ms, added to what is heard after the
render look-ahead. Channels: one gets the mean of left and right; more than two get left and
right first, silence after.

**A change of output device reopens at the new device's format.** On `DeviceChanged` the
control thread asks the callback to fade out (`underrun_fade_ms`, 3 ms) and, once it has (or
50 ms later), closes the stream and opens a new one on the new default device. The new stream
fades in over the same time; the fade-in is applied before the resampler, so the music's
restart never reaches it unfaded. The ring keeps the frames not yet heard: position goes on
from where the old device stopped, give or take what sat in the converter (up to one chunk,
about 10 to 30 ms). A device that reports itself lost (`DeviceNotAvailable` and the like), or
whose callback stops for 2 s, is reopened the same way, without the fade-out it can no longer
play. Overloads (`Xrun`) are counted as underruns, never a reason to reopen.

**Failed reopens are paced and said once.** The first retry comes `reopen_retry_ms` after the
failure, each further one twice as late, up to `reopen_retry_max_ms` (new, default 8 s); a
change of the system's output device retries at once. The log says an error when it is new
(and each successful reopen with its format), not at every retry. The status carries the
device's format and the reason it is closed (`metrics.device_rate_hz`, `device_channels`,
`device_resampled`, `device_error`, `device_reopens`); the Health sheet shows an "Output
device" row and the stalled-clock banner names the reason.

**The mock device takes the same path.** `MockOutput` offers a set of formats, opens through
`choose_format` and `DeviceAdapter`, and can switch device or lose it mid-set; the integration
test `dj-engine/tests/device_switch.rs` switches 48 → 44.1 → 48 kHz → 24 kHz mono → 96 kHz six
channels → 88.2 kHz and checks the reopen, the clock, the gap and the largest sample step.

**One reopen logic for both** (GW-06, amended 2026-12-03). The decisions above (lost, stalled,
changed with its fade-out, paced retries, the 250 ms look for a new device) live once, in
`dj-engine`'s `reopen` module, over a device backend: CoreAudio through `cpal` for
`CpalOutput`, a simulated device for `MockOutput`. The simulation behaves as `cpal` does on
CoreAudio: a change of default device reroutes a running stream and reports it; no default
device left stops the stream and reports it lost; another program changing the device's rate
invalidates the stream; a stream is built only at a format the device offers. It can also stall
without a word, refuse to start, and report an overload. The mock's clock is the device's (one
buffer per callback), so pacing and stall detection are deterministic in tests.
`dj-engine/tests/device_loss.rs` drives each case through the shared logic. A device that
appears while no stream is open is found at the next 250 ms look, as on CoreAudio (no event
reports it), not at once.

## Consequences

- A set survives the system's output changing to a device at any rate it offers, and a device
  that cannot be opened at all no longer fills the log.
- What is heard lags `heard_s` by the converter's delay (up to 32 ms) on a converted device;
  the status does not correct for it.
- The render thread stays in the first device's audio workgroup after a change of device (ADR
  0038); it rejoins only when the set restarts. Not measured as a problem; noted for the
  machine lane.
- A switch on real hardware cannot be automated: `docs/listening-checklist.md` (M10) asks the
  owner to switch to a Bluetooth speaker mid-set.
- Alternatives not taken: changing the engine's rate to the device's (breaks determinism, every
  timeline and cache is at the engine's rate); letting CoreAudio's rerouted stream convert
  (works only for a reroute, not for a reopen, which `cpal` refuses at an unsupported rate,
  and leaves the format unknown to the status); `rubato`'s asynchronous sinc resampler (the
  ratio is fixed, so the cheaper synchronous one suffices).
