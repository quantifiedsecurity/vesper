//! Decode an OTAP cell with the native Vesper candidate and compare its
//! preferred-width re-encoding with ciborium's independent serializer.
use beacon_values::{decode_cell, encode_cell};
use ciborium::value::Value;

const LIMIT: u64 = 1 << 20;
const OK: u64 = 0;
const BAD: u64 = 1;
const TOO_LARGE: u64 = 2;
const TEXT: u64 = 3;
const ARRAY: u64 = 4;
const MAP: u64 = 5;
const FLOAT: u64 = 7;
const BOOL: u64 = 8;
const NULL: u64 = 9;
const DOUBLE_HEADER: u8 = 0xfb;
const HALF_HEADER: u8 = 0xf9;

fn roundtrip(input: &[u8]) -> (Vec<u64>, Vec<u8>) {
    let expected: Value = ciborium::from_reader(input).unwrap();
    let mut preferred = Vec::new();
    ciborium::into_writer(&expected, &mut preferred).unwrap();
    let mut nodes = Vec::new();
    let mut strings = Vec::new();
    assert_eq!(
        decode_cell(input, LIMIT, &mut nodes, &mut strings),
        OK,
        "{input:x?}"
    );
    let mut wire = Vec::new();
    assert_eq!(encode_cell(&nodes, &strings, &mut wire), OK);
    assert_eq!(wire, preferred, "{input:x?}");
    (nodes, strings)
}

#[test]
fn indefinite_maps_arrays_text_and_bytes() {
    let (nodes, strings) = roundtrip(b"\xbf\x7f\x61a\x61b\xff\x9f\xf5\xf6\xff\xff");
    assert_eq!(nodes, [MAP, 1, TEXT, 2, ARRAY, 2, BOOL, 1, NULL, 0]);
    assert_eq!(strings, b"ab");
    roundtrip(b"\x5f\x42xy\x40\x41z\xff");
    roundtrip(b"\x82\x7f\x62\xc3\xa9\xff\x41\xff");
}

#[test]
fn every_half_precision_encoding_and_preferred_float_widths() {
    for bits in u16::MIN..=u16::MAX {
        let [hi, lo] = bits.to_be_bytes();
        roundtrip(&[HALF_HEADER, hi, lo]);
    }
    for number in [
        0.0,
        -0.0,
        5.960464477539063e-8,
        65504.0,
        100000.0,
        1.1,
        f64::MAX,
    ] {
        let mut input = vec![DOUBLE_HEADER];
        input.extend_from_slice(&number.to_be_bytes());
        assert_eq!(roundtrip(&input).0, [FLOAT, number.to_bits()]);
    }
}

#[test]
fn integer_length_boundaries() {
    for value in [
        0,
        23,
        24,
        255,
        256,
        65535,
        65536,
        i64::from(u32::MAX),
        i64::MAX,
    ] {
        for signed in [value, !value] {
            let mut input = Vec::new();
            ciborium::into_writer(&signed, &mut input).unwrap();
            roundtrip(&input);
        }
    }
}

#[test]
fn reject_bad_keys_overflow_invalid_text_and_budget_exhaustion() {
    let mut nodes = vec![1];
    let mut strings = vec![1];
    for input in [
        b"\xa1\x00\x00".as_slice(),
        b"\x1b\x80\x00\x00\x00\x00\x00\x00\x00",
        b"\x62\xc0\x80",
        b"\x7f\x61\xc3\x61\xa9\xff",
        b"\xf6\x00",
        b"\x9f\x01",
        b"\xc0\x61a",
    ] {
        assert_eq!(decode_cell(input, LIMIT, &mut nodes, &mut strings), BAD);
        assert!(nodes.is_empty() && strings.is_empty());
    }
    assert_eq!(decode_cell(&[0], 0, &mut nodes, &mut strings), TOO_LARGE);
    assert_eq!(
        encode_cell(&[MAP, 1, BOOL, 0, NULL, 0], &[], &mut strings),
        BAD
    );
    assert_eq!(encode_cell(&[TEXT, u64::MAX], &[], &mut strings), BAD);
    assert!(strings.is_empty());
}
