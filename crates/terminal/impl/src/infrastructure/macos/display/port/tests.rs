use std::sync::mpsc;

use super::*;
use crate::domain::frame::CellText;
use crate::infrastructure::macos::fonts::sf_mono;
use crate::infrastructure::paint::tests::screen;
use crate::infrastructure::paint::Painter;

const V: ViewId = ViewId(1);
const W: ViewId = ViewId(2);

#[test]
fn a_new_page_life_forgets_every_frame_and_a_view_s_next_is_its_first() {
    let painter = Painter::new(sf_mono(), |_| {}).expect("a painter of SF Mono");
    let shared = Arc::new(Shared::new(painter));
    let (input, _submitted) = mpsc::channel();
    let mailbox = Arc::new(Mailbox::default());
    let port = Port::new(Arc::clone(&shared), input, Arc::clone(&mailbox));
    let frame = Arc::new(screen(4, 2, CellText::Blank));
    port.show(V, Arc::clone(&frame));
    mailbox.take();
    port.show(W, Arc::clone(&frame));

    port.connect();
    assert!(lock(&shared.latest).is_empty(), "no Frame of the old life");
    let mail = mailbox.take();
    assert!(matches!(mail.calls[..], [Call::Connect]));
    assert!(mail.noted.is_empty(), "nothing of the old life noted");

    port.show(V, Arc::clone(&frame));
    assert_eq!(
        mailbox.take().noted,
        BTreeSet::from([V]),
        "the same Frame is the view's first again"
    );
}
