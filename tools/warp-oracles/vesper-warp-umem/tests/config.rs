//! `UmemConfig` validation: the geometry the rings and the UMEM accept.

use vesper_warp_umem::{UmemConfig, UmemError};

#[test]
fn config_validation_rejects_bad_geometry() {
    assert!(UmemConfig::default().validate().is_ok());
    let base = UmemConfig::with_frames(64);
    let cases = [
        UmemConfig {
            frame_count: 0,
            ..base
        },
        UmemConfig {
            frame_size: 3000,
            ..base
        },
        UmemConfig {
            frame_size: 1024,
            ..base
        },
        UmemConfig {
            frame_size: 65536,
            ..base
        },
        UmemConfig {
            headroom: 4096 - 63,
            ..base
        },
        UmemConfig {
            fill_size: 32,
            ..base
        },
        UmemConfig {
            rx_size: 100,
            ..base
        },
        UmemConfig { tx_size: 0, ..base },
    ];
    for bad in cases {
        assert!(
            matches!(bad.validate(), Err(UmemError::InvalidConfig(_))),
            "{bad:?}"
        );
    }
    assert!(
        UmemConfig {
            headroom: 4096 - 64,
            ..base
        }
        .validate()
        .is_ok()
    );
    assert_eq!(base.chunk_base(3), 3 * 4096);
}
