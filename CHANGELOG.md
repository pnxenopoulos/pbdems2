# Changelog

Notable pbdems2 changes live here.

## v0.4.6

- Index large recordings in parallel and check that each scan ends exactly at
  the next command boundary. Fall back to serial indexing on uncertainty.
  Expose the first command of each keyframe tick and an explicit worker budget.
- Add `PlaybackSession::collect_event_segments` to collect adapter events and
  entity state together in tick order. Include events before the full packet
  on a boundary tick and retry from signon if restart checks fail.
- Cache complete field lists up to 120 bits when a framed update contains
  no selected values. Check the selection, frame length and encoded paths
  through the finish operation before skipping a repeated update. Bind
  projections alongside serializers so entity updates avoid repeated
  class-name lookups.
- Borrow uncompressed command bodies during playback. Add optional borrowed
  readers for packet data, entity data and update lengths with an explicit
  fallback to the adapter's generated protobuf decoder.
- Add `PropertyFilter::for_tracked_query` and `EntityContainer::field_changes`
  for opt-in field group notifications, including lifecycle transitions and
  invalidation by a parent field.

## v0.4.5

- Reuse short field-path lists across full, projected and skipped entity
  updates. Each decoder has a bounded cache and verifies the entire encoding.
- Skip consecutive integer elements together when a query excludes the whole
  dynamic array. Preserve partial selections, decoding limits and error positions.
- Share bounded Snappy decompression across command bodies, string tables and
  individual entries while preserving their separate limits and errors.
- Parse field type syntax once for serializer metadata and decoder selection.
  Treat reversed angle brackets as a plain type name instead of panicking.
- Consolidate field conversions and prepared playback while preserving integer
  conversion rules, inclusive seeks and exclusive segment boundaries.
- Share entity and playback test fixtures and strengthen checks for checkpoint
  replay, nested types, decoder profiles and decompression limits.

## v0.4.4

- Add `PlaybackSession::collect_entity_snapshots` for projected tick data and
  `collect_active_snapshots` for stateless rows of active entities. Both verify
  full-packet restarts, preserve row order, and retry from signon on failure.
- Add `try_audited_segments` for consumers that validate their own boundaries,
  `keyframe_metadata` and `restore_cached_keyframe` for exact metadata, and
  `PreparedPlayback::map_segments` for ordered parallel collection.
- Let adapters call `CommandContext::skip_entity_payload` before copying or
  decoding entity protobuf messages during metadata-only playback.

## v0.4.3

- Add `PropertyFilter::for_query` to retain requested fields and subtrees along
  with the pointer and array state needed to clear stale values.
- Let adapters pass per-update bit lengths through `PacketEntities::with_update_lengths`.
  Filtered playback can then skip excluded classes and trailing unrequested fields.
- Add playback session methods to restore a keyframe's string tables and tick
  interval (`restore_keyframe_metadata`), return the adapter alongside the final
  state (`try_decode_segment_parts`), and replay selected command offsets in
  stream order (`inspect_commands`).
- Add `EntityContainer::same_replay_entities` to compare entity state across
  replay segments, including dormant entities, skipped slots, and exact float bits.
- Keep playback in one segment when command ticks move backward after signon so
  tick-based splits cannot omit or duplicate commands.
- Decode more field-path operations with a single prefix-table lookup.

## v0.4.2

- Resolve fixed-array elements by index and return numeric indices in field
  names. Reject out-of-range indices.

## v0.4.1

- Add immutable property filters for individual fields and nested subtrees. Use `PreparedPlayback::session_with_properties` or `EntityContainer::with_properties`.
- Use the same filter for initial state, baselines, deltas, seeks, segments, and checkpoints. Reject a different serializer schema. Keep full decoding on a separate path.
- Enforce string and binary-block limits when skipping values. Preserve 32-bit varint widths. Keep binary validation outside the common skip dispatcher.

## v0.4.0

- **Rust API change:** Use `[i16; 7]` field-path components and a new compact key layout. Resolve cached field keys again after an upgrade.
- Preserve field indices above 255. Reject paths outside the packed bounds.
- Use packed keys to remove child values when pointers clear or vectors shrink.
- Cache decoded class baselines. Invalidate the cache when bytes, schemas, clocks, or limits change. Rebuild it in cloned sessions.
- Share packet walking and entity creation across filtered and full parsing.
- Reduce work during field-path decoding, player entity parsing, and 3D vector skips. Preserve bounds checks and truncated-input errors.
- Fix integer overflow during 31-bit quantized-float setup.

## v0.3.6

- Add exact completed-tick checkpoints with validated replay continuation.
- Respect tick boundaries before `DEM_Stop`.

## v0.3.5

- Fix relative string-table index jumps so updates do not overwrite other entries.
- Validate full entity handles in `get_by_handle` to reject reused slots.
- Add optional ordered string-table change records. Identify snapshots separately.

## v0.3.4

- Added `cell_to_world_with_world_half` for Source 2 games whose cell grids
  use a different world extent, while preserving `cell_to_world` behavior.

## v0.3.3

- Decode and skip fields with the `fixed8` encoder. Keep the existing encoding for other fields.

## v0.3.2

- Decode common field-path Huffman operations through a safe prefix table,
  with the original tree path for long codes and short input tails.
