//! The xterm standard's 256-colour table: the cube and the grey ramp are the
//! standard's; the sixteen below them are a theme's, so none is answered.

use keepdeck_vt::xterm_256;

#[test]
fn xterm_256_is_the_cube_and_the_grey_ramp_and_nothing_below_16() {
    assert_eq!(xterm_256(0), None);
    assert_eq!(xterm_256(15), None);
    assert_eq!(xterm_256(16), Some([0, 0, 0]));
    assert_eq!(xterm_256(21), Some([0, 0, 255]));
    assert_eq!(xterm_256(196), Some([255, 0, 0]));
    assert_eq!(xterm_256(231), Some([255, 255, 255]));
    assert_eq!(xterm_256(232), Some([8, 8, 8]));
    assert_eq!(xterm_256(255), Some([238, 238, 238]));
}
