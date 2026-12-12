/-! Windows launcher models for Chapter 11.

The argument codec covers a canonical quoted command line. The program token
has its own quote rule, while ordinary arguments retain literal quotes by
escaping them. The parser covers the image of this encoder, including spaces,
tabs, quotes, and runs of backslashes in ordinary arguments.
-/
namespace Vesper.ScriptSafety

def quote : Char := '"'
def slash : Char := '\\'
def space : Char := ' '
def nul : Char := Char.ofNat 0

def ValidWinArg (arg : List Char) : Prop := nul ∉ arg

private def slashes (count : Nat) : List Char := List.replicate count slash

private noncomputable def quoteBody : List Char → Nat → List Char
  | [], pending => slashes (2 * pending) ++ [quote]
  | c :: rest, pending =>
      if c = slash then quoteBody rest (pending + 1)
      else if c = quote then slashes (2 * pending + 1) ++ quote :: quoteBody rest 0
      else slashes pending ++ c :: quoteBody rest 0

noncomputable def encodeWinArg (arg : List Char) : List Char := quote :: quoteBody arg 0

private noncomputable def parseQuoted : List Char → Nat → Option (List Char × List Char)
  | [], _ => none
  | c :: rest, pending =>
      if c = slash then parseQuoted rest (pending + 1)
      else if c = quote then
        if pending % 2 = 0 then some (slashes (pending / 2), rest)
        else (parseQuoted rest 0).map fun (arg, tail) => (slashes (pending / 2) ++ quote :: arg, tail)
      else if c = nul then none
      else (parseQuoted rest 0).map fun (arg, tail) => (slashes pending ++ c :: arg, tail)

private theorem parse_slashes (count pending : Nat) (tail : List Char) :
    parseQuoted (slashes count ++ tail) pending = parseQuoted tail (pending + count) := by
  induction count generalizing pending with
  | zero => rfl
  | succ count ih =>
      change parseQuoted (slash :: (slashes count ++ tail)) pending = _
      rw [parseQuoted, ite_eq_left rfl, ih]
      congr 1
      omega

private theorem slashes_succ (n : Nat) : slashes (n + 1) = slashes n ++ [slash] := by
  exact (List.replicate_append_replicate (n := n) (m := 1) (a := slash)).symm

private theorem quote_body_slashes (count pending : Nat) (rest : List Char) :
    quoteBody (slashes count ++ rest) pending = quoteBody rest (pending + count) := by
  induction count generalizing pending with
  | zero => rfl
  | succ count ih =>
    change quoteBody (slash :: (slashes count ++ rest)) pending = _
    rw [quoteBody, ite_eq_left rfl, ih]
    congr 1
    omega

