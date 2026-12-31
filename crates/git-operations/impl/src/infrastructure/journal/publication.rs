//! A separate bounded file so reclaiming completed receipts does not
//! discard evidence shared by linked checkouts.
use super::*;
use crate::domain::sync::publication::Publications;
use keepdeck_git::operation::plan;

const MAX_FILE: u64 = 5 * 1024 * 1024;

fn repository(checkout: &Checkout) -> io::Result<String> {
    let identity = fingerprint(&[&checkout.layout().common])?;
    Ok(format!("{:x}", Sha256::digest(identity)))
}

fn load(path: &Path) -> io::Result<Publications> {
    let name = Path::new(path.file_name().ok_or_else(invalid)?);
    let read = || {
        let dir = open_dir(path.parent().ok_or_else(invalid)?)?;
        let stamp = stat_beneath(&dir, name)?;
        if stamp.kind != Kind::File || stamp.len > MAX_FILE {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        open_beneath(&dir, name)?
            .take(MAX_FILE + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != stamp.len || bytes.len() < 32 || stat_beneath(&dir, name)? != stamp
        {
            return Err(invalid());
        }
        let (digest, content) = bytes.split_at(32);
        if Sha256::digest(content)[..] != *digest {
            return Err(invalid());
        }
        serde_json::from_slice(content).map_err(|_| invalid())
    };
    match read() {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(Publications::default()),
        result => result,
    }
}

impl Journal {
    pub(in crate::infrastructure) fn remember(
        &self,
        checkout: &Checkout,
        lost: Option<Vec<String>>,
    ) -> io::Result<()> {
        if lost.as_ref().is_some_and(Vec::is_empty) {
            return Ok(());
        }
        let _guard = self.lock()?;
        let path = self.path.with_extension("publications");
        let mut records = load(&path)?;
        records.record(repository(checkout)?, lost);
        let mut bytes = vec![0; 32];
        serde_json::to_writer(&mut bytes, &records).map_err(|_| invalid())?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        let digest = Sha256::digest(&bytes[32..]);
        bytes[..32].copy_from_slice(&digest);
        persist_bytes(&path, &bytes)?;
        Ok(())
    }

    pub(in crate::infrastructure) fn published(
        &self,
        checkout: &Checkout,
        kind: plan::Kind,
        plan: &plan::Plan,
    ) -> io::Result<bool> {
        // Only a linear replay lists local commits, parents first. An
        // interactive rewrite of an ancestor has relation Current.
        if kind != plan::Kind::Rebase || plan.relation == plan::Relation::FastForward {
            return Ok(false);
        }
        let Some(first) = plan.commits.first() else {
            return Ok(false);
        };
        let _guard = self.lock()?;
        Ok(load(&self.path.with_extension("publications"))?
            .published(&repository(checkout)?, &first.oid))
    }
}
