//! vesper-beacon-arrow depends on the `vesper-beacon` package, which is the
//! Vesper port in every build.
use vesper_beacon::FastLogHistogram;

#[test]
fn arrow_links_the_vesper_beacon_build() {
    assert_eq!(vesper_beacon::IMPLEMENTATION, "vesper");
    assert_eq!(FastLogHistogram::bucket_index(15), 15);
    assert_eq!(FastLogHistogram::bucket_index(16), 16);
    assert_eq!(FastLogHistogram::bucket_index(u64::MAX), 495);
}
