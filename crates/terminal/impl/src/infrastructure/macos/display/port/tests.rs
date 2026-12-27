use std::sync::mpsc;

use keepdeck_lifecycle_api::SessionId;

use super::*;
use crate::domain::frame::CellText;
use crate::infrastructure::macos::fonts::sf_mono;
use crate::infrastructure::paint::tests::screen;
use crate::infrastructure::paint::Painter;

const V: ViewId = ViewId(1);
const W: ViewId = ViewId(2);
const SOURCE: FrameSource = FrameSource {
    session: SessionId(1),
    revision: 0,
    buffer: 0,
    cut_from: None,
    cols: 4,
    rows: 2,
    metrics: None,
};

#[test]
fn a_new_page_life_forgets_every_frame_and_a_view_s_next_is_its_first() {
    let painter = Painter::new(sf_mono(), |_| {}).expect("a painter of SF Mono");
    let shared = Arc::new(Shared::new(painter));
    let (input, _submitted) = mpsc::channel();
    let mailbox = Arc::new(Mailbox::default());
    let port = Port::new(Arc::clone(&shared), input, Arc::clone(&mailbox));
    let frame = Arc::new(screen(4, 2, CellText::Blank));
    port.show(V, Arc::clone(&frame), SOURCE);
    mailbox.take();
    port.show(W, Arc::clone(&frame), SOURCE);

    port.connect();
    assert!(lock(&shared.latest).is_empty(), "no Frame of the old life");
    let mail = mailbox.take();
    assert!(matches!(mail.calls[..], [Call::Connect]));
    assert!(mail.noted.is_empty(), "nothing of the old life noted");

    port.show(V, Arc::clone(&frame), SOURCE);
    assert_eq!(
        mailbox.take().noted,
        BTreeSet::from([V]),
        "the same Frame is the view's first again"
    );
}

#[test]
fn a_view_the_page_let_go_is_forgotten_at_once_and_its_panes_left_to_the_layouts() {
    let painter = Painter::new(sf_mono(), |_| {}).expect("a painter of SF Mono");
    let shared = Arc::new(Shared::new(painter));
    let (input, _submitted) = mpsc::channel();
    let mailbox = Arc::new(Mailbox::default());
    let port = Port::new(Arc::clone(&shared), input, Arc::clone(&mailbox));
    let frame = Arc::new(screen(4, 2, CellText::Blank));
    port.show(V, Arc::clone(&frame), SOURCE);
    port.show(W, Arc::clone(&frame), SOURCE);
    mailbox.take();

    port.forget(V);
    assert!(
        !lock(&shared.latest).contains_key(&V),
        "its Frame forgotten"
    );
    assert!(lock(&shared.latest).contains_key(&W));
    let mail = mailbox.take();
    assert!(
        mail.calls.is_empty(),
        "its panes go when a layout without it is placed, not now"
    );
}
