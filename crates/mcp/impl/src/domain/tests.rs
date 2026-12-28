use super::*;

#[test]
fn a_joined_name_leads_back_to_its_own_server_and_tool() {
    for (server, tool) in [("a", "b_c"), ("a_b", "c"), ("a__b", "c"), ("git-hub", "repo.read"), ("a", "")] {
        assert_eq!(joined::parts(&joined::name(server, tool)), Some((server, tool)));
    }
    assert_eq!(joined::parts("no_server"), None);
}

#[test]
fn a_terminal_names_its_own_servers_until_it_closes() {
    let named = |name: &str| Definition { name: name.into(), ..entry(true, "one", "a") };
    let state = update(&State::default(), attach("a", vec![named("two"), named("one")])).state.unwrap();
    let state = update(&state, attach("b", vec![])).state.unwrap();
    assert_eq!(state.servers("a").unwrap(), ["one", "two"]);
    assert!(state.servers("b").unwrap().is_empty());
    assert_eq!(state.servers("c"), Err(Failure::Closed));
}

fn entry(shared: bool, auth: &str, header: &str) -> Definition {
    Definition {
        name: "memory".into(),
        workspace: None,
        share_connection: shared,
        target: Target::Http {
            url: "http://localhost".into(),
            headers: BTreeMap::from([("tenant".into(), header.into())]),
            bearer_token: Some(auth.into()),
            oauth: None,
        },
    }
}

fn attach(token: &str, definitions: Vec<Definition>) -> Event<'_> {
    Event::Attach {
        token,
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
            attach(token, vec![entry(shared, auth, header)]),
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
            vec![entry(true, "a", "b"), entry(true, "b", "c")],
        ),
    );
    assert!(duplicate.state.is_none());
    assert!(matches!(
        duplicate.effects.as_slice(),
        [Effect::Rejected(Failure::InvalidName)]
    ));
    let event = || attach("a", entries());
    let state = update(&State::default(), event()).state.unwrap();
    let conflict = update(&state, attach("a", entries()));
    assert!(conflict.state.is_none());
    assert!(matches!(
        conflict.effects.as_slice(),
        [Effect::Rejected(Failure::InvalidIdentity)]
    ));
    let nameless = update(&state, attach("", entries()));
    assert!(matches!(
        nameless.effects.as_slice(),
        [Effect::Rejected(Failure::InvalidIdentity)]
    ));
    let (id, _) = state.resolve("a", "memory").unwrap();
    let released = update(&state, Event::Release(id)).state.unwrap();
    assert!(matches!(
        released.resolve("a", "memory"),
        Err(Failure::Closed)
    ));
    let next = update(&released, event()).state.unwrap();
    let late = update(&next, Event::Release(id));
    assert!(late.state.is_none() && late.effects.is_empty());
    assert_ne!(next.resolve("a", "memory").unwrap().0, id);
}
