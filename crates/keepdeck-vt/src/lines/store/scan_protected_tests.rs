use std::ops::ControlFlow;

use super::release::protected_geometry_tests::{pair_store, shaped_pair_store};
use super::release::tests::{let_go, Sections};
use super::tests::scanned_toward;
use super::{LineStore, ScanStop, WindowOutcome};
use crate::lines::{LineNo, Need, Toward};
use crate::record::load;
use crate::{Finished, Reserve};

pub(super) fn install(store: &mut LineStore, reserve: Reserve, sections: &Sections) {
    let job = store.take_read_job(reserve).expect("the released read job");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the stored sections verify");
    assert_eq!(store.finish_read(done), Finished::Installed);
}

/// Three bodies of blocks the store does not hold, admitted as a read
/// through the cache admits one, from `next` on: the four places then hold
/// the protected body and these three, and every other body has left, its
/// shapes kept without it.
fn admit_others(store: &mut LineStore, next: &mut u64) {
    for _ in 0..3 {
        let body = format!("another block's body {next}").into_bytes();
        store.cache.admit(*next, body.into_boxed_slice());
        *next += 1;
    }
}

fn scan_step(
    store: &mut LineStore,
    from: u64,
    toward: Toward,
    seen: &mut Vec<(u64, String)>,
) -> ControlFlow<ScanStop> {
    store.scan(from, toward, &mut |line, text| {
        seen.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    })
}

#[test]
fn released_scan_requires_the_protected_pair_and_resumes_in_both_directions() {
    let reserve_a = Reserve {
        session: 231,
        generation: 232,
        id: 233,
    };
    let reserve_b = Reserve {
        session: 231,
        generation: 232,
        id: 234,
    };
    let (mut store, sections_a, sections_b) = pair_store(reserve_a, reserve_b);
    let made_a = store.blocks[0].made;
    let made_b = store.blocks[1].made;
    let mut reference = shaped_pair_store();

    assert_eq!(let_go(&mut store, reserve_a), WindowOutcome::Applied);
    assert_eq!(let_go(&mut store, reserve_b), WindowOutcome::Applied);
    install(&mut store, reserve_a, &sections_a);
    install(&mut store, reserve_b, &sections_b);
    assert!(store.cache.resident(made_a).is_some(), "A keeps its pair");
    assert!(store.cache.resident(made_b).is_some(), "B protected");
    let mut seen = Vec::new();
    let stop = scan_step(&mut store, 260, Toward::Older, &mut seen);
    assert_eq!(stop, ControlFlow::Continue(()), "both pairs read with no need");
    assert_eq!(seen, scanned_toward(&mut reference, 260, Toward::Older));

    // Other reads fill the cache: A, no longer protected, leaves.
    let mut next = made_a.max(made_b) + 1_000;
    admit_others(&mut store, &mut next);
    assert!(store.cache.get(made_a).is_none(), "A's body left");
    assert!(store.cache.peek_shapes(made_a).is_some(), "A's shapes stay");
    assert!(store.cache.resident(made_b).is_some(), "B stays protected");
    seen.clear();
    let stop = scan_step(&mut store, 200, Toward::Older, &mut seen);
    assert_eq!(
        stop,
        ControlFlow::Break(ScanStop::Need {
            need: Need::full(reserve_a),
            from: LineNo(200),
            toward: Toward::Older,
        }),
        "a scan in A needs A while only its shapes are cached"
    );
    assert!(
        seen.is_empty(),
        "no visitor runs before A's missing pair is loaded"
    );

    install(&mut store, reserve_a, &sections_a);
    let mut first = Vec::new();
    let stopped = store.scan(100, Toward::Older, &mut |line, text| {
        first.push((line.0, text.text().to_string()));
        ControlFlow::Break(())
    });
    assert_eq!(stopped, ControlFlow::Break(ScanStop::Visitor));
    assert_eq!(
        first,
        scanned_toward(&mut reference, 100, Toward::Older)
            .into_iter()
            .take(1)
            .collect::<Vec<_>>()
    );

    seen.clear();
    let stop = scan_step(&mut store, 200, Toward::Older, &mut seen);
    assert_eq!(stop, ControlFlow::Continue(()));
    assert_eq!(seen, scanned_toward(&mut reference, 200, Toward::Older));

    let expected_newer = scanned_toward(&mut reference, 250, Toward::Newer);
    admit_others(&mut store, &mut next);
    assert!(store.cache.get(made_b).is_none(), "B's body left");
    assert!(store.cache.peek_shapes(made_b).is_some(), "B's shapes stay");
    assert!(store.cache.resident(made_a).is_some(), "A stays protected");
    seen.clear();
    let stop = scan_step(&mut store, 250, Toward::Newer, &mut seen);
    assert_eq!(
        stop,
        ControlFlow::Break(ScanStop::Need {
            need: Need::full(reserve_b),
            from: LineNo(256),
            toward: Toward::Newer,
        }),
        "crossing newer into B stops at B's first unread line"
    );
    assert_eq!(seen, expected_newer[..6]);
    install(&mut store, reserve_b, &sections_b);
    let stop = scan_step(&mut store, 256, Toward::Newer, &mut seen);
    assert_eq!(stop, ControlFlow::Continue(()));
    assert_eq!(seen, expected_newer);

    let expected_older = scanned_toward(&mut reference, 260, Toward::Older);
    admit_others(&mut store, &mut next);
    assert!(store.cache.get(made_a).is_none(), "A's body left again");
    assert!(store.cache.peek_shapes(made_a).is_some(), "A's shapes stay");
    assert!(store.cache.resident(made_b).is_some(), "B stays protected");
    seen.clear();
    let stop = scan_step(&mut store, 260, Toward::Older, &mut seen);
    assert_eq!(
        stop,
        ControlFlow::Break(ScanStop::Need {
            need: Need::full(reserve_a),
            from: LineNo(255),
            toward: Toward::Older,
        }),
        "crossing older into A stops at A's newest unread line"
    );
    assert_eq!(seen, expected_older[..5]);
    install(&mut store, reserve_a, &sections_a);
    let stop = scan_step(&mut store, 255, Toward::Older, &mut seen);
    assert_eq!(stop, ControlFlow::Continue(()));
    assert_eq!(seen, expected_older);

    store
        .check()
        .expect("the released scan leaves a valid store");
}
