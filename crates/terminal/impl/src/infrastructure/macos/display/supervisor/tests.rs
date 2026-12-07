use super::*;

#[test]
fn appkit_s_scroller_styles_are_the_domain_s() {
    assert_eq!(
        scroller_style(NSScrollerStyle::Overlay),
        ScrollerStyle::Overlay
    );
    assert_eq!(
        scroller_style(NSScrollerStyle::Legacy),
        ScrollerStyle::Legacy
    );
}
