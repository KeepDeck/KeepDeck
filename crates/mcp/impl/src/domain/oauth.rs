//! Permissions shown to the user and checks shared by OAuth responses.
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Expired,
    Browser,
    Cancelled,
    Unavailable,
    Invalid,
    Timeout,
    Registration,
}

pub struct Discovery {
    pub required: Vec<String>,
    pub supported: Vec<String>,
}

impl Discovery {
    pub(crate) fn new(required: Vec<String>, supported: Vec<String>) -> Result<Self, Error> {
        let required = scopes(required)?;
        let supported = scopes(supported.into_iter().chain(required.iter().cloned()))?;
        Ok(Self {
            required,
            supported,
        })
    }
}

/// One selection is one RFC 6749 scope token. A space in a single entry
/// would turn it into several permissions on the wire.
pub(crate) fn scopes(values: impl IntoIterator<Item = String>) -> Result<Vec<String>, Error> {
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for value in values {
        if value.is_empty()
            || !value
                .bytes()
                .all(|b| matches!(b, b'!' | b'#'..=b'[' | b']'..=b'~'))
        {
            return Err(Error::Invalid);
        }
        if seen.insert(value.clone()) {
            result.push(value);
        }
    }
    Ok(result)
}

pub(crate) fn callback(
    expected_issuer: &str,
    require_issuer: bool,
    issuer: Option<String>,
    code: Option<String>,
    error: Option<String>,
) -> Result<String, Error> {
    if issuer
        .as_deref()
        .map_or(require_issuer, |value| value != expected_issuer)
    {
        return Err(Error::Invalid);
    }
    match (code, error.as_deref()) {
        (Some(code), None) if !code.is_empty() => Ok(code),
        (None, Some("access_denied")) => Err(Error::Cancelled),
        _ => Err(Error::Invalid),
    }
}
