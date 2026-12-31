//! Share configuration and storage probes across a local list of contacts.
//! Each contact still verifies the exact endpoint and agent before dispatch.
use super::super::contents;
use super::{
    config, operation, root_with_cancel, Access, AtomicBool, Checkout, Contact, Direction, Error,
    Settings,
};

pub struct Available {
    pub contacts: Vec<Contact>,
    pub remotes: usize,
    pub push_remote: Option<String>,
    pub configuration: u64,
}

impl Available {
    pub fn configuration(checkout: &Checkout) -> Result<u64, Error> {
        Ok(operation::fingerprint(contents(checkout)?))
    }

    pub fn read(
        checkout: &Checkout,
        branch: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<Self, Error> {
        root_with_cancel(checkout, Some(cancelled))?;
        let configuration = Self::configuration(checkout)?;
        let settings = Settings::read_with_cancel(checkout, cancelled)?;
        let mut contacts = Vec::new();
        let width = Contact::width(checkout, cancelled)?;
        for (name, info) in &settings.remotes {
            settings.check_namespace(name)?;
            config::effective_with_cancel(checkout.selected(), info, Some(cancelled))?;
            for direction in [Direction::Fetch, Direction::Push] {
                let address = match direction {
                    Direction::Fetch if !settings.fetched.contains(name) => continue,
                    Direction::Fetch => info.url.as_ref(),
                    Direction::Push => info.push.as_ref().or(info.url.as_ref()),
                }
                .ok_or(Error::Unsupported)?;
                for access in [
                    Access::Anonymous,
                    Access::SystemCredentials,
                    Access::SshAgent,
                ] {
                    match Contact::bound(name.clone(), address.clone(), direction, access, width) {
                        Ok(contact) => contacts.push(contact),
                        Err(Error::Credentials | Error::Unsupported) => (),
                        Err(error) => return Err(error),
                    }
                }
            }
        }
        let push_remote = branch
            .and_then(|b| settings.tracking.get(b))
            .and_then(|row| row.push.clone())
            .or(settings.default);
        root_with_cancel(checkout, Some(cancelled))?;
        if configuration != Self::configuration(checkout)? {
            return Err(Error::Changed);
        }
        Ok(Self {
            contacts,
            remotes: settings.remotes.len(),
            push_remote,
            configuration,
        })
    }
}

impl Contact {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn direction(&self) -> Direction {
        self.direction
    }
    pub fn access(&self) -> Access {
        self.access
    }
}