- Reuse class-ID serializer bindings during entity updates. Schema replacement,
  cloned sessions, filtering, and manually inserted entities keep their behavior.
- Sped up single-component field-name lookups while keeping the public API and
  field-name matching behavior.
- Sped up unaligned bulk byte reads with a safe adjacent-byte copy loop.
- Made entity counts and empty checks constant time while preserving dormant,
  replaced, deleted, and truncated-slot behavior.
- Reduced temporary allocations in string-table decoding.
- Shared the tracked entity-update path between filtered and unfiltered decoding.
- Return bounds errors for oversized reader skips, byte reads, and short bit-copy
  output buffers instead of overflowing or panicking.
- Expanded benchmarks for packet framing, alignment, compression, filtering,
  prepared playback, seeking, and mmap input. Added cargo-criterion instructions,
  measured results, and benchmark smoke tests in CI.
- Added real-demo field-path captures, differential decoder tests, and paired
  Awpy/Boon dataset checks. Private profiling tools measure CPU and allocation
  costs without adding dependencies or instrumentation to the published library.

## v0.3.1

- Resolve serializer names with borrowed iterators and build dotted names in one
  string. Unrepresentable nested paths and invalid packed depths return `None`.
- Reuse field-cache entries without repeated map lookups, and share dynamic-array
  serializer construction while preserving decoder metadata.
- Centralize shared workspace dependencies and selected Rust lint conventions.
- Return parse errors for field-path operations that exceed seven nesting levels,
  pop past the root, or increment a nonexistent parent, instead of panicking on
  malformed entity updates.

## v0.3.0

- Added ordered per-tick entity lifecycle records for creation, updates,
  reactivation, leaving the PVS, deletion, and slot replacement.
- Added compact deletion tombstones with entity index, serial, class ID, and a
  shared class name. Replacements report the old deletion before the new
  creation.
- Added `EntityId { index, serial }` with helpers on entities and lifecycle
  records for reliable keys across slot reuse.
- Preserved entity serial numbers from the wire instead of leaving them at
  zero.
- Aligned filtered and unfiltered lifecycle behavior. Skipped classes stay
  silent, while tracked entities keep complete transition records.
- Defined callback clearing, sign-on baseline, and full-packet keyframe
  behavior without changing the existing `updated_indices` API.
- Added optional Serde serialization for entity identities and lifecycle
  records.
- Added focused lifecycle, identity, filtering, ordering, callback, and Serde
  tests, plus lifecycle-aware packet-entity benchmarks.

## v0.2.2

- Added a multi-page PBDEMS2 format and parser architecture guide to the
  docs.rs API documentation, covering command and packet framing, serializers,
  string tables, entity lifecycles and handles, adapters, seeking, and prepared
  playback.
- Added `PreparedPlayback::segment_plan`, which partitions a demo into a
  bounded, never-empty set of independently decodable ranges at full-packet
  keyframes. Planning accounts for the post-signon baseline and tail intervals
  and centralizes boundary arithmetic for parallel consumers.
- Added `PacketMessageFrame::payload_or_copy`, which borrows aligned protobuf
  payloads and otherwise reconstructs them in a caller-owned reusable scratch
  buffer.

## v0.2.1

- Restored Source 2's last-definition-wins behavior for duplicate flattened
  serializer names. Valid Counter-Strike 2 and Deadlock demos contain these
  duplicates, so rejecting them prevented both games from decoding signon.

## v0.2.0

- Added non-borrowing `PreparedPlayback` seeds that decode signon and build the
  header-only index once for repeated playback, seeking, and segments.
- Added consuming `PlaybackSession` runs with independent parser and adapter
  state, including parallel-session support when checkpoint state is
  `Send + Sync`.
- Added `CheckpointAdapter` so games preserve semantic signon state without
  cloning large scratch buffers or per-tick output.
- Added adapter-aware tick callbacks for game-specific state such as Boon event
  batches while keeping protobuf and event types outside the core crate.
- Added prepared/cold parity, filtering, seeking, segment, callback-failure,
  identity, isolation, and concurrency tests.
- Added prepared-demo identity and decode-limit validation, retained the first
  synchronization boundary in indexes, and documented full-packet segment
  correctness requirements.

## v0.1.0

- Split the shared Source 2 parser into a standalone, game-neutral crate.
- Added PBDEMS2 headers, command framing, packet framing, Snappy decoding, I/O,
  serializers, fields, entities, string tables, and coordinates.
- Kept generated protobufs and Prost out of the crate. Games use
  `DecodeProfile` and `DemoAdapter` instead.
- Added playback setup, tick callbacks, fallible callbacks, filtering,
  full-packet seeking, segmented parsing, and structured errors.
- Added decode limits and validated public constructors for untrusted input.
- Added optional Serde support and zero-copy memory-mapped input.
- Added the `pbdems2` inspector CLI with JSON output and native release builds.
- Added Criterion benchmarks, Proptest coverage, and cargo-llvm-cov with a 75%
  line floor.
- Added Rustfmt, Clippy, rustdoc, cargo-nextest, cargo-deny, MSRV, package, and
  semver checks in CI.
- Added manual crates.io publishing and GitHub releases for Linux, macOS, and
  Windows CLI archives.
- Reduced entity-create allocations by sharing class names with `Arc<str>`.
- Documented the public API and examples for the main entry points.
