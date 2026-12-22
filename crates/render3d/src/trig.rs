//! The game's own arc tangent, where it differs from the usual one.

/// The angle of (`x`, `y`) as the game works it out (`atan2f`): with nothing to the side it is a
/// quarter turn, also where there is no direction at all (the usual one gives 0 or a half turn
/// there), such as a stick let go.
pub fn atan2(y: f32, x: f32) -> f32 {
    if x == 0.0 {
        std::f32::consts::FRAC_PI_2.copysign(y)
    } else {
        y.atan2(x)
    }
}

#[cfg(test)]
mod tests {
    use super::atan2;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn no_direction_is_a_quarter_turn() {
        assert_eq!(atan2(0.0, 0.0), FRAC_PI_2);
        assert_eq!(atan2(0.0, -0.0), FRAC_PI_2);
        assert_eq!(atan2(-0.0, 0.0), -FRAC_PI_2);
        assert_eq!(atan2(1.0, 1.0), 1f32.atan2(1.0));
        assert_eq!(atan2(0.0, -1.0), 0f32.atan2(-1.0));
    }
}
