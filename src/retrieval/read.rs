use std::fs::{self, File, Metadata};
use std::io::Read;
use std::panic::catch_unwind;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::index::{Stamp, State};
use super::pdf::{self, Extracted};
use super::policy::{LeftOut, Policy, by_kind, is_pdf};
use super::secrets::has_secret;
use super::text::{Passage, cut, text_of};
use crate::workspace::hex;

pub(super) struct Reading {
    pub(super) stamp: Stamp,
    pub(super) state: State,
    pub(super) passages: Vec<Passage>,
}

pub(super) fn look_at(policy: &Policy, relative: &Path) -> Option<(State, Vec<Passage>)> {
    let metadata = fs::symlink_metadata(policy.root.join(relative)).ok();
    let size = metadata.as_ref().map_or(0, Metadata::len);
    let left_out = policy
        .exclusion(relative)
        .or_else(|| by_kind(relative, size));
    if let Some(reason) = left_out {
        return Some((State::LeftOut(reason), Vec::new()));
    }
    let read = read(policy, relative).filter(|_| metadata.is_some_and(|it| it.is_file()))?;
    Some((read.state, read.passages))
}

pub(super) fn read(policy: &Policy, relative: &Path) -> Option<Reading> {
    let path = policy.root.join(relative);
    let stamp = Stamp::of(&fs::symlink_metadata(&path).ok()?);
    let mut bytes = Vec::new();
    let opened = File::open(&path).and_then(|mut file| file.read_to_end(&mut bytes));
    let read = if opened.is_err() {
        Err(State::LeftOut(LeftOut::Unreadable))
    } else if fs::canonicalize(&path).ok()? != path {
        Err(State::LeftOut(LeftOut::Link))
    } else {
        catch_unwind(|| passages_in(relative, bytes)).unwrap_or_else(|_| {
            let why = "the reader for this kind of file failed on it";
            Err(State::Failed(why.to_owned()))
        })
    };
    let (state, passages) = match read {
        Ok((sha256, passages)) => (State::Read { sha256 }, passages),
        Err(state) => (state, Vec::new()),
    };
    (state != State::Waiting).then_some(Reading {
        stamp,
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
