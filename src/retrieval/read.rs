use std::fs::{self, Metadata};
use std::panic::catch_unwind;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::index::{Stamp, State};
use super::pdf::{self, Extracted};
use super::policy::{LeftOut, Policy, by_kind, is_pdf};
use super::secrets::has_secret;
use super::text::{Passage, cut, text_of};
use crate::workspace::{hex, reject_symlink_components};

pub(super) struct Reading {
    pub(super) stamp: Stamp,
    pub(super) state: State,
    pub(super) passages: Vec<Passage>,
}

pub(super) fn look_at(policy: &Policy, relative: &Path) -> Option<(State, Vec<Passage>)> {
    if let Some(reason) = policy.exclusion(relative) {
        return Some((State::LeftOut(reason), Vec::new()));
    }
    let read = read(policy, relative)?;
    Some((read.state, read.passages))
}

pub(super) fn read(policy: &Policy, relative: &Path) -> Option<Reading> {
    let path = policy.root.join(relative);
    let metadata = fs::symlink_metadata(&path).ok().filter(Metadata::is_file)?;
    let bytes = match by_kind(relative, metadata.len()) {
        Some(reason) => Err(reason),
        None => fs::read(&path).or(Err(LeftOut::Unreadable)),
    };
    let read = match bytes {
        Err(reason) => Err(State::LeftOut(reason)),
        Ok(_) if reject_symlink_components(&path, &policy.root).is_err() => {
            Err(State::LeftOut(LeftOut::Link))
        }
        Ok(bytes) => catch_unwind(|| passages_in(relative, bytes)).unwrap_or_else(|_| {
            let why = "the reader for this kind of file failed on it";
            Err(State::Failed(why.to_owned()))
        }),
    };
    let (state, passages) = match read {
        Ok((sha256, passages)) => (State::Read { sha256 }, passages),
        Err(state) => (state, Vec::new()),
    };
    Some(Reading {
        stamp: Stamp::of(&metadata),
        state,
        passages,
    })
}

fn passages_in(relative: &Path, bytes: Vec<u8>) -> Result<(String, Vec<Passage>), State> {
    let sha256 = hex(&Sha256::digest(&bytes));
    let (text, passages) = if is_pdf(relative) {
        match pdf::extract(&bytes) {
            Extracted::Pages(pages) => (String::new(), pages),
            Extracted::Failed(why) => return Err(State::Failed(why)),
            Extracted::NotStarted => return Err(State::Waiting),
        }
    } else {
        let text = text_of(relative, bytes).ok_or(State::LeftOut(LeftOut::Unsupported))?;
        let passages = cut(relative, &text);
        (text, passages)
    };
    if has_secret(relative, &text, &passages) {
        return Err(State::LeftOut(LeftOut::SecretText));
    }
    Ok((sha256, passages))
}
