# QPACK offline-interop fixtures

* `qifs/`: a subset of the QPACK offline-interop corpus,
  <https://github.com/qpackers/qifs>, fetched 2026-11-13 from the `master`
  branch. It holds `qifs/netbsd.qif` and every
  `encoded/qpack-05/<encoder>/netbsd.out.<capacity>.<blocked>.<ack>` file the
  corpus publishes for six encoders (f5, ls-qpack, nghttp3, proxygen,
  qthingey, quinn): 70 files, listed in `corpus.golden`. SHA-256 of
  `qifs/netbsd.qif`:
  `5a09b7cd4b0ce902a8b4e141ea9e0e4a1e0f9891ebef72e8dcd9505198916ec3`.
* `qpack-golden/`: the bytes the `@vesper/prism-h3` encoder writes for the
  `netbsd` field lists, per table capacity, blocked-stream limit and
  acknowledgment interval, in the corpus's layout (stream ID as a big-endian
  u64, length as a big-endian u32, bytes; stream 0 is the encoder stream).
