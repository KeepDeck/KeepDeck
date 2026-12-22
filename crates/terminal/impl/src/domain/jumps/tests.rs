use keepdeck_vt::{ReadKind, Reserve};

use super::*;

const V: ViewId = ViewId(1);
const NEED: Need = Need {
    reserve: Reserve {
        session: 1,
        generation: 0,
        id: 0,
    },
    kind: ReadKind::Geometry,
};

/// What `event` asks for, `jumps` taken on by it.
fn on(jumps: &mut Jumps, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(jumps, event);
    if let Some(state) = state {
        *jumps = state;
    }
    effects
}

/// The queue with the first portion asked of the one pass, for [`V`].
fn counting() -> (Jumps, PassId) {
    let mut jumps = Jumps::default();
    let effects = on(&mut jumps, Event::Wanted { view: V, cols: 80 });
    let [Effect::Begin { pass, .. }] = effects[..] else {
        panic!("a pass begun, not {effects:?}");
    };
    (jumps, pass)
}

#[test]
fn a_refusal_tells_a_read_that_failed_from_all_else() {
    let refused = |pass, refusal| {
        [Effect::Refused {
            pass,
            view: V,
            refusal,
        }]
    };
    for fails in [false, true] {
        let (mut jumps, pass) = counting();
        let effects = on(&mut jumps, Event::Missing { pass, need: NEED });
        let [Effect::Read { request, .. }] = effects[..] else {
            panic!("the record asked for, not {effects:?}");
        };
        let ended = |request| match fails {
            true => Event::Failed { pass, request },
            false => Event::Dropped { pass, request },
        };
        let other = RequestId(request.0 + 1);
        assert!(on(&mut jumps, ended(other)).is_empty(), "of another read");
        let refusal = match fails {
            true => Refusal::Unread,
            false => Refusal::Untold,
        };
        assert_eq!(on(&mut jumps, ended(request)), refused(pass, refusal));
        assert!(on(&mut jumps, ended(request)).is_empty(), "told once");
    }

    let (mut jumps, pass) = counting();
    let effects = on(&mut jumps, Event::Impossible(pass));
    assert_eq!(effects, refused(pass, Refusal::Untold));
}
