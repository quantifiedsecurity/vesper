-- Integer and stack fragment of textual CLIF emitted by the allocator.
-- Values, blocks, and slots inhabit separate index spaces.
namespace Vesper.ArenaClif

inductive Binary where
  | add | sub | rem | eq | ule

inductive Op where
  | copy (dst src : Nat)
  | lit (dst : Nat) (value : UInt64)
  | binary (op : Binary) (dst x y : Nat)
  | equal (dst x : Nat) (imm : UInt64)
  | select (dst test yes no : Nat)
  | addr (dst slot : Nat)
  | load (dst ptr offset : Nat)
  | store (src ptr offset : Nat)

inductive Exit where
  | jump (dest : Nat) (args : List Nat)
  | branch (test yes no : Nat)
  | trap
  | ret (src : Nat)

structure Block where
  params : List Nat
  body : List Op
  finish : Exit

structure Code where
  sizes : List Nat
  blocks : List (Nat × Block)

end Vesper.ArenaClif
