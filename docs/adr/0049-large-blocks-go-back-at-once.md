# ADR 0049: Large blocks go back to the system at once

Status: Accepted (2026-12-03). M10 PF-04. Amends ADR 0037 ("A dropped song's memory is not
given back at once, for now").

## Context

PF-04's budget for playing without stems is 400 MB steady and 600 MB peak (four-minute tracks,
`dj bench playback`). After loading in pieces and sharing buffers it read 411 to 480 MB steady
and about 623 MB peak. ADR 0037 traced the rest to macOS's allocator: it keeps freed large
blocks resident in its large cache. Measured again for this ADR (`vmmap` on the engine during
the bench protocol, and a small C program):

- At 60 s into a cold start the engine held 287 MB of songs and 274 MB of freed large blocks
  ("Malloc Large (empty)"); at 120 s, 139 MB freed. The freed blocks are songs: while the set
  opens on its first two tracks, each track that joins can change the songs planned ahead,
  so songs are loaded and dropped.
- The cache keeps every freed block, whatever its size (six 46 MB blocks, two 200 MB ones),
  and lets go of them only about 30 s later and only if the process goes on allocating; idle,
  never. `malloc_zone_pressure_relief` frees nothing from it on this macOS (0 bytes).
  `madvise(MADV_FREE_REUSABLE)` lowers the physical footprint but not the resident size,
  which is what the budget is measured in.
- The measurer of played transitions was suspected (it renders each song alone over its
  whole clip) but it streams: `render_range` hands blocks to the meters, and it holds no
  rendered audio. It is not where the memory is.
- `MallocLargeCache=0` meets the budget but turns the cache off for every large block in the
  process, and slowed an audit from 62 to 87 s (ADR 0037).

## Decision

**The `dj` binary's global allocator maps blocks of 8 MB or more directly from the kernel and
unmaps them when they are freed** (`crates/dj-cli/src/ffi/alloc.rs`). Everything smaller goes
to the system allocator unchanged, caches included. Which path a block takes is a function of
its layout alone, so freeing and growing decide as allocating did.

- **What is that large.** A four-minute song's channel at 48 kHz is 46 MB; a stem window's
  channel is tens of MB; analysis and render buffers of whole tracks. Engine blocks,
  meters, waveforms and API data are far smaller.
- **Audio first.** A zeroed block is touched page by page before it is handed out, as the
  system's `calloc` does when it reuses a cached block, so the render thread never faults a
  page of it in. Other blocks are first written by whoever allocated them (the loader thread
  for a song). The render thread neither allocates nor frees (unchanged), so the unmap runs
  where the last reference is dropped: the control thread, the janitor, the loader.
- **Growing copies, never remaps** (ADR 0037's first trap): a mapped block grows into a new
  mapping, copied, the old one unmapped, so the new pages are resident.
- **Tagged.** The mappings carry the first application tag (240), so `vmmap` lists them as
  "Memory Tag 240", apart from the allocator's regions.
- **The whole binary.** It is not switched per command: a rule decided by the block alone has
  no state to get wrong. The audit and the analysis use it too, at no measured cost (the
  record of PF-04).
- The `unsafe` lives in an `ffi` module with `// SAFETY:` comments (AGENTS.md).

## Consequences

- A dropped song's memory goes back as its last reference is dropped. Playing steady is the
  songs held plus about 45 MB: 353 MB steady and 532 MB peak in the bench (469 and 602 before).
- Every large block costs a fresh mapping: its pages are zero-filled by the kernel on first
  touch instead of reused. For a block of 8 MB or more that is the same order as writing it
  once; the audit of the fixtures took the same time with and without it, and the analysis of
  the bench set less CPU (the PF-04 record).
- A library linked into the process that allocates through `malloc` directly (the system
  decoder, Core ML) keeps the system allocator's behaviour; only Rust's allocations change.
- If macOS's allocator changes how it keeps freed blocks, this stays correct; it can be
  removed by deleting the `#[global_allocator]` line.
