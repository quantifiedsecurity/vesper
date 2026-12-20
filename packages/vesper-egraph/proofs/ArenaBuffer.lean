namespace Resumption.Vesper.Session
open Transfer ResumeEquations

abbrev ByteLoop := UInt64 → SessionBuilder → Value → UInt64 → Value → Sink
abbrev WordLoop := UInt64 → UInt64 → SessionBuilder → Value → UInt64 → Value → Sink

def byteAt (seed : ByteLoop) (s : ParkSeeds) : Nat → ByteLoop
  | 0 => seed
  | k+1 => openCopyBytes7 (parkOps s k).read (parkOps s k).save (byteAt seed s k)

def wordAt (tail : ByteLoop) (seed : WordLoop) (s : ParkSeeds) : Nat → WordLoop
  | 0 => seed
  | k+1 => openCopyBytes1 (parkOps s k).read (parkOps s k).save
      (byteAt tail s k) (wordAt tail seed s k)

-- Each generated loop iteration traverses the guard, branch and body.
abbrev copyInner : Nat := 2
abbrev copyDepth := copyInner + 1
abbrev copyEntryDepth : Nat := 2
abbrev pairCost := 1 + storeOperands
abbrev copyWidth : Nat := 8
abbrev strideBytes : UInt64 := UInt64.ofNat copyWidth

theorem byte_copy (s : ParkSeeds) (seed : ByteLoop) (body : Body)
    (ctx src dst : Value) (len : UInt64) (n : Nat) (b : SessionBuilder) (off : UInt64)
    (h : Headroom b.raw ctx.id (n + pairCost * (len.toNat - off.toNat)))
    (x : InRange src.id b.raw.f.vals.size) (y : InRange dst.id b.raw.f.vals.size) :
    ∃ out : Sink, Staged b out.2 ctx n ∧
      Stable (fun k => byteAt seed s k off b dst len src)
        (fun k => «$block_Body::copy_buf_bytes_7$fuel» k off b dst len body src) out := by
  generalize he : len.toNat - off.toNat = left at h
  induction left generalizing b off with
  | zero =>
    have stop : off ≥ len := by
      simp only [ge_iff_le,UInt64.le_iff_toNat_le]
      omega
    refine ⟨((),b),⟨⟨by simpa using h,rfl,rfl⟩,fun t => t⟩,copyDepth,?_⟩
    intro k hk
    obtain ⟨k,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [byteAt,openCopyBytes7,«$block_Body::copy_buf_bytes_7$fuel»,stop,decide_true,
      ite_true,«$block_Body::copy_buf_bytes_9$fuel»,«$block_Body::copy_buf_bytes_8$fuel»]
    exact ⟨rfl,rfl⟩
  | succ m ih =>
    have more : ¬off ≥ len := by
      simp only [ge_iff_le,UInt64.le_iff_toNat_le]
      omega
    let atOff := Int32.ofInt (Int.ofNat off.toNat)
    rw [Nat.mul_succ,← Nat.add_assoc] at h
    obtain ⟨r,a,live,p,hp⟩ := stage_read s b ctx src ty_i8 atOff (n+pairCost*m+storeOperands) h x
    obtain ⟨w,c,q,hq⟩ := stage_write s r.2 ctx dst r.1 atOff (n+pairCost*m) a.room (a.keeps y) live
    have keep := a.chain c
    have next : len.toNat - (off+1).toNat = m := by
      have bound := len.toNat_lt
      rw [UInt64.toNat_add]; simp; omega
    obtain ⟨out,t,u,hu⟩ := ih w.2 (off+1) (keep.keeps x) (keep.keeps y) next c.room
    refine ⟨out,keep.chain t,p+q+u+copyDepth,?_⟩
    intro k hk
    obtain ⟨j,rfl⟩ := Nat.exists_eq_add_of_le' (show copyDepth ≤ k by omega)
    unfold copyDepth
    rw [← Nat.add_assoc]
    simp only [byteAt.eq_2 seed s (j+copyInner),openCopyBytes7,«$block_Body::copy_buf_bytes_7$fuel»,more,decide_false,
      Bool.false_eq_true,ite_false,«$block_Body::copy_buf_bytes_10$fuel»,«$block_Body::copy_buf_bytes_11$fuel»]
    have read := (hp (j+copyInner) (by omega)).1
    have write := (hq (j+copyInner) (by omega)).1
    have load := (hp j (by omega)).2
    have save := (hq j (by omega)).2
    simp only [atOff,plainFlags] at read write load save
    have loadedFrame := load_frame load
    have storedFrame := raw_chain loadedFrame (ins_store_frame _ _ _ _ _ _ _ save)
    simp only [read,loadedFrame,write,storedFrame,load,save,Option.bind_eq_bind,Option.bind_some]
    exact ⟨(hu (j+copyInner) (by omega)).1,(hu j (by omega)).2⟩

def copyPairs (remaining : Nat) := remaining % copyWidth + remaining / copyWidth

