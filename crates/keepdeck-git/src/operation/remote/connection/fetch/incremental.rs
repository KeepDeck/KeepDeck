//! The transport is finished. Walk the approved history in isolation, then
//! use local plumbing to reuse objects, including those below a merge.
use super::super::objects::{self, LocalObjects, Pack, OBJECTS};
use super::{pack, Error, Prepared};
use crate::{checkout::Checkout, operation, trusted};
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use Error::*;

pub(super) struct Imported {
    pub(super) keep: Option<pack::Keep>,
    local: LocalObjects,
    required: Vec<u8>,
}

impl Prepared {
    fn required(&self, mut tips: BTreeSet<&str>, deadline: Instant) -> Result<Vec<u8>, Error> {
        let width = self.contact.width;
        let mut input = Vec::new();
        for tip in &tips {
            operation::oid(tip.as_bytes(), width).ok_or(Unsupported)?;
            input.extend_from_slice(tip.as_bytes());
            input.push(b'\n');
        }
        let mut walk = self.scratch.git();
        walk.args(["rev-list", "--objects", "--no-object-names", "--stdin"]);
        let ids = trusted::run_until(
            walk,
            objects::input(&input)?,
            OBJECTS * (width + 1),
            &AtomicBool::new(false),
            deadline,
        )?;
        for row in ids.split_inclusive(|&b| b == b'\n') {
            let oid = operation::oid(row.strip_suffix(b"\n").ok_or(Failed)?, width).ok_or(Failed)?;
            tips.remove(oid.as_str());
        }
        if !tips.is_empty() {
            return Err(Failed);
        }
        Ok(ids)
    }

    pub(super) fn import(
        &self,
        checkout: &Checkout,
        deadline: Instant,
    ) -> Result<Option<Imported>, Error> {
        let tips: BTreeSet<_> = self
            .changes
            .iter()
            .filter_map(|row| row.new.as_deref())
            .collect();
        if tips.is_empty() {
            return Ok(None);
        }
        let mut imported = Imported {
            keep: None,
            local: LocalObjects::open(checkout)?,
            required: self.required(tips, deadline)?,
        };
        let missing = imported.missing(self, checkout, deadline)?;
        if !missing.is_empty() {
            let (staging, hash) = objects::stage(
                &self.scratch,
                Pack::Missing(&missing, &imported.local),
                self.contact.width,
                &AtomicBool::new(false),
                deadline,
            )?;
            if imported.missing(self, checkout, deadline)? != missing {
                return Err(Changed);
            }
            imported.keep = Some(pack::install(checkout, &staging, &hash, deadline)?);
        }
        Ok(Some(imported))
    }
}

impl Imported {
    // Ask for sizes so Git has to read object headers. In particular,
    // a known commit says nothing about whether its tree is still here.
    fn missing(
        &self,
        plan: &Prepared,
        checkout: &Checkout,
        deadline: Instant,
    ) -> Result<Vec<u8>, Error> {
        self.local.verify(checkout)?;
        let mut git = plan.scratch.git();
        git.env("GIT_OBJECT_DIRECTORY", &self.local.path).args([
            "-c",
            "core.commitGraph=false",
            "cat-file",
            "--batch-check=%(objectname) %(objectsize)",
        ]);
        let raw = trusted::run_until(
            git,
            objects::input(&self.required)?,
            OBJECTS * (plan.contact.width + 22),
            &AtomicBool::new(false),
            deadline,
        )?;
        self.local.verify(checkout)?;
        let mut replies = raw.split_inclusive(|&b| b == b'\n');
        let mut missing = Vec::new();
        for row in self.required.split_inclusive(|&b| b == b'\n') {
            let id = row.strip_suffix(b"\n").ok_or(Failed)?;
            let size = replies
                .next()
                .and_then(|line| line.strip_prefix(id))
                .and_then(|rest| rest.strip_prefix(b" "))
                .and_then(|rest| rest.strip_suffix(b"\n"))
                .ok_or(Failed)?;
            if size == b"missing" {
                missing.extend_from_slice(row);
            } else if size.is_empty() || !size.iter().all(u8::is_ascii_digit) {
                return Err(Failed);
            }
        }
        if replies.next().is_some() {
            return Err(Failed);
        }
        Ok(missing)
    }

    pub(super) fn verify(
        &self,
        plan: &Prepared,
        checkout: &Checkout,
        deadline: Instant,
    ) -> Result<(), Error> {
        if !self.missing(plan, checkout, deadline)?.is_empty() {
            return Err(Changed);
        }
        Ok(())
    }
}
