use super::*;

fn entry(shared: bool, auth: &str, header: &str) -> Definition {
    Definition {
        name: "memory".into(),
        workspace: None,
        share_connection: shared,
        target: Target::Http {
            url: "http://localhost".into(),
            headers: BTreeMap::from([("tenant".into(), header.into())]),
            bearer_token: Some(auth.into()),
        },
    }
}

fn attach<'a>(token: &'a str, bridge: Option<&'a str>, definitions: Vec<Definition>) -> Event<'a> {
    Event::Attach {
        token,
        bridge,
        cwd: token,
        definitions,
    }
}

#[test]
fn http_ignores_cwd_but_honors_both_opt_ins_and_all_credentials() {
    let mut state = State::default();
    for (token, shared, auth, header) in [
        ("private", false, "one", "a"),
        ("first", true, "one", "a"),
        ("second", true, "one", "a"),
        ("other-auth", true, "two", "a"),
        ("other-tenant", true, "one", "b"),
    ] {
        state = update(
            &state,
            attach(token, None, vec![entry(shared, auth, header)]),
        )
        .state
        .unwrap();
    }
    let resolve = |token| state.resolve(token, "memory").unwrap();
    let (a, binding) = resolve("first");
    let (b, second) = resolve("second");
    assert_eq!(binding.id, second.id);
    for token in ["private", "other-auth", "other-tenant"] {
        assert_ne!(binding.id, resolve(token).1.id);
    }
    let first = update(&state, Event::Release(a));
    assert!(first.effects.is_empty());
    let last = update(&first.state.unwrap(), Event::Release(b));
    assert!(matches!(last.effects.as_slice(), [Effect::Retire(id)] if *id == binding.id));
}

#[test]
fn identities_are_atomic_and_a_late_release_cannot_revoke_a_replacement() {
    let entries = || vec![entry(true, "one", "a")];
    let duplicate = update(
        &State::default(),
        attach(
            "a",
            Some("alias"),
            vec![entry(true, "a", "b"), entry(true, "b", "c")],
        ),
    );
    assert!(duplicate.state.is_none());
    assert!(matches!(
        duplicate.effects.as_slice(),
        [Effect::Rejected(Failure::InvalidName)]
    ));
    let event = || attach("a", Some("alias"), entries());
    let state = update(&State::default(), event()).state.unwrap();
    let conflict = update(&state, attach("b", Some("alias"), entries()));
    assert!(conflict.state.is_none());
    assert!(matches!(
        conflict.effects.as_slice(),
        [Effect::Rejected(Failure::InvalidIdentity)]
    ));
    let (id, binding) = state.resolve("alias", "memory").unwrap();
    assert_eq!(state.resolve("a", "memory").unwrap().1.id, binding.id);
    let released = update(&state, Event::Release(id)).state.unwrap();
    for token in ["a", "alias"] {
        assert!(matches!(
            released.resolve(token, "memory"),
            Err(Failure::Closed)
        ));
    }
    let next = update(&released, event()).state.unwrap();
    let late = update(&next, Event::Release(id));
    assert!(late.state.is_none() && late.effects.is_empty());
    assert_ne!(next.resolve("a", "memory").unwrap().0, id);
}
