//! Concrete ADT modal-kind calculation (manuscript §3.2, `[K-Adt]`).
//!
//! Callers supply already-resolved field kinds for one instantiation. This
//! module does not resolve types or enforce the result in the source checker.

use crate::mode_vec::{ModeVec, Order};

/// A field's intrinsic kind and its optional explicit modality floor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldKind {
    pub intrinsic: ModeVec,
    /// An omitted override inherits the intrinsic kind. The field name is retained for API compatibility.
    pub cap: Option<ModeVec>,
}

/// Why a field fails `[K-Adt]` well-formedness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InvalidFieldKind {
    /// `E0105`: an explicit field floor cannot be satisfied by the field's intrinsic kind (`intrinsic </= cap`).
    WeakenedCap {
        /// Zero-based index in the supplied field slice.
        field_index: usize,
        intrinsic: ModeVec,
        cap: ModeVec,
    },
    /// `[K-Adt]` requires `o(m_i) = unordered`; aggregate fields cannot hold `Order::Lifo`.
    OrderedField {
        /// Zero-based index in the supplied field slice.
        field_index: usize,
        effective: ModeVec,
    },
}

/// Compute the kind of an instantiated ADT, rejecting the first invalid field.
///
/// This implements `declared ∨ ⋁ effective`, where an explicit annotation is
/// the effective floor and omission inherits the intrinsic kind. Explicit
/// annotations must satisfy `intrinsic ≤ cap`, and every field's effective
/// modality must satisfy `effective.order() == Order::Unordered`.
pub fn adt_kind(declared: ModeVec, fields: &[FieldKind]) -> Result<ModeVec, InvalidFieldKind> {
    let mut result = declared;
    for (field_index, field) in fields.iter().enumerate() {
        let cap = field.cap.unwrap_or(field.intrinsic);
        if !field.intrinsic.leq(cap) {
            return Err(InvalidFieldKind::WeakenedCap {
                field_index,
                intrinsic: field.intrinsic,
                cap,
            });
        }
        if cap.order() == Order::Lifo {
            return Err(InvalidFieldKind::OrderedField {
                field_index,
                effective: cap,
            });
        }
        result = result.join(cap);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode_vec::{Contention, Order, Portability, Usage};

    #[test]
    fn empty_and_polymorphic_fields_respect_declaration_floor() {
        assert_eq!(
            adt_kind(ModeVec::NOMINAL_DEFAULT, &[]),
            Ok(ModeVec::NOMINAL_DEFAULT)
        );
        // A copy-declared Option[T] crosses to its instantiated T's kind for
        // unordered T, and rejects Order::Lifo fields per [K-Adt].
        for bits in u8::MIN..=u8::MAX {
            if let Some(kind) = ModeVec::from_bits(bits) {
                let expected = if kind.order() == Order::Lifo {
                    Err(InvalidFieldKind::OrderedField {
                        field_index: 0,
                        effective: kind,
                    })
                } else {
                    Ok(kind)
                };
                assert_eq!(
                    adt_kind(
                        ModeVec::BOTTOM,
                        &[FieldKind {
                            intrinsic: kind,
                            cap: None
                        }]
                    ),
                    expected
                );
            }
        }
    }

    #[test]
    fn explicit_linear_scalar_field_cannot_be_copied() {
        let linear = ModeVec::new(
            Usage::Linear,
            Portability::Portable,
            Contention::Uncontended,
            Order::Unordered,
        );
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[FieldKind {
                    intrinsic: ModeVec::BOTTOM,
                    cap: Some(linear),
                }]
            ),
            Ok(linear)
        );
    }

    #[test]
    fn field_caps_are_validated_componentwise_before_join() {
        let pinned = ModeVec::new(
            Usage::Copy,
            Portability::Pinned,
            Contention::Uncontended,
            Order::Unordered,
        );
        let linear = ModeVec::new(
            Usage::Linear,
            Portability::Portable,
            Contention::Uncontended,
            Order::Unordered,
        );
        let strictest_unordered = ModeVec::new(
            Usage::Linear,
            Portability::Pinned,
            Contention::Contended,
            Order::Unordered,
        );
        let fields = [
            FieldKind {
                intrinsic: pinned,
                cap: None,
            },
            FieldKind {
                intrinsic: linear,
                cap: Some(ModeVec::NOMINAL_DEFAULT),
            },
        ];
        assert_eq!(
            adt_kind(ModeVec::BOTTOM, &fields),
            Err(InvalidFieldKind::WeakenedCap {
                field_index: 1,
                intrinsic: linear,
                cap: ModeVec::NOMINAL_DEFAULT
            })
        );
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[FieldKind {
                    intrinsic: pinned,
                    cap: Some(linear)
                }]
            ),
            Err(InvalidFieldKind::WeakenedCap {
                field_index: 0,
                intrinsic: pinned,
                cap: linear
            })
        );
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[
                    fields[0],
                    FieldKind {
                        intrinsic: linear,
                        cap: Some(ModeVec::TOP)
                    }
                ]
            ),
            Err(InvalidFieldKind::OrderedField {
                field_index: 1,
                effective: ModeVec::TOP
            })
        );
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[
                    fields[0],
                    FieldKind {
                        intrinsic: linear,
                        cap: Some(strictest_unordered)
                    }
                ]
            ),
            Ok(strictest_unordered)
        );
    }

    #[test]
    fn lifo_fields_are_rejected_whether_intrinsic_or_overridden() {
        let irq_guard = ModeVec::new(
            Usage::Linear,
            Portability::Pinned,
            Contention::Uncontended,
            Order::Lifo,
        );
        let lifo_override = ModeVec::new(
            Usage::Copy,
            Portability::Portable,
            Contention::Uncontended,
            Order::Lifo,
        );
        // Intrinsic LIFO field with omitted override is rejected as OrderedField.
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[FieldKind {
                    intrinsic: irq_guard,
                    cap: None,
                }]
            ),
            Err(InvalidFieldKind::OrderedField {
                field_index: 0,
                effective: irq_guard,
            })
        );
        // Attempting to weaken an intrinsic LIFO field to unordered hits WeakenedCap first.
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[FieldKind {
                    intrinsic: irq_guard,
                    cap: Some(ModeVec::BOTTOM),
                }]
            ),
            Err(InvalidFieldKind::WeakenedCap {
                field_index: 0,
                intrinsic: irq_guard,
                cap: ModeVec::BOTTOM,
            })
        );
        // Unordered scalar field given an explicit @@ lifo override is rejected as OrderedField.
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[FieldKind {
                    intrinsic: ModeVec::BOTTOM,
                    cap: Some(lifo_override),
                }]
            ),
            Err(InvalidFieldKind::OrderedField {
                field_index: 0,
                effective: lifo_override,
            })
        );
    }

    #[test]
    fn nominal_lifo_struct_allows_unordered_fields() {
        let declared = ModeVec::new(
            Usage::Linear,
            Portability::Pinned,
            Contention::Uncontended,
            Order::Lifo,
        );
        let linear = ModeVec::new(
            Usage::Linear,
            Portability::Portable,
            Contention::Uncontended,
            Order::Unordered,
        );
        assert_eq!(
            adt_kind(
                declared,
                &[FieldKind {
                    intrinsic: ModeVec::BOTTOM,
                    cap: None,
                }]
            ),
            Ok(declared)
        );
        assert_eq!(
            adt_kind(
                declared,
                &[FieldKind {
                    intrinsic: ModeVec::BOTTOM,
                    cap: Some(linear),
                }]
            ),
            Ok(declared)
        );
    }

    #[test]
    fn field_override_strengthening_succeeds_and_weakening_is_rejected() {
        let linear = ModeVec::new(
            Usage::Linear,
            Portability::Portable,
            Contention::Uncontended,
            Order::Unordered,
        );
        // Strengthening: u64 @@ linear succeeds.
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[FieldKind {
                    intrinsic: ModeVec::BOTTOM,
                    cap: Some(linear),
                }]
            ),
            Ok(linear)
        );
        // Weakening: Ticket @@ copy is rejected with WeakenedCap (E0105).
        assert_eq!(
            adt_kind(
                ModeVec::BOTTOM,
                &[FieldKind {
                    intrinsic: linear,
                    cap: Some(ModeVec::BOTTOM),
                }]
            ),
            Err(InvalidFieldKind::WeakenedCap {
                field_index: 0,
                intrinsic: linear,
                cap: ModeVec::BOTTOM,
            })
        );
    }
}
