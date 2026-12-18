use vesper_port_abi::{Abi, OptionMirror, Words, mirror_words};
use wide::{Wide, identity, optional, repr};

fn main() {
    const WORD_BITS: u32 = u64::BITS;
    for a in [i128::MIN, -1, 0, 1, i128::MAX] {
        for b in [0, 255] {
            for c in [0, 1, 1 << WORD_BITS, u128::MAX] {
                let original = Wide { a, b, c };
                let arg = repr::Wide::from_value(&original);
                let result = identity(&arg);
                let raw = [
                    a as u64,
                    (a >> WORD_BITS) as u64,
                    b.into(),
                    c as u64,
                    (c >> WORD_BITS) as u64,
                ];
                assert_eq!(mirror_words(&arg), &raw);
                assert_eq!(mirror_words(&result), &raw);
                assert_eq!(result.to_value(), original);
            }
        }
        let present = OptionMirror::some(Words::<i128, { i128::WORDS }>::new(a));
        assert_eq!(optional(&present).get().unwrap().get(), a);
    }
    assert!(optional(&OptionMirror::none()).get().is_none());
    assert_eq!(wide::live_allocations(), 0);
}