private theorem parsed_quoted_reencodes (text : List Char) (pending : Nat)
    {arg tail : List Char} (parsed : parseQuoted text pending = some (arg, tail)) :
    slashes pending ++ text = quoteBody arg 0 ++ tail := by
  induction text generalizing pending arg tail with
  | nil => simp [parseQuoted] at parsed
  | cons c rest ih =>
    by_cases backslash : c = slash
    · subst c
      rw [parseQuoted, ite_eq_left rfl] at parsed
      simpa only [slashes_succ, List.append_assoc, List.singleton_append] using ih _ parsed
    · by_cases doubleQuote : c = quote
      · subst c
        rw [parseQuoted, ite_eq_right backslash, ite_eq_left rfl] at parsed
        by_cases even : pending % 2 = 0
        · rw [ite_eq_left even] at parsed
          cases parsed
          rw [show slashes (pending / 2) = slashes (pending / 2) ++ [] by simp,
            quote_body_slashes, Nat.zero_add, quoteBody]
          rw [show 2 * (pending / 2) = pending by omega]
          simp
        · rw [ite_eq_right even] at parsed
          cases rec : parseQuoted rest 0 with
          | none => simp [rec] at parsed
          | some result =>
            obtain ⟨decoded, suffix⟩ := result
            simp only [rec, Option.map_some, Option.some.injEq, Prod.mk.injEq] at parsed
            obtain ⟨rfl, rfl⟩ := parsed
            rw [quote_body_slashes, Nat.zero_add, quoteBody, ite_eq_right backslash, ite_eq_left rfl]
            rw [show 2 * (pending / 2) + 1 = pending by omega]
            simpa [slashes, List.append_assoc] using
              congrArg (fun chars => slashes pending ++ quote :: chars) (ih 0 rec)
      · rw [parseQuoted, ite_eq_right backslash, ite_eq_right doubleQuote] at parsed
        by_cases zero : c = nul
        · simp [zero] at parsed
        · rw [ite_eq_right zero] at parsed
          cases rec : parseQuoted rest 0 with
          | none => simp [rec] at parsed
          | some result =>
            obtain ⟨decoded, suffix⟩ := result
            simp only [rec, Option.map_some, Option.some.injEq, Prod.mk.injEq] at parsed
            obtain ⟨rfl, rfl⟩ := parsed
            rw [quote_body_slashes, Nat.zero_add, quoteBody, ite_eq_right backslash,
              ite_eq_right doubleQuote]
            simpa [slashes, List.append_assoc] using
              congrArg (fun chars => slashes pending ++ c :: chars) (ih 0 rec)

private theorem parse_quote_body (arg suffix : List Char) (pending : Nat) (valid : ValidWinArg arg) :
    parseQuoted (quoteBody arg pending ++ suffix) 0 = some (slashes pending ++ arg, suffix) := by
  induction arg generalizing pending with
  | nil =>
      simp only [quoteBody, List.append_assoc, List.singleton_append, parse_slashes, Nat.zero_add]
      rw [parseQuoted]
      have parity : 2 * pending % 2 = 0 := by omega
      have half : 2 * pending / 2 = pending := by omega
      simp [quote, slash, parity, half]
  | cons c rest ih =>
      have noNul : c ≠ nul := fun eq => valid (eq ▸ List.mem_cons_self)
      have tailValid : ValidWinArg rest := fun hc => valid (List.mem_cons_of_mem _ hc)
      by_cases backslash : c = slash
      · subst c
        rw [quoteBody, ite_eq_left rfl, ih (pending + 1) tailValid, slashes_succ]
        simp [List.append_assoc]
      · by_cases doubleQuote : c = quote
        · subst c
          simp only [quoteBody, backslash, ↓reduceIte, List.append_assoc, List.cons_append,
            parse_slashes, Nat.zero_add]
          rw [parseQuoted]
          have parity : (2 * pending + 1) % 2 ≠ 0 := by omega
          have half : (2 * pending + 1) / 2 = pending := by omega
          rw [ite_eq_right backslash, ite_eq_left rfl, ite_eq_right parity, half, ih 0 tailValid]
          rfl
        · simp only [quoteBody, backslash, doubleQuote, ↓reduceIte, List.append_assoc,
            List.cons_append, parse_slashes, Nat.zero_add]
          rw [parseQuoted, ite_eq_right backslash, ite_eq_right doubleQuote, ite_eq_right noNul,
            ih 0 tailValid]
          rfl

private noncomputable def encodeArgs (args : List (List Char)) : List Char :=
  args.flatMap fun arg => space :: encodeWinArg arg

private noncomputable def parseArgs : Nat → List Char → Option (List (List Char))
  | _, [] => some []
  | 0, _ :: _ => none
  | fuel + 1, s :: q :: rest =>
      if s = space ∧ q = quote then
        (parseQuoted rest 0).bind fun (arg, tail) => (parseArgs fuel tail).map (arg :: ·)
      else none
  | _ + 1, [_] => none

