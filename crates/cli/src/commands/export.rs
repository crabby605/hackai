use crate::{api, evidence_export, state};
use std::{io, path::Path};

pub fn cmd_export(repo: &Path, preview: bool, upload: bool) -> io::Result<()> {
    if !preview {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "export requires --preview; it never uploads without showing its redacted summary",
        ));
    }
    let root = state::root(repo)?;
    let bundles = evidence_export::build(&root, &Default::default())?;
    println!("Redacted evidence preview · {} bundle(s)", bundles.len());
    for bundle in &bundles {
        let sources = bundle
            .source_counts
            .iter()
            .map(|(source, count)| format!("{source}={count}"))
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "  {} · {} events · {}",
            bundle.value["bundle_id"], bundle.event_count, sources
        );
    }
    println!(
        "Contains derived timestamps, hashed identifiers, event kinds, buckets, and reason codes."
    );
    if upload {
        let (server_url, token) = api::resolve_credentials(&root)?;
        for bundle in bundles {
            let response = api::upload_evidence_bundle(&server_url, &token, bundle.value)?;
            println!("Uploaded redacted evidence bundle: {response}");
        }
    } else {
        println!("Preview only. Re-run with --preview --upload to opt in to upload.");
    }
    state::audit(
        &root,
        if upload {
            "export-upload"
        } else {
            "export-preview"
        },
    )?;
    Ok(())
}
