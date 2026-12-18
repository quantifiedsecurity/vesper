namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries


abbrev HomeAnswer := Unit × Body × Words
abbrev HomePass := UInt64 → UInt64 → Body → Words → HomeAnswer
abbrev PathPass := UInt64 → UInt64 → HomePass

structure HomeSeeds where
  field : HomePass
  place : HomePass
  path : PathPass

-- The inner path loop can exit to another placement of arbitrary length.
-- Keep both open back edges independent of the generated fuel interpreter.
def pathPasses (seed : HomeSeeds) : Nat → HomePass × PathPass
  | 0 => (seed.place,seed.path)
  | k+1 =>
    let prev := pathPasses seed k
    (openGraphHomes8 prev.2,openGraphHomes11 prev.2 prev.1)

def fieldPasses (seed : HomeSeeds) : Nat → HomePass
  | 0 => seed.field
  | k+1 => openGraphHomes1 (fieldPasses seed k) (pathPasses seed k).1

def streamHomes (seed : HomeSeeds) (k : Nat) := openGraphHomes (fieldPasses seed k)

def afterPlace (seed : HomeSeeds) (i stop : UInt64) (body : Body) (w : Words) (out : HomeAnswer) :=
  Stable (fun k => (pathPasses seed k).1 i stop body w)
    (fun k => «$block_Body::graph_homes_8$fuel» k i stop body w) out

def withPath (body : Body) (steps : _root_.List UInt64) : Body :=
  {body with phomes := body.phomes ++ steps.toArray}

theorem append_path (body : Body) (x : UInt64) (steps : _root_.List UInt64) :
    withPath body (x :: steps) = withPath {body with phomes := body.phomes.push x} steps := by
  have eq : body.phomes ++ (x :: steps).toArray = body.phomes.push x ++ steps.toArray := by
    apply Array.toList_inj.mp
    simp
  simp only [withPath,eq]