private theorem parsed_args_reencode (fuel : Nat) (text : List Char) {args : List (List Char)}
    (parsed : parseArgs fuel text = some args) : text = encodeArgs args := by
  induction fuel generalizing text args with
  | zero =>
    cases text <;> simp [parseArgs] at parsed
    subst args
    rfl
  | succ fuel ih =>
    cases text with
    | nil =>
      simp [parseArgs] at parsed
      subst args
      rfl
    | cons s text =>
      cases text with
      | nil => simp [parseArgs] at parsed
      | cons q rest =>
        rw [parseArgs] at parsed
        split at parsed
        next delimiters =>
          obtain ⟨rfl, rfl⟩ := delimiters
          cases first : parseQuoted rest 0 with
          | none => simp [first] at parsed
          | some result =>
            obtain ⟨arg, tail⟩ := result
            cases later : parseArgs fuel tail with
            | none => simp [first, later] at parsed
            | some remaining =>
              simp [first, later] at parsed
              subst args
              have readArg := parsed_quoted_reencodes rest 0 first
              change space :: quote :: rest = space :: quote :: (quoteBody arg 0 ++ encodeArgs remaining)
              rw [← ih tail later]
              simpa [slashes] using congrArg (space :: quote :: ·) readArg
        next => contradiction

private theorem parse_args (args : List (List Char)) (fuel : Nat)
    (enough : args.length ≤ fuel) (valid : ∀ a ∈ args, ValidWinArg a) :
    parseArgs fuel (encodeArgs args) = some args := by
  induction args generalizing fuel with
  | nil => cases fuel <;> rfl
  | cons arg rest ih =>
      cases fuel with
      | zero => simp at enough
      | succ fuel =>
          change parseArgs (fuel + 1) (space :: quote :: (quoteBody arg 0 ++ encodeArgs rest)) = _
          rw [parseArgs, ite_eq_left ⟨rfl, rfl⟩, parse_quote_body arg _ 0 (valid _ (by simp))]
          change (parseArgs fuel (encodeArgs rest)).map (arg :: ·) = _
          rw [ih fuel (by simpa using enough) (fun a ha => valid a (List.mem_cons_of_mem _ ha))]
          rfl

private theorem encodeArgs_length (args : List (List Char)) : args.length ≤ (encodeArgs args).length := by
  induction args with
  | nil => simp [encodeArgs]
  | cons a rest ih =>
      change rest.length + 1 ≤ (space :: quote :: (quoteBody a 0 ++ encodeArgs rest)).length
      simp
      omega

private noncomputable def parseProgram : List Char → Option (List Char × List Char)
  | [] => none
  | c :: rest =>
      if c = quote then some ([], rest)
      else if c = nul then none
      else (parseProgram rest).map fun (prog, tail) => (c :: prog, tail)

private theorem parsed_program_reencodes (text : List Char) {prog tail : List Char}
    (parsed : parseProgram text = some (prog, tail)) : text = prog ++ quote :: tail := by
  induction text generalizing prog tail with
  | nil => simp [parseProgram] at parsed
  | cons c rest ih =>
    rw [parseProgram] at parsed
    split at parsed
    next doubleQuote =>
      subst c
      cases parsed
      rfl
    next =>
      split at parsed
      next => contradiction
      next =>
        cases rec : parseProgram rest with
        | none => simp [rec] at parsed
        | some result =>
          obtain ⟨name, suffix⟩ := result
          simp only [rec, Option.map_some, Option.some.injEq, Prod.mk.injEq] at parsed
          obtain ⟨rfl, rfl⟩ := parsed
          exact congrArg (c :: ·) (ih rec)

private theorem parse_program (prog tail : List Char) (valid : ValidWinArg prog)
    (noQuote : quote ∉ prog) : parseProgram (prog ++ quote :: tail) = some (prog, tail) := by
  induction prog with
  | nil => rfl
  | cons c rest ih =>
      have hq : c ≠ quote := fun h => noQuote (h ▸ List.mem_cons_self)
      have hn : c ≠ nul := fun h => valid (h ▸ List.mem_cons_self)
      simp only [List.cons_append, parseProgram, hq, hn, ite_false]
      rw [ih (fun h => valid (List.mem_cons_of_mem _ h)) (fun h => noQuote (List.mem_cons_of_mem _ h))]
      rfl

