import KernelDatatypeReceipt

namespace Vesper.Kernel.Datatype.Examples

-- Production's four-unit obligations share the arena x, y, C(x), C(y), Z.
private def query (positive : Nat) : Query :=
  ⟨(List.range 4).map (fun i => [2*(i+1) + (if positive == i then 0 else 1)]),
   #[⟨0,0,false,[]⟩, ⟨1,0,false,[]⟩, ⟨2,0,true,[0]⟩, ⟨2,0,true,[1]⟩, ⟨3,0,true,[]⟩],
   #[⟨2,3⟩, ⟨0,1⟩, ⟨2,4⟩, ⟨0,2⟩]⟩

private def word (x : Nat) : List UInt8 :=
  (List.range 8).map (fun i => (x / 256^i).toUInt8)

-- Four unit clauses and their derived blocking clause resolve to empty.
private def payload (selected : Nat) (stepsAndClash : List Nat) : ByteArray :=
  let bits := (List.range 4).map fun i => if i == selected then (1 : UInt8) else 0
  ByteArray.mk (word 1 ++ bits ++ stepsAndClash.flatMap word ++ [97,12,0,2,4,6,8,10,0]).toArray

private def projection := [1,1,2,3,0,1,1]
private def congruence := [1,0,2,3,1,0]
private def disjoint := [0,0,2,4]
private def cyclic := [0,2,1,2,0]

#guard check (query 0) (payload 0 projection)
#guard check (query 1) (payload 1 congruence)
#guard check (query 2) (payload 2 disjoint)
#guard check (query 3) (payload 3 cyclic)

-- A projection past the final field, matching heads, a wrong cycle edge,
-- an unreachable equality, a changed obligation and trailing bytes all reject.
#guard !check (query 0) (payload 0 [1,1,2,3,1,1,1])
#guard !check (query 2) (payload 2 [0,0,2,3])
#guard !check (query 3) (payload 3 [0,2,1,3,0])
#guard !check (query 0) (payload 0 congruence)
#guard !check (query 1) (payload 0 projection)
#guard !check (query 3) ((payload 3 cyclic).push 0)

private def modelQuery : Query :=
  ⟨[[2]], #[⟨4,0,false,[]⟩,⟨5,0,false,[]⟩,⟨2,1,true,[0]⟩,⟨2,1,true,[1]⟩], #[⟨2,3⟩]⟩
private def declarations : List Signature := [⟨0,0,[]⟩,⟨1,0,[]⟩,⟨2,1,[0]⟩]
private def modelBytes (ws : List Nat) := ByteArray.mk (ws.flatMap word).toArray
private def inhabitant := modelBytes [2,0,0,2,1,0,0,0,1,1]

#guard checkWitness modelQuery declarations inhabitant
#guard !checkWitness {modelQuery with clauses := [[3]]} declarations inhabitant
#guard !checkWitness modelQuery [⟨0,0,[]⟩,⟨2,1,[1]⟩] inhabitant
#guard !checkWitness modelQuery declarations (modelBytes [2,0,0,2,1,1,0,0,1,1])
#guard !checkWitness modelQuery declarations (modelBytes [3,0,0,0,0,2,1,0,0,0,2,2])
#guard !checkWitness modelQuery declarations (modelBytes [2,0,0,2,1,0,1,1,0,0])
#guard !checkWitness modelQuery declarations (inhabitant.push 0)

-- The two Pair nodes have identical heads and shared children. Their
-- distinct leaves must make the enclosing constructor values unequal.
private def sharedNodes : Array NodeInput :=
  #[⟨10,0,false,[]⟩, ⟨11,0,false,[]⟩, ⟨2,1,true,[0,0]⟩, ⟨2,1,true,[1,1]⟩,
    ⟨3,2,true,[2]⟩, ⟨3,2,true,[3]⟩]
private def sharedQuery : Query := ⟨[[3],[5]], sharedNodes, #[⟨2,3⟩,⟨4,5⟩]⟩
private def sharedDeclarations : List Signature :=
  [⟨0,0,[]⟩, ⟨1,0,[]⟩, ⟨2,1,[0,0]⟩, ⟨3,2,[1]⟩]
private def sharedTable := [6, 0,0, 1,0, 2,2,0,0, 2,2,1,1, 3,1,2, 3,1,3]
private def sharedWitness := modelBytes (sharedTable ++ [0,1,2,3,4,5])

#guard checkWitness sharedQuery sharedDeclarations sharedWitness
#guard !checkWitness {sharedQuery with clauses := [[3],[4]]} sharedDeclarations sharedWitness
#guard !checkWitness {sharedQuery with nodes := sharedNodes.set! 1 ⟨10,0,false,[]⟩}
  sharedDeclarations sharedWitness
#guard !checkWitness sharedQuery sharedDeclarations (modelBytes (sharedTable ++ [0,1,2,3,4,4]))
#guard !checkWitness sharedQuery sharedDeclarations
  (modelBytes [6, 0,0, 1,0, 2,2,0,0, 2,2,0,0, 3,1,2, 3,1,3, 0,0,2,3,4,5])


end Vesper.Kernel.Datatype.Examples