theorem path_loop (seed : HomeSeeds) (row rows : UInt64) (n : Nat) (i stop : UInt64)
    (span : i.toNat+n = stop.toNat) (body : Body) (w : Words) (out : HomeAnswer)
    (tail : afterPlace seed (row+1) rows (withPath body (takeLanes n w).1) (takeLanes n w).2 out) :
    Stable (fun k => (pathPasses seed k).2 row rows i stop body w)
      (fun k => «$block_Body::graph_homes_11$fuel» k row rows i stop body w) out := by
  induction n generalizing i body w with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [takeLanes,withPath,Array.append_empty] at tail
    obtain ⟨q,later⟩ := tail
    refine ⟨q+3,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    dsimp only
    rw [pathPasses,«$block_Body::graph_homes_11$fuel»]
    simp only [openGraphHomes11,«$block_Body::graph_homes_13$fuel»,
      «$block_Body::graph_homes_15$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    exact ⟨(later (m+2) (by omega)).1,(later m (by omega)).2⟩
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    simp only [takeLanes,append_path] at tail
    obtain ⟨q,later⟩ := ih (i+1) (by omega) _ _ tail
    refine ⟨q+3,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
    dsimp only
    rw [pathPasses,«$block_Body::graph_homes_11$fuel»]
    simp only [openGraphHomes11,«$block_Body::graph_homes_12$fuel»,
      «$block_Body::graph_homes_14$fuel»,decide_eq_true more,ite_true]
    exact ⟨(later (m+2) (by omega)).1,(later m (by omega)).2⟩


structure PlaceHome where
  value : UInt64
  slot : UInt64
  count : UInt64
  steps : _root_.List UInt64

def placeHeader (body : Body) (value slot count : UInt64) : Body :=
  {body with
    homes := body.homes.push value
    phomes := ((body.phomes.push value).push slot).push count}

def placeRows : Nat → Words → _root_.List PlaceHome × Words
  | 0,w => ([],w)
  | n+1,w =>
    let v := «Words::next» w
    let slot := «Words::next» v.2
    let count := «Words::next» slot.2
    let steps := takeLanes count.1.toNat count.2
    let tail := placeRows n steps.2
    (⟨v.1,slot.1,count.1,steps.1⟩ :: tail.1,tail.2)

def withPlaces : Body → _root_.List PlaceHome → Body
  | body,[] => body
  | body,p::ps => withPlaces (withPath (placeHeader body p.value p.slot p.count) p.steps) ps

theorem place_loop (seed : HomeSeeds) (n : Nat) (i stop : UInt64)
    (span : i.toNat+n = stop.toNat) (body : Body) (w : Words) :
    let rows := placeRows n w
    afterPlace seed i stop body w ((),withPlaces body rows.1,rows.2) := by
  induction n generalizing i body w with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨2,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
    dsimp only
    rw [pathPasses,«$block_Body::graph_homes_8$fuel»]
    simp only [openGraphHomes8,«$block_Body::graph_homes_10$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false]
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    let v := «Words::next» w
    let slot := «Words::next» v.2
    let count := «Words::next» slot.2
    let steps := takeLanes count.1.toNat count.2
    let mid := placeHeader body v.1 slot.1 count.1
    have tail := ih (i+1) (by omega) (withPath mid steps.1) steps.2
    obtain ⟨q,later⟩ := path_loop seed i stop count.1.toNat 0 count.1
      (by rw [UInt64.toNat_zero,Nat.zero_add]) mid count.2 _ tail
    refine ⟨q+2,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
    dsimp only
    rw [pathPasses,«$block_Body::graph_homes_8$fuel»]
    simp only [openGraphHomes8,«$block_Body::graph_homes_9$fuel»,decide_eq_true more,ite_true]
    rw [placeRows]
    exact ⟨(later (m+1) (by omega)).1,(later m (by omega)).2⟩


def pushField (body : Body) (i x : UInt64) : Body :=
  if i % homeStride.toUInt64 == 0 then
    {body with homes := body.homes.push x, fhomes := body.fhomes.push x}
  else {body with fhomes := body.fhomes.push x}

def withFields : Body → UInt64 → _root_.List UInt64 → Body
  | body,_,[] => body
  | body,i,x::xs => withFields (pushField body i x) (i+1) xs

def nestedPlaces (w : Words) :=
  let header := «Words::next» w
  placeRows header.1.toNat header.2

def installHomes (body : Body) (i : UInt64) (n : Nat) (w : Words) : HomeAnswer :=
  let fields := takeLanes n w
  let places := nestedPlaces fields.2
  ((),withPlaces (withFields body i fields.1) places.1,places.2)

theorem field_loop (seed : HomeSeeds) (n : Nat) (i stop : UInt64)
    (span : i.toNat+n = stop.toNat) (body : Body) (w : Words) :
    Stable (fun k => fieldPasses seed k i stop body w)
      (fun k => «$block_Body::graph_homes_1$fuel» k i stop body w)
      (installHomes body i n w) := by
  induction n generalizing i body w with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    let header := «Words::next» w
    obtain ⟨q,later⟩ := place_loop seed header.1.toNat 0 header.1
      (by rw [UInt64.toNat_zero,Nat.zero_add]) body header.2
    refine ⟨q+2,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
    dsimp only
    rw [fieldPasses,«$block_Body::graph_homes_1$fuel»]
    simp only [openGraphHomes1,«$block_Body::graph_homes_3$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false]
    exact ⟨(later (m+1) (by omega)).1,(later m (by omega)).2⟩
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    let head := «Words::next» w
    obtain ⟨q,later⟩ := ih (i+1) (by omega) (pushField body i head.1) head.2
    refine ⟨q+5,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+5 := ⟨k-5,by omega⟩
    dsimp only
    rw [fieldPasses,«$block_Body::graph_homes_1$fuel»]
    have next := (later (m+4) (by omega)).1
    have run := (later m (by omega)).2
    have eq : installHomes body i (n+1) w = installHomes (pushField body i head.1) (i+1) n head.2 := by
      simp only [installHomes,takeLanes,withFields,head]
    rw [eq]
    cases key : (i % 4 == 0) <;>
      simp only [openGraphHomes1,«$block_Body::graph_homes_2$fuel»,
        «$block_Body::graph_homes_4$fuel»,«$block_Body::graph_homes_5$fuel»,
        «$block_Body::graph_homes_6$fuel»,«$block_Body::graph_homes_7$fuel»,
        decide_eq_true more,ite_true,pushField,show homeStride.toUInt64 = 4 from rfl,key,
        Bool.false_eq_true,ite_false] at next run ⊢ <;>
      exact ⟨next,run⟩

def fieldSize (count : UInt64) := (count * homeStride.toUInt64).toNat
def graphHomes (body : Body) (w : Words) :=
  installHomes body 0 (fieldSize (graphCount w)) («Words::next» w).2

theorem homes_exact (seed : HomeSeeds) (body : Body) (w : Words) :
    Stable (fun k => streamHomes seed k body w)
      (fun k => «Body::graph_homes$fuel» k body w) (graphHomes body w) := by
  obtain ⟨q,run⟩ := field_loop seed (fieldSize (graphCount w)) 0
    (graphCount w * homeStride.toUInt64) (by rw [UInt64.toNat_zero,Nat.zero_add]; rfl)
    body («Words::next» w).2
  refine ⟨q+2,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  simp only [streamHomes,openGraphHomes,«Body::graph_homes$fuel»,«$block_Body::graph_homes_0$fuel»]
  exact ⟨(run (m+2) (by omega)).1,(run m (by omega)).2⟩


abbrev HomeWords := _root_.List UInt64

def placeWords : _root_.List PlaceHome → HomeWords
  | [] => []
  | p::ps => p.value :: p.slot :: p.count :: (p.steps ++ placeWords ps)

def fieldKeys : UInt64 → HomeWords → HomeWords
  | _,[] => []
  | i,x::xs =>
    let tail := fieldKeys (i+1) xs
    if i % homeStride.toUInt64 == 0 then x::tail else tail

def homeTables (body : Body) (i : UInt64) (fields : HomeWords) (places : _root_.List PlaceHome) : Body :=
  {body with
    homes := (body.homes ++ (fieldKeys i fields).toArray) ++ (places.map PlaceHome.value).toArray
    fhomes := body.fhomes ++ fields.toArray
    phomes := body.phomes ++ (placeWords places).toArray}

theorem home_cons (xs : U) (x : UInt64) (tail : HomeWords) :
    xs ++ (x::tail).toArray = xs.push x ++ tail.toArray := by
  apply Array.toList_inj.mp
  simp

theorem place_tables (body : Body) (places : _root_.List PlaceHome) :
    withPlaces body places = {body with
      homes := body.homes ++ (places.map PlaceHome.value).toArray
      phomes := body.phomes ++ (placeWords places).toArray} := by
  induction places generalizing body with
  | nil => simp only [withPlaces,placeWords,_root_.List.map_nil,Array.append_empty]
  | cons p ps ih =>
    have append : (p.steps ++ placeWords ps).toArray = p.steps.toArray ++ (placeWords ps).toArray := by
      apply Array.toList_inj.mp
      simp
    simp only [withPlaces,ih,placeWords,_root_.List.map_cons,withPath,placeHeader,home_cons,
      append,Array.append_assoc]

theorem field_tables (body : Body) (i : UInt64) (fields : HomeWords) :
    withFields body i fields = {body with
      homes := body.homes ++ (fieldKeys i fields).toArray
      fhomes := body.fhomes ++ fields.toArray} := by
  induction fields generalizing i body with
  | nil => simp only [withFields,fieldKeys,Array.append_empty]
  | cons x xs ih =>
    cases key : (i % homeStride.toUInt64 == 0) <;>
      simp only [withFields,ih,pushField,fieldKeys,key,Bool.false_eq_true,ite_false,ite_true,home_cons]

theorem home_tables (body : Body) (i : UInt64) (n : Nat) (w : Words) :
    let fields := takeLanes n w
    let places := nestedPlaces fields.2
    installHomes body i n w = ((),homeTables body i fields.1 places.1,places.2) := by
  simp only [installHomes,place_tables,field_tables,homeTables]

theorem place_shape (n : Nat) (w : Words) :
    (placeRows n w).1.length = n ∧
      ∀ p ∈ (placeRows n w).1, p.steps.length = p.count.toNat := by
  induction n generalizing w with
  | zero => simp [placeRows]
  | succ n ih =>
    simp only [placeRows,_root_.List.length_cons, (ih _).1, _root_.List.forall_mem_cons,lane_count]
    exact ⟨trivial,trivial,(ih _).2⟩

theorem field_width (count : UInt64) :
    fieldSize count = count.toNat * homeStride % 2^64 := by
  rw [fieldSize,UInt64.toNat_mul]
  rfl


-- The hypothesis is solely about the input array, not an assumed parse.
def WordSpan (args : U) (i : Nat) (xs : HomeWords) :=
  ∀ j, j < xs.length → args[i+j]? = xs[j]?

theorem word_cons (args : U) (i : Nat) (x : UInt64) (xs : HomeWords)
    (read : WordSpan args i (x::xs)) :
    args[i]? = some x ∧ WordSpan args (i+1) xs := by
  refine ⟨read 0 (by simp),?_⟩
  intro j inside
  rw [show i+1+j = i+(j+1) by omega,read _ (by simp; exact inside)]
  rfl

theorem word_split (args : U) (i : Nat) (xs ys : HomeWords)
    (read : WordSpan args i (xs ++ ys)) :
    WordSpan args i xs ∧ WordSpan args (i+xs.length) ys := by
  constructor
  · intro j lt
    rw [read _ (by simp; omega),_root_.List.getElem?_append_left lt]
  · intro j lt
    rw [Nat.add_assoc,read _ (by simp; omega),
      _root_.List.getElem?_append_right (Nat.le_add_right _ _),Nat.add_sub_cancel_left]

theorem read_places (args : U) (i : Nat) (rows : _root_.List PlaceHome)
    (fits : i+(placeWords rows).length < 2^64)
    (valid : ∀ p ∈ rows, p.steps.length = p.count.toNat)
    (read : WordSpan args i (placeWords rows)) :
    placeRows rows.length ⟨args,i.toUInt64⟩ =
      (rows,⟨args,(i+(placeWords rows).length).toUInt64⟩) := by
  induction rows generalizing i with
  | nil => rfl
  | cons p ps ih =>
    rw [placeWords] at read fits
    simp only [_root_.List.length_cons,_root_.List.length_append] at fits
    obtain ⟨a,left⟩ := word_cons _ _ _ _ read
    obtain ⟨b,left⟩ := word_cons _ _ _ _ left
    obtain ⟨c,left⟩ := word_cons _ _ _ _ left
    obtain ⟨steps,right⟩ := word_split _ _ _ _ left
    have tail := ih _ (by omega) (fun q h => valid q (by simp [h])) right
    have count := valid p (by simp)
    have first := lane_slice args _ p.steps (by omega) steps
    rw [count] at first
    simp only [_root_.List.length_cons,placeRows,next_lane args i _ (by omega) a,
      next_lane args (i+1) _ (by omega) b,next_lane args (i+1+1) _ (by omega) c,first]
    rw [← count,tail]
    simp only [placeWords,_root_.List.length_cons,_root_.List.length_append]
    rw [show i+1+1+1+p.steps.length+(placeWords ps).length =
      i+(p.steps.length+(placeWords ps).length+1+1+1) by omega]


structure HomePacket where
  count : UInt64
  fields : HomeWords
  places : _root_.List PlaceHome

def HomePacket.words (p : HomePacket) : HomeWords :=
  p.count :: (p.fields ++ (p.places.length.toUInt64 :: placeWords p.places))

structure HomePacket.Valid (p : HomePacket) : Prop where
  fields : p.fields.length = p.count.toNat * homeStride
  places : p.places.length < 2^64
  paths : ∀ r ∈ p.places, r.steps.length = r.count.toNat

def HomePacket.fill (p : HomePacket) (body : Body) :=
  homeTables body 0 p.fields p.places

theorem read_homes (args : U) (i : Nat) (p : HomePacket) (body : Body)
    (fits : i+p.words.length < 2^64) (valid : p.Valid) (read : WordSpan args i p.words) :
    graphHomes body ⟨args,i.toUInt64⟩ = ((),p.fill body,⟨args,(i+p.words.length).toUInt64⟩) := by
  unfold HomePacket.words at read fits
  simp only [_root_.List.length_cons,_root_.List.length_append] at fits
  obtain ⟨x,left⟩ := word_cons _ _ _ _ read
  obtain ⟨fields,tail⟩ := word_split _ _ _ _ left
  obtain ⟨y,rest⟩ := word_cons _ _ _ _ tail
  have size : fieldSize p.count = p.fields.length := by
    rw [field_width,← valid.fields,Nat.mod_eq_of_lt (by omega)]
  have width : p.places.length.toUInt64.toNat = p.places.length := Nat.mod_eq_of_lt valid.places
  have first := lane_slice args _ p.fields (by omega) fields
  have second := read_places args _ p.places (by omega) valid.paths rest
  simp only [graphHomes,graphCount,next_lane args i _ (by omega) x,home_tables,size,first,
    nestedPlaces,next_lane args (i+1+p.fields.length) _ (by omega) y,width,second,HomePacket.fill]
  simp only [HomePacket.words,_root_.List.length_cons,_root_.List.length_append]
  rw [show i+1+p.fields.length+1+(placeWords p.places).length =
    i+(p.fields.length+((placeWords p.places).length+1)+1) by omega]

theorem packed_homes (seed : HomeSeeds) (args : U) (i : Nat) (p : HomePacket) (body : Body)
    (fits : i+p.words.length < 2^64) (valid : p.Valid) (read : WordSpan args i p.words) :
    let w : Words := ⟨args,i.toUInt64⟩
    Stable (fun k => streamHomes seed k body w)
      (fun k => «Body::graph_homes$fuel» k body w)
      ((),p.fill body,⟨args,(i+p.words.length).toUInt64⟩) := by
  rw [← read_homes args i p body fits valid read]
  exact homes_exact seed _ _

theorem packed_lookup (base : HomeLoop) (p : HomePacket) (body : Body) (id : UInt64)
    (valid : p.Valid) (empty : body.fhomes = #[]) (fits : p.fields.length < 2^64) :
    Stable (fun k => openField (homeSteps base k) (p.fill body) id)
      (fun k => «Body::field_home$fuel» k (p.fill body) id)
      (firstHome p.fields.toArray id p.count.toNat 0) := by
  have copy : (p.fill body).fhomes = p.fields.toArray := by
    simp only [HomePacket.fill,homeTables,empty,Array.empty_append]
  have rows : homeRows (p.fill body) = p.count.toNat := by
    rw [homeRows,copy,_root_.List.size_toArray,valid.fields]
    unfold homeStride
    omega
  have ok : homeStride * homeRows (p.fill body) < 2^64 := by
    rw [rows,Nat.mul_comm,← valid.fields]
    exact fits
  have found := home_exact base (p.fill body) id ok
  rw [homeFor,rows,copy] at found
  exact found


theorem tables_preserve_graph {body final : Body} {b last : SessionBuilder} {n lanes : Nat}
    (layout : GraphLayout body b n final last lanes) (p : HomePacket) :
    GraphLayout (p.fill body) b n (p.fill final) last lanes := by
  have frame := layout.frame
  have fields : p.fill final =
      {appendBlock (p.fill body) b with blocks := (p.fill final).blocks} := by
    rw [frame.fields]
    rfl
  exact ⟨⟨frame.length,frame.count,fields,frame.keep,frame.fresh,frame.preds,frame.pool,
    frame.position,frame.instruction,frame.rows,frame.destinations,frame.sync,frame.table⟩,
    layout.jump,layout.blocks,layout.total,layout.ids,layout.registers⟩

theorem graph_homes (base : GraphLoop) (blocks : Declare) (branch : BranchSeeds)
    (seed : HomeSeeds) (body : Body) (b : SessionBuilder) (args : U) (i : Nat)
    (count : UInt64) (p : HomePacket) (lanes : Nat)
    (space : GraphRoom b (count.toNat-1) lanes)
    (fits : i+1+p.words.length < 2^64) (valid : p.Valid)
    (read : WordSpan args i (count :: p.words)) :
    let w : Words := ⟨args,i.toUInt64⟩
    let next : Words := ⟨args,(i+1).toUInt64⟩
    ∃ mid last,
      Stable (fun k => graphAt base blocks branch k body b w)
        (fun k => «Body::graph_blocks$fuel» k body b w) (count,mid,last,next) ∧
      Stable (fun k => streamHomes seed k mid next)
        (fun k => «Body::graph_homes$fuel» k mid next)
        ((),p.fill mid,⟨args,(i+1+p.words.length).toUInt64⟩) ∧
      GraphLayout (p.fill body) b count.toNat (p.fill mid) last lanes := by
  intro w next
  obtain ⟨head,tail⟩ := word_cons _ _ _ _ read
  have word : «Words::next» w = (count,next) := next_lane args i count (by omega) head
  have req : GraphRoom b ((graphCount w).toNat-1) lanes := by
    rw [graphCount,word]
    exact space
  have run := graph_exact base blocks branch body b w lanes req
  dsimp only [allocatedGraph,graphCount] at run
  rw [word] at run
  exact ⟨_,_,run,packed_homes seed args _ p _ fits valid tail,
    tables_preserve_graph (graph_layout b _ _ space body) p⟩

theorem graph_home_lookup (base : GraphLoop) (blocks : Declare) (branch : BranchSeeds)
    (seed : HomeSeeds) (field : HomeLoop) (body : Body) (b : SessionBuilder) (args : U)
    (i : Nat) (count : UInt64) (p : HomePacket) (lanes : Nat)
    (space : GraphRoom b (count.toNat-1) lanes)
    (fits : i+1+p.words.length < 2^64) (valid : p.Valid)
    (read : WordSpan args i (count :: p.words)) (empty : body.fhomes = #[]) :
    let w : Words := ⟨args,i.toUInt64⟩
    let next : Words := ⟨args,(i+1).toUInt64⟩
    ∃ mid last,
      Stable (fun k => graphAt base blocks branch k body b w)
        (fun k => «Body::graph_blocks$fuel» k body b w) (count,mid,last,next) ∧
      Stable (fun k => streamHomes seed k mid next)
        (fun k => «Body::graph_homes$fuel» k mid next)
        ((),p.fill mid,⟨args,(i+1+p.words.length).toUInt64⟩) ∧
      GraphLayout (p.fill body) b count.toNat (p.fill mid) last lanes ∧
      ∀ id, Stable (fun k => openField (homeSteps field k) (p.fill mid) id)
        (fun k => «Body::field_home$fuel» k (p.fill mid) id)
        (firstHome p.fields.toArray id p.count.toNat 0) := by
  obtain ⟨mid,last,created,copied,layout⟩ := graph_homes base blocks branch seed
    body b args i count p lanes space fits valid read
  refine ⟨mid,last,created,copied,layout,?_⟩
  intro id
  have width : p.fields.length < 2^64 := by
    simp only [HomePacket.words,_root_.List.length_cons,_root_.List.length_append] at fits
    omega
  have table : (p.fill mid).fhomes = p.fields.toArray := by
    have same := congrArg Body.fhomes layout.frame.fields
    change (p.fill mid).fhomes = (p.fill body).fhomes at same
    rw [same]
    simp only [HomePacket.fill,homeTables,empty,Array.empty_append]
  have midEmpty : mid.fhomes = #[] := by
    have size := congrArg Array.size table
    simp only [HomePacket.fill,homeTables,Array.size_append] at size
    exact Array.eq_empty_of_size_eq_zero (by omega)
  exact packed_lookup field p mid id valid midEmpty width

end Resumption.Vesper.Scalar
