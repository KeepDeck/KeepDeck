//! Only a resource challenge can identify the minimum permissions.
//! Never infer them from the endpoint's name or a provider-wide catalogue.
use super::oauth::{scopes, Discovery, Error};
use keepdeck_fsm::{stay, to, Next};

#[derive(Default)]
pub(crate) enum Consent {
    #[default]
    Waiting,
    Accepted(Vec<String>),
}

pub(crate) struct Request {
    pub discovery: Discovery,
    pub selection: Option<Vec<String>>,
    pub confirmed: Option<Vec<String>>,
    pub granted: Vec<String>,
    pub extra: Vec<String>,
    pub inspect: bool,
}

pub(crate) enum Decision {
    Review {
        available: Vec<String>,
        required: Vec<String>,
        requested: Vec<String>,
    },
    Reject(Error),
}

pub(crate) fn update(_: &Consent, request: Request) -> Next<Consent, Decision> {
    let Request {
        discovery,
        selection,
        confirmed,
        granted,
        extra,
        inspect,
    } = request;
    let extending = !extra.is_empty();
    let mut required = discovery.required;
    if extending {
        required.extend(granted);
        required.extend(extra);
    }
    let Ok(required) = scopes(required) else {
        return stay().run(Decision::Reject(Error::Invalid));
    };
    let Ok(available) = scopes(
        discovery
            .supported
            .into_iter()
            .chain(required.iter().cloned()),
    ) else {
        return stay().run(Decision::Reject(Error::Invalid));
    };
    let automatic = selection.is_none();
    let requested = match selection {
        None if required.is_empty() => available.clone(),
        None => required.clone(),
        Some(selected) => {
            let Ok(selected) = scopes(selected) else {
                return stay().run(Decision::Reject(Error::Invalid));
            };
            if selected.iter().any(|scope| !available.contains(scope))
                || required.iter().any(|scope| !selected.contains(scope))
                || (selected.is_empty() && !available.is_empty())
            {
                return stay().run(Decision::Reject(Error::Invalid));
            }
            selected
        }
    };
    let broad = automatic && required.is_empty() && requested.len() > 1;
    if inspect || ((broad || extending) && confirmed.as_ref() != Some(&requested)) {
        return stay().run(Decision::Review {
            available,
            required,
            requested,
        });
    }
    to(Consent::Accepted(requested))
}

/// Without a scope parameter the provider chooses its default grant.
/// Once an explicit set was sent, a response cannot expand it.
pub(crate) fn within_request(requested: &[String], granted: &[String]) -> bool {
    requested.is_empty() || granted.iter().all(|scope| requested.contains(scope))
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepdeck_fsm_runtime::step;
    fn request(required: Vec<String>, count: usize) -> Request {
        Request {
            discovery: Discovery::new(required, (0..count).map(|i| format!("s{i}")).collect())
                .unwrap(),
            selection: None,
            confirmed: None,
            granted: vec![],
            extra: vec![],
            inspect: false,
        }
    }
    #[test]
    fn only_a_provider_default_may_supply_an_unrequested_permission() {
        let granted = vec!["read".to_owned(), "write".to_owned()];
        assert!(!within_request(&["read".into()], &granted));
        assert!(within_request(&[], &granted));
        assert!(within_request(&granted, &["read".into()]));
    }

    #[test]
    fn challenge_beats_a_large_catalog_and_absent_metadata_omits_scope() {
        for minimum in [vec!["read".to_owned()], vec![]] {
            let mut state = Consent::Waiting;
            assert!(step(
                &mut state,
                request(minimum.clone(), if minimum.is_empty() { 0 } else { 100 }),
                update,
            )
            .is_empty());
            assert!(matches!(state, Consent::Accepted(ref scopes) if *scopes == minimum));
        }
    }
    #[test]
    fn review_is_bound_to_the_actual_list_and_can_be_narrowed() {
        let mut state = Consent::Waiting;
        let mut ask = request(vec![], 100);
        ask.confirmed = Some(vec!["s1".into()]);
        assert!(
            matches!(step(&mut state, ask, update).as_slice(), [Decision::Review { requested, .. }] if requested.len() == 100)
        );
        let mut ask = request(vec![], 100);
        ask.selection = Some(vec!["s1".into()]);
        assert!(step(&mut state, ask, update).is_empty());
        assert!(matches!(state, Consent::Accepted(wanted) if wanted == ["s1"]));
    }
    #[test]
    fn extending_preserves_existing_permissions_and_requires_fresh_consent() {
        let mut ask = request(vec![], 0);
        ask.granted = vec!["read".into()];
        ask.extra = vec!["write".into()];
        assert!(
            matches!(step(&mut Consent::Waiting, ask, update).as_slice(), [Decision::Review { requested, .. }] if requested == &["read","write"])
        );
        let mut ask = request(vec!["read".into()], 1);
        ask.selection = Some(vec!["s0".into()]);
        assert!(matches!(
            step(&mut Consent::Waiting, ask, update).as_slice(),
            [Decision::Reject(_)]
        ));
    }
}