noncomputable def encodeWinCmdline (prog : List Char) (args : List (List Char)) : List Char :=
  quote :: (prog ++ quote :: encodeArgs args)

noncomputable def parseWinCmdline : List Char → Option (List (List Char))
  | [] => none
  | c :: rest =>
      if c = quote then
        (parseProgram rest).bind fun (prog, tail) => (parseArgs tail.length tail).map (prog :: ·)
      else none

/-- Every line accepted by the canonical parser re-encodes to the same
character sequence. -/
theorem win_parse_quote_roundtrip (text : List Char) (argv : List (List Char))
    (parsed : parseWinCmdline text = some argv) :
    ∃ prog args, argv = prog :: args ∧ encodeWinCmdline prog args = text := by
  cases text with
  | nil => simp [parseWinCmdline] at parsed
  | cons c rest =>
    rw [parseWinCmdline] at parsed
    split at parsed
    next doubleQuote =>
      subst c
      cases program : parseProgram rest with
      | none => simp [program] at parsed
      | some result =>
        obtain ⟨prog, tail⟩ := result
        cases arguments : parseArgs tail.length tail with
        | none => simp [program, arguments] at parsed
        | some args =>
          simp [program, arguments] at parsed
          refine ⟨prog, args, parsed.symm, ?_⟩
          rw [encodeWinCmdline, ← parsed_args_reencode _ _ arguments, ← parsed_program_reencodes _ program]
    next => contradiction

theorem win_quote_parse_roundtrip (prog : List Char) (args : List (List Char))
    (validProg : ValidWinArg prog) (noProgramQuote : quote ∉ prog)
    (validArgs : ∀ a ∈ args, ValidWinArg a) :
    parseWinCmdline (encodeWinCmdline prog args) = some (prog :: args) := by
  simp only [encodeWinCmdline, parseWinCmdline, ↓reduceIte]
  rw [parse_program prog _ validProg noProgramQuote]
  change (parseArgs (encodeArgs args).length (encodeArgs args)).map (prog :: ·) = _
  rw [parse_args args _ (encodeArgs_length args) validArgs]
  rfl

theorem win_encoding_injective (prog other : List Char) (args otherArgs : List (List Char))
    (validProg : ValidWinArg prog) (noProgramQuote : quote ∉ prog)
    (validOther : ValidWinArg other) (noOtherQuote : quote ∉ other)
    (validArgs : ∀ a ∈ args, ValidWinArg a) (validOtherArgs : ∀ a ∈ otherArgs, ValidWinArg a)
    (encoded : encodeWinCmdline prog args = encodeWinCmdline other otherArgs) :
    prog = other ∧ args = otherArgs := by
  have parsed := congrArg parseWinCmdline encoded
  rw [win_quote_parse_roundtrip prog args validProg noProgramQuote validArgs,
    win_quote_parse_roundtrip other otherArgs validOther noOtherQuote validOtherArgs] at parsed
  exact List.cons.inj (Option.some.inj parsed)

theorem quoted_argument_boundaries :
    parseWinCmdline (encodeWinCmdline ['p', space, 'x']
      [[], ['a', slash, quote, '\t', slash]]) =
      some [['p', space, 'x'], [], ['a', slash, quote, '\t', slash]] := rfl

theorem program_token_with_literal_quote_fails_roundtrip :
    parseWinCmdline (encodeWinCmdline ['p', quote, 'x'] []) ≠
      some [['p', quote, 'x']] := by decide

structure ProcState where
  handles : List Nat
  running : List Nat

inductive ProcAction where
  | spawn (pid : Nat)
  | observeExit (pid : Nat)
  | release (pid : Nat)

