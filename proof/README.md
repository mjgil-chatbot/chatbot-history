# Transcript replay verification

`TranscriptReplay.dfy` verifies that replay preserves the message count and
advances the version once per event. Splitting an ordered stream into batches
produces the same view as replaying it in one batch. The model uses
representable counts and versions and treats payloads as opaque values.

Run `dafny verify proof/TranscriptReplay.dfy` with Dafny 4.11.0 and
`cargo test --release --locked -p ai-history-store`. The view contract test compares
the actual serialized transcript at every split of a mixed event stream.