theorem word_copy (s : ParkSeeds) (tail : ByteLoop) (seed : WordLoop) (body : Body)
    (ctx src dst : Value) (len : UInt64) (n : Nat) (b : SessionBuilder) (off : UInt64)
    (safe : len.toNat + copyWidth < UInt64.size) (start : off.toNat ≤ len.toNat)
    (h : Headroom b.raw ctx.id (n + pairCost * copyPairs (len.toNat - off.toNat)))
    (x : InRange src.id b.raw.f.vals.size) (y : InRange dst.id b.raw.f.vals.size) :
    ∃ out : Sink, Staged b out.2 ctx n ∧
      Stable (fun k => wordAt tail seed s k off strideBytes b dst len src)
        (fun k => «$block_Body::copy_buf_bytes_1$fuel» k off strideBytes b dst len body src) out := by
  unfold UInt64.size at safe
  have add (i : UInt64) (hi : i.toNat ≤ len.toNat) :
      (i + strideBytes).toNat = i.toNat + copyWidth := by
    rw [UInt64.toNat_add,show strideBytes.toNat = copyWidth by rfl,Nat.mod_eq_of_lt (by omega)]
  generalize he : copyPairs (len.toNat - off.toNat) = left at h
  induction left using Nat.strongRecOn generalizing b off with
  | ind left ih =>
    have step := add off start
    unfold copyPairs copyWidth at he
    unfold copyWidth at step
    by_cases stop : off + strideBytes > len
    · have small := UInt64.lt_iff_toNat_lt.mp stop
      have size : left = len.toNat - off.toNat := by omega
      rw [size] at h
      obtain ⟨out,t,u,hu⟩ := byte_copy s tail body ctx src dst len n b off h x y
      refine ⟨out,t,u+copyDepth,?_⟩
      intro k hk
      obtain ⟨j,rfl⟩ := Nat.exists_eq_add_of_le' (show copyDepth ≤ k by omega)
      unfold copyDepth
      rw [← Nat.add_assoc]
      simp only [wordAt.eq_2 tail seed s (j+copyInner),openCopyBytes1,«$block_Body::copy_buf_bytes_1$fuel»,
        stop,decide_true,ite_true,«$block_Body::copy_buf_bytes_3$fuel»,«$block_Body::copy_buf_bytes_2$fuel»]
      exact ⟨(hu (j+copyInner) (by omega)).1,(hu j (by omega)).2⟩
    have more : (off+strideBytes).toNat ≤ len.toNat := Nat.le_of_not_gt (fun lt => stop (UInt64.lt_iff_toNat_lt.mpr lt))
    let m := copyPairs (len.toNat - (off+strideBytes).toNat)
    have size : left = m+1 := by unfold m copyPairs copyWidth; omega
    rw [size] at h
    let atOff := Int32.ofInt (Int.ofNat off.toNat)
    rw [Nat.mul_succ,← Nat.add_assoc] at h
    obtain ⟨r,a,live,p,hp⟩ := stage_read s b ctx src ty_i64 atOff (n+pairCost*m+storeOperands) h x
    obtain ⟨w,c,q,hq⟩ := stage_write s r.2 ctx dst r.1 atOff (n+pairCost*m) a.room (a.keeps y) live
    have keep := a.chain c
    obtain ⟨out,t,u,hu⟩ := ih m (by omega) w.2 (off+strideBytes) more
      (keep.keeps x) (keep.keeps y) rfl c.room
    refine ⟨out,keep.chain t,p+q+u+copyDepth,?_⟩
    intro k hk
    obtain ⟨j,rfl⟩ := Nat.exists_eq_add_of_le' (show copyDepth ≤ k by omega)
    unfold copyDepth
    rw [← Nat.add_assoc]
    simp only [wordAt.eq_2 tail seed s (j+copyInner),openCopyBytes1,«$block_Body::copy_buf_bytes_1$fuel»,stop,decide_false,
      Bool.false_eq_true,ite_false,«$block_Body::copy_buf_bytes_4$fuel»,«$block_Body::copy_buf_bytes_5$fuel»]
    have read := (hp (j+copyInner) (by omega)).1
    have write := (hq (j+copyInner) (by omega)).1
    have load := (hp j (by omega)).2
    have save := (hq j (by omega)).2
    simp only [atOff,plainFlags] at read write load save
    have loadedFrame := load_frame load
    have storedFrame := raw_chain loadedFrame (ins_store_frame _ _ _ _ _ _ _ save)
    simp only [read,loadedFrame,write,storedFrame,load,save,Option.bind_eq_bind,Option.bind_some]
    exact ⟨(hu (j+copyInner) (by omega)).1,(hu j (by omega)).2⟩

theorem copy_ready (s : ParkSeeds) (tail : ByteLoop) (seed : WordLoop) (body : Body)
    (ctx src dst : Value) (len : UInt64) (n : Nat) (b : SessionBuilder)
    (h : Headroom b.raw ctx.id (n + pairCost * copyPairs len.toNat))
    (x : InRange src.id b.raw.f.vals.size) (y : InRange dst.id b.raw.f.vals.size) :
    ∃ out : Sink, Staged b out.2 ctx n ∧
      Stable (fun k => openCopyBytes (wordAt tail seed s k) body b src dst len)
        (fun k => «Body::copy_buf_bytes$fuel» k body b src dst len) out := by
  have safe : len.toNat + copyWidth < UInt64.size := by
    have space := h.capacity.args
    unfold pairCost storeOperands copyPairs copyWidth at space
    unfold copyWidth UInt64.size
    omega
  obtain ⟨out,t,u,hu⟩ := word_copy s tail seed body ctx src dst len n b 0 safe (Nat.zero_le _) h x y
  refine ⟨out,t,u+copyEntryDepth,?_⟩
  intro k hk
  obtain ⟨j,rfl⟩ := Nat.exists_eq_add_of_le' (show copyEntryDepth ≤ k by omega)
  simp only [«Body::copy_buf_bytes$fuel»,«$block_Body::copy_buf_bytes_0$fuel»]
  exact ⟨(hu (j+copyEntryDepth) (by omega)).1,(hu j (by omega)).2⟩

end Resumption.Vesper.Session
