namespace VesperProofs.EarlyReturn

theorem returns_left_state (left right : UInt64) :
    Vesper.choose left .First right = (left, 7, right) := rfl

theorem returns_right_state (left right : UInt64) :
    Vesper.choose left .Second right = (right, left, 9) := rfl

end VesperProofs.EarlyReturn
