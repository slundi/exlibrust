//! Duplicate scan on a connection of its own (it opens every grouped file,
//! so browsing goes on meanwhile), and the merges and dismissals the panel
//! asks for.

use std::path::Path;

use anyhow::{Context, Result};
use exlibrust_core::{Library, Limits, MergeOthers, RemoveFiles};
use tokio::sync::mpsc::UnboundedSender;

use super::{Message, Request, Response, ScanStage, send};

/// Computes the content signatures the library lacks, then finds the
/// groups of duplicates, reporting the progress of both stages.
pub(super) fn scan(
    root: &Path,
    limits: Limits,
    messages: &UnboundedSender<Message>,
) -> Result<Response> {
    let mut library = Library::open(root)
        .with_context(|| format!("cannot open the library {}", root.display()))?;
    let progress = |stage| {
        move |done, total| {
            send(messages, Response::ScanProgress { stage, done, total });
        }
    };
    let signed = library
        .update_signatures(limits, &progress(ScanStage::Signatures))
        .context("cannot compute the content signatures")?;
    if signed > 0 {
        log::info!("content signatures computed for {signed} books");
    }
    let groups = library
        .find_duplicates(limits, &progress(ScanStage::Rating))
        .context("cannot look for duplicates")?;
    Ok(Response::Duplicates(groups))
}

/// Runs a merge or dismissal request on the shared library.
pub(super) fn handle(library: &mut Library, request: Request) -> Result<Response> {
    Ok(match request {
        Request::PlanMerge { keep, others } => {
            let action = MergeOthers::Remove(RemoveFiles::Keep);
            Response::MergePlan(Box::new(library.plan_merge(keep, &others, action)?))
        }
        Request::Merge {
            keep,
            others,
            action,
        } => {
            let plan = library.merge_books(keep, &others, action)?;
            log::info!("merged books {others:?} into book {keep} ({action:?})");
            Response::Merged(Box::new(plan))
        }
        Request::DismissDuplicates(ids) => {
            library.dismiss_duplicates(&ids)?;
            Response::Dismissed(ids)
        }
        other => anyhow::bail!("not a duplicate request: {other:?}"),
    })
}
