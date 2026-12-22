import KernelReceiptMain

/- Soundness of the command entry of the receipt checker. Native
   `vesper verify` runs the component as a command, which enters at `main` and
   `Vesper.Kernel.CLI.run`. An exit status of zero is the acceptance signal. -/
namespace Vesper.Kernel.CLI

private theorem bind_ok {α β : Type} {x : IO α} {f : α → IO β} {s s' b}
    (h : (x >>= f) s = .ok b s') : ∃ a t, x s = .ok a t ∧ f a t = .ok b s' := by
  change EST.bind x f s = _ at h
  unfold EST.bind at h
  split at h
  · exact ⟨_, _, by assumption, h⟩
  · cases h

/-- A program that reports and then returns a failure status never exits zero. -/
private theorem then_failure_ne_zero {α : Type} {x : IO α} {status : UInt32} {s s'}
    (nonzero : status ≠ 0) (h : (x >>= fun _ => pure status) s = .ok 0 s') : False := by
  obtain ⟨_, _, _, h⟩ := bind_ok h
  cases h
  exact nonzero rfl

private theorem failure_ne_zero {status : UInt32} {s s'} (nonzero : status ≠ 0)
    (h : (pure status : IO UInt32) s = .ok 0 s') : False := by
  cases h
  exact nonzero rfl

/-- Exit status zero means `run` read both files, parsed the manifest it read,
    accepted the records it read, and in echo mode wrote those same bytes. -/
theorem run_sound {manifest receipt : System.FilePath} {allowed : List (Array UInt8)}
    {echoSizes : Option (Nat × Nat)} {s s'}
    (h : run manifest receipt allowed echoSizes s = .ok 0 s') :
    ∃ expected records text m t₁ t₂ t₃,
      IO.FS.readBinFile manifest t₁ = .ok expected t₂ ∧
      IO.FS.readBinFile receipt t₂ = .ok records t₃ ∧
      String.fromUTF8? expected = some text ∧ parseManifest text = .ok m ∧
      verify m allowed records = true ∧
      (∀ sizes, echoSizes = some sizes →
        (expected.size, records.size) = sizes ∧
        ∃ out u₁ u₂ u₃, (IO.getStdout : IO IO.FS.Stream) t₃ = .ok out u₁ ∧
          out.write expected u₁ = .ok () u₂ ∧ out.write records u₂ = .ok () u₃ ∧
          out.flush u₃ = .ok () s') := by
  unfold run at h
  obtain ⟨_, _, _, h⟩ := bind_ok h
  obtain ⟨_, _, _, h⟩ := bind_ok h
  split at h
  · exact (then_failure_ne_zero (by decide) h).elim
  obtain ⟨expected, t₂, readManifest, h⟩ := bind_ok h
  obtain ⟨records, t₃, readReceipt, h⟩ := bind_ok h
  split at h
  · exact (failure_ne_zero (by decide) h).elim
  cases decoded : String.fromUTF8? expected with
  | none =>
    rw [decoded] at h
    exact (failure_ne_zero (by decide) h).elim
  | some text =>
    rw [decoded] at h
    dsimp only at h
    cases parsed : parseManifest text with
    | error message =>
      rw [parsed] at h
      exact (then_failure_ne_zero (by decide) h).elim
    | ok m =>
      rw [parsed] at h
      dsimp only at h
      split at h
      case isFalse => exact (then_failure_ne_zero (by decide) h).elim
      rename_i accepted
      refine ⟨expected, records, text, m, _, t₂, t₃, readManifest, readReceipt, decoded, parsed,
        accepted, ?_⟩
      rintro sizes rfl
      dsimp only at h
      split at h
      case isFalse => exact (failure_ne_zero (by decide) h).elim
      rename_i sameSizes
      obtain ⟨out, u₁, stdout, h⟩ := bind_ok h
      obtain ⟨_, u₂, wroteExpected, h⟩ := bind_ok h
      obtain ⟨_, u₃, wroteRecords, h⟩ := bind_ok h
      obtain ⟨_, u₄, flushed, h⟩ := bind_ok h
      cases h
      exact ⟨by simpa using sameSizes, out, u₁, u₂, u₃, stdout, wroteExpected, wroteRecords,
        flushed⟩

/-- Every pin `readPins` returns is spelled out among the arguments. -/
theorem readPins_sound : ∀ {args : List String} {allowed}, readPins args = .ok allowed →
    ∀ digest ∈ allowed, ∃ arg ∈ args, ∃ key, readKey arg = .ok key ∧ digest = key.data := by
  intro args
  induction args using readPins.induct with
  | case1 =>
    intro allowed h digest member
    cases h
    cases member
  | case2 first rest ih =>
    intro allowed h digest member
    simp only [readPins, bind, Except.bind] at h
    split at h
    · cases h
    rename_i key parsed
    split at h
    · cases h
    rename_i others tail
    cases h
    rcases List.mem_cons.mp member with rfl | member
    · exact ⟨first, by simp, key, parsed, rfl⟩
    · obtain ⟨arg, within, found⟩ := ih tail digest member
      exact ⟨arg, by simp [within], found⟩
  | case3 args notEmpty notPin =>
    intro allowed h
    rw [readPins.eq_3 args notEmpty notPin] at h
    cases h

end Vesper.Kernel.CLI

open Vesper.Kernel.CLI

/-- The command entry accepts only valid obligations. When `main` exits zero,
    its arguments have one of the two usage forms, every obligation in the
    manifest read from the named file is valid, every source axiom that manifest
    declares is pinned by one of the trailing arguments, and `run` exits zero on
    the named files, so `run_sound` applies to them. -/
theorem main_sound {argv : List String} {s s'} (h : main argv s = .ok 0 s') :
    ∃ (manifest receipt : String) (pinArgs : List String) (allowed : List (Array UInt8))
        (echoSizes : Option (Nat × Nat)) (expected : ByteArray) (text : String) (m : Manifest)
        (t₁ t₂ : _),
      (echoSizes = none ∧ argv = manifest :: receipt :: pinArgs ∨
        ∃ a b manifestBytes receiptBytes,
          a.toNat? = some manifestBytes ∧ b.toNat? = some receiptBytes ∧
          echoSizes = some (manifestBytes, receiptBytes) ∧
          argv = "--echo-accepted" :: a :: b :: manifest :: receipt :: pinArgs) ∧
      readPins pinArgs = .ok allowed ∧
      run manifest receipt allowed echoSizes s = .ok 0 s' ∧
      IO.FS.readBinFile manifest t₁ = .ok expected t₂ ∧
      String.fromUTF8? expected = some text ∧ parseManifest text = .ok m ∧
      (∀ digest ∈ m.sourceAxioms,
        ∃ arg ∈ pinArgs, ∃ key, readKey arg = .ok key ∧ digest = key.data) ∧
      (∀ q ∈ m.obligations, q.claim.Valid) := by
  have entered : ∃ (manifest receipt : String) (pinArgs : List String) (allowed : _)
      (echoSizes : Option (Nat × Nat)),
      (echoSizes = none ∧ argv = manifest :: receipt :: pinArgs ∨
        ∃ a b manifestBytes receiptBytes,
          a.toNat? = some manifestBytes ∧ b.toNat? = some receiptBytes ∧
          echoSizes = some (manifestBytes, receiptBytes) ∧
          argv = "--echo-accepted" :: a :: b :: manifest :: receipt :: pinArgs) ∧
      readPins pinArgs = .ok allowed ∧ run manifest receipt allowed echoSizes s = .ok 0 s' := by
    -- `split` needs the argument match apart from the world state.
    generalize selected : main argv = program at h
    unfold main at selected
    split at selected <;> subst program
    · rename_i manifestSize receiptSize manifest receipt pinArgs
      cases first : manifestSize.toNat? with
      | none =>
        rw [first] at h
        exact (failure_ne_zero (by decide) h).elim
      | some manifestBytes =>
        cases second : receiptSize.toNat? with
        | none =>
          rw [first, second] at h
          exact (failure_ne_zero (by decide) h).elim
        | some receiptBytes =>
          rw [first, second] at h
          dsimp only at h
          cases pins : readPins pinArgs with
          | error message =>
            rw [pins] at h
            exact (failure_ne_zero (by decide) h).elim
          | ok allowed =>
            rw [pins] at h
            exact ⟨_, _, _, allowed, _,
              .inr ⟨_, _, _, _, first, second, rfl, rfl⟩, pins, h⟩
    · rename_i manifest receipt pinArgs _
      cases pins : readPins pinArgs with
      | error message =>
        rw [pins] at h
        exact (then_failure_ne_zero (by decide) h).elim
      | ok allowed =>
        rw [pins] at h
        exact ⟨_, _, _, allowed, _, .inl ⟨rfl, rfl⟩, pins, h⟩
    · exact (then_failure_ne_zero (by decide) h).elim
  obtain ⟨manifest, receipt, pinArgs, allowed, echoSizes, usage, pins, ran⟩ := entered
  obtain ⟨expected, records, text, m, t₁, t₂, _, readManifest, _, decoded, parsed, accepted, _⟩ :=
    run_sound ran
  have sound := verify_sound accepted
  exact ⟨manifest, receipt, pinArgs, allowed, echoSizes, expected, text, m, t₁, t₂, usage, pins,
    ran, readManifest, decoded, parsed,
    fun digest declared => readPins_sound pins digest (sound.1 digest declared), sound.2⟩