def procStep (state : ProcState) : ProcAction → Option ProcState
  | .spawn pid =>
      if pid ∈ state.handles then none
      else some ⟨pid :: state.handles, pid :: state.running⟩
  | .observeExit pid =>
      if pid ∈ state.handles then some { state with running := state.running.erase pid } else none
  | .release pid =>
      if pid ∈ state.handles then
        some ⟨state.handles.filter (· != pid), state.running.filter (· != pid)⟩
      else none

def ChildInvariant (state : ProcState) : Prop :=
  state.handles.Nodup ∧ ∀ pid ∈ state.running, pid ∈ state.handles

theorem procStep_preserves (state next : ProcState) (action : ProcAction)
    (inv : ChildInvariant state) (step : procStep state action = some next) :
    ChildInvariant next := by
  cases action with
  | spawn pid =>
      simp only [procStep] at step
      split at step <;> try contradiction
      rename_i fresh
      cases step
      refine ⟨List.nodup_cons.mpr ⟨fresh, inv.1⟩, ?_⟩
      intro child h
      rcases List.mem_cons.mp h with equal | old
      · exact List.mem_cons.mpr (.inl equal)
      · exact List.mem_cons_of_mem _ (inv.2 child old)
  | observeExit pid =>
      simp only [procStep] at step
      split at step <;> try contradiction
      cases step
      exact ⟨inv.1, fun child h => inv.2 child (List.mem_of_mem_erase h)⟩
  | release pid =>
      simp only [procStep] at step
      split at step <;> try contradiction
      cases step
      refine ⟨List.filter_sublist.nodup inv.1, ?_⟩
      intro child h
      have kept := List.mem_filter.mp h
      exact List.mem_filter.mpr ⟨inv.2 child kept.1, kept.2⟩

private theorem run_preserves (actions : List ProcAction) (state next : ProcState)
    (inv : ChildInvariant state) (run : actions.foldlM procStep state = some next) :
    ChildInvariant next := by
  induction actions generalizing state with
  | nil =>
      change some state = some next at run
      cases run
      exact inv
  | cons action rest ih =>
      cases h : procStep state action with
      | none => simp [h] at run
      | some intermediate =>
          simp [h] at run
          exact ih intermediate (procStep_preserves state intermediate action inv h) run

def finishScript (actions : List ProcAction) : Option ProcState :=
  (actions.foldlM procStep ⟨[], []⟩).bind fun state =>
    if state.handles.isEmpty then some state else none

theorem linear_child_conservation (actions : List ProcAction) (final : ProcState)
    (finished : finishScript actions = some final) : final.handles = [] ∧ final.running = [] := by
  unfold finishScript at finished
  cases run : actions.foldlM procStep ⟨[], []⟩ with
  | none => simp [run] at finished
  | some state =>
      have inv := run_preserves actions _ state (by simp [ChildInvariant]) run
      simp only [run, Option.bind_some] at finished
      split at finished <;> try contradiction
      rename_i empty
      injection finished with equal
      subst final
      have noHandles : state.handles = [] := List.isEmpty_iff.mp empty
      refine ⟨noHandles, ?_⟩
      cases children : state.running with
      | nil => rfl
      | cons pid rest =>
          have := inv.2 pid (by simp [children])
          simp [noHandles] at this

theorem explicit_release_is_accepted :
    finishScript [.spawn 1, .observeExit 1, .release 1] = some ⟨[], []⟩ ∧
    finishScript [.spawn 1, .release 1] = some ⟨[], []⟩ := ⟨rfl, rfl⟩

theorem duplicate_spawn_or_unreleased_handle_is_rejected :
    finishScript [.spawn 1, .spawn 1] = none ∧
    finishScript [.spawn 1, .observeExit 1] = none ∧
    finishScript [.spawn 1, .release 1, .release 1] = none := ⟨rfl, rfl, rfl⟩

end Vesper.ScriptSafety
