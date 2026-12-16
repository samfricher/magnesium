use crate::workspace::{Workspace, create_private_dir, restrict_private_path};
use rusqlite::{Connection, types::ValueRef};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
#[derive(Clone, Copy, Debug)]
pub(crate) enum ExportFormat {
    Dir,
    Zip,
}
pub(crate) struct ExportOptions {
    pub destination: PathBuf,
    pub format: ExportFormat,
    pub include_source_copies: bool,
    pub overwrite: bool,
}
enum CopyFailure {
    Unavailable(String),
    Source(crate::retrieval::ManifestError),
}
impl From<crate::retrieval::ManifestError> for CopyFailure {
    fn from(error: crate::retrieval::ManifestError) -> Self {
        Self::Source(error)
    }
}
impl From<crate::retrieval::DiscoveryError> for CopyFailure {
    fn from(error: crate::retrieval::DiscoveryError) -> Self {
        Self::Source(error.into())
    }
}

const EXPORT_MARKER_CONTENT: &[u8] = b"magnesium-export-v2\n";
const SERIALIZER: &str = "magnesium-export-v3";
const EARLIER_SERIALIZER: &str = "magnesium-export-v2";
const SCHEMA: &str = "magnesium-record/1";
const EARLIER_SCHEMA: &str = "learner-model/v2";

fn workspace(root: &Path) -> Result<Workspace, String> {
    Workspace::discover(root)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "workspace_not_initialized".into())
}
fn rows(conn: &Connection, table: &str) -> Result<Value, String> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT * FROM main.\"{}\"",
            table.replace('"', "\"\"")
        ))
        .map_err(|e| e.to_string())?;
    let names: Vec<String> = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let result = statement
        .query_map([], |row| {
            let mut object = serde_json::Map::new();
            for (i, name) in names.iter().enumerate() {
                let value = match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(v) => json!(v),
                    ValueRef::Real(v) => json!(v),
                    ValueRef::Text(v) => json!(String::from_utf8_lossy(v)),
                    ValueRef::Blob(_) => Value::Null,
                };
                object.insert(name.clone(), value);
            }
            Ok(Value::Object(object))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    Ok(json!(result))
}
fn tables(conn: &Connection) -> Result<Value, String> {
    let names: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .and_then(|mut statement| statement.query_map([], |r| r.get(0))?.collect())
        .map_err(|e| e.to_string())?;
    let mut data = serde_json::Map::new();
    for name in names {
        let found = rows(conn, &name)?;
        data.insert(name, found);
    }
    Ok(Value::Object(data))
}
fn names(data: &Value) -> Vec<&String> {
    data.as_object()
        .map(|tables| tables.keys().collect())
        .unwrap_or_default()
}
fn count(data: &Value, table: &str) -> usize {
    data[table].as_array().map_or(0, Vec::len)
}
fn struck_out(record: &Value) -> String {
    let mut standing = std::collections::BTreeMap::new();
    for strike in record["answer_strikes"].as_array().into_iter().flatten() {
        standing.insert(
            strike["answer_no"].as_i64(),
            strike["struck"].as_i64() == Some(1),
        );
    }
    match standing.values().filter(|struck| **struck).count() {
        0 => String::new(),
        n => format!(
            "{n} of them you struck out as not an answer, and they count for nothing: the last row of `answer_strikes` for an answer says which. "
        ),
    }
}
fn readable(record: &Value, map: &Value, captured: usize) -> String {
    let mut text = String::from(
        "# Magnesium export\n\nA private copy of this study folder's record and course map, as they stood when it was made. `learner.json` holds every row: `record` is the record of turns, tasks, answers and marks, `map` is the course map, and `captured` is what was typed and replied, word for word.\n\n",
    );
    text.push_str(&format!(
        "## Answers\n\n{} answers marked on the record, each a row of `answers` with its marks in `answer_items`. {}{} answers kept from before the record, each a row of `earlier_answers`: none of them counts as a pass. `magnesium attempts` lists both.\n\n",
        count(record, "answers"),
        struck_out(record),
        count(record, "earlier_answers"),
    ));
    text.push_str(&format!(
        "## Course map\n\n{} tests or goals, {} items and {} course files, in `targets`, `items` and `files`.\n\n",
        count(map, "targets"),
        count(map, "items"),
        count(map, "files"),
    ));
    text.push_str(&format!(
        "## Messages\n\n{captured} messages and replies kept word for word, in `captured`.\n\n"
    ));
    text.push_str(&format!(
        "## Not in this export\n\nAn earlier version of Magnesium kept its notes about the learner, its review list, its practice items and its lesson checkpoints in `{}/state.sqlite`. That file stays in the study folder, unchanged, and is not copied here. Its marked answers are here, as `earlier_answers`.\n\nThe standing requests for this folder are here, in `standing`. The ones for every study folder are kept once for this computer, in Magnesium's own folder, and are not copied here.\n",
        crate::workspace::CONTROL_DIR
    ));
    text
}
fn validate_export_directory(destination: &Path) -> Result<(), String> {
    let manifest = destination.join("manifest.json");
    let meta = fs::symlink_metadata(&manifest)
        .map_err(|_| "overwrite requires an existing Magnesium export directory")?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 1024 * 1024 {
        return Err("overwrite requires a bounded regular export manifest".into());
    }
    let manifest: Value = serde_json::from_slice(&fs::read(&manifest).map_err(|e| e.to_string())?)
        .map_err(|_| "overwrite requires an existing Magnesium export manifest")?;
    let this = manifest["schema"] == SCHEMA && manifest["serializer"] == SERIALIZER;
    let earlier =
        manifest["schema"] == EARLIER_SCHEMA && manifest["serializer"] == EARLIER_SERIALIZER;
    if !this && !earlier {
        return Err("overwrite requires an existing Magnesium export directory".into());
    }
    Ok(())
}

fn protect_previous_export(directory: &Path) -> Result<(), String> {
    use std::io::Write;
    validate_export_directory(directory)?;
    let marker = directory.join(crate::retrieval::EXPORT_BOUNDARY_MARKER);
    match fs::symlink_metadata(&marker) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => return Ok(()),
        Ok(_) => {
            return Err(
                "existing export marker must be a regular file, not a symlink or directory".into(),
            );
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&marker).map_err(|error| error.to_string())?;
    restrict_private_path(&marker).map_err(|error| error.to_string())?;
    file.write_all(EXPORT_MARKER_CONTENT)
        .map_err(|error| error.to_string())?;
    crate::workspace::sync_to_disk(&file).map_err(|error| error.to_string())
}

pub(crate) fn export_learner_data(root: &Path, options: &ExportOptions) -> Result<Value, String> {
    let cancellation = crate::retrieval::OperationCancellation::none();
    cancellation.check().map_err(|error| error.to_string())?;
    let w = workspace(root)?;
    let id = w.id().map_err(|e| e.to_string())?;
    if w.upgrade_needed()? {
        return Err(
            "this folder's record is from an earlier version: run magnesium init --upgrade-instructions first"
                .into(),
        );
    }
    let parent = options
        .destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).map_err(|e| e.to_string())?;
    let name = options
        .destination
        .file_name()
        .ok_or("invalid destination")?;
    let destination = parent.join(name);
    if destination.starts_with(w.control()) || w.root().starts_with(&destination) {
        return Err(format!(
            "export destination cannot be a workspace root, its ancestor, or inside {}",
            crate::workspace::CONTROL_DIR
        ));
    }
    let existing = match fs::symlink_metadata(&destination) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || (!metadata.is_file() && !metadata.is_dir()) {
                return Err("export destination must not be a symlink or special file".into());
            }
            if !options.overwrite {
                return Err("export destination exists".into());
            }
            if metadata.is_dir() {
                validate_export_directory(&destination)?;
            }
            true
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.to_string()),
    };
    cancellation.check().map_err(|error| error.to_string())?;
    let record = crate::record::exported(&w, tables)?.unwrap_or_else(|| json!({}));
    cancellation.check().map_err(|error| error.to_string())?;
    let map = crate::course_map::exported(&w, tables)?.unwrap_or_else(|| json!({}));
    cancellation.check().map_err(|error| error.to_string())?;
    let captured = crate::record::captured_log(&w)?;
    let readable = readable(&record, &map, captured.len());
    let listed = json!({"record": names(&record), "map": names(&map)});
    let mut references: Vec<Value> = map["files"].as_array().cloned().unwrap_or_default();
    references.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    let data = json!({"record": record, "map": map, "captured": captured});
    let mut files = vec![
        (
            crate::retrieval::EXPORT_BOUNDARY_MARKER.to_owned(),
            EXPORT_MARKER_CONTENT.to_vec(),
        ),
        (
            "learner.json".to_owned(),
            serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?,
        ),
        ("README.md".to_owned(), readable.into_bytes()),
    ];
    let mut source_coverage = Vec::new();
    let mut copied_paths = std::collections::BTreeSet::new();
    if options.include_source_copies {
        let mut seen = std::collections::BTreeSet::new();
        {
            for reference in &references {
                #[cfg(test)]
                crate::request::test_checkpoint("export_before_source_copy");
                cancellation.check().map_err(|error| error.to_string())?;
                let Some(path) = reference["path"].as_str() else {
                    continue;
                };
                if !seen.insert((
                    path.to_owned(),
                    reference["content_sha256"].as_str().map(str::to_owned),
                )) {
                    continue;
                }
                let relative = Path::new(path);
                if path.contains('\\')
                    || path.contains(':')
                    || relative.is_absolute()
                    || relative
                        .components()
                        .any(|c| !matches!(c, std::path::Component::Normal(_)))
                {
                    source_coverage.push(json!({"path":path,"status":"invalid_path"}));
                    continue;
                }
                let copy = (|| -> Result<Vec<u8>, CopyFailure> {
                    if crate::retrieval::source_relative_path_is_excluded(w.root(), relative)? {
                        return Err(CopyFailure::Unavailable("source_excluded".into()));
                    }
                    let mut check = |_: &Path| cancellation.check();
                    let opened =
                        crate::retrieval::open_workspace_source(w.root(), relative, &mut check)
                            .map_err(|error| match error {
                                crate::retrieval::ManifestError::Io { ref source, .. }
                                    if source.kind() == std::io::ErrorKind::NotFound =>
                                {
                                    CopyFailure::Unavailable("source_missing".into())
                                }
                                other => CopyFailure::Source(other),
                            })?;
                    if opened.metadata.len() > 16 * 1024 * 1024 {
                        return Err(CopyFailure::Unavailable("source_too_large".into()));
                    }
                    let bytes = crate::adapter::read_bounded_bytes(
                        opened.file,
                        &opened.path,
                        16 * 1024 * 1024,
                        &cancellation,
                    )?;
                    if bytes.len() > 16 * 1024 * 1024 {
                        return Err(CopyFailure::Unavailable("source_too_large".into()));
                    }
                    if crate::retrieval::text_sensitivity(relative, &bytes).is_some() {
                        return Err(CopyFailure::Unavailable("sensitive_source_content".into()));
                    }
                    use sha2::Digest;
                    let hash = sha2::Sha256::digest(&bytes)
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>();
                    if let Some(expected) = reference["content_sha256"].as_str()
                        && hash != expected
                    {
                        return Err(CopyFailure::Unavailable("source_changed".into()));
                    }
                    if bytes.starts_with(b"%PDF-")
                        || relative
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                    {
                        return crate::adapter::read_authorized_pdf(
                            w.root(),
                            path,
                            &hash,
                            &cancellation,
                        )
                        .map_err(|error| match error {
                            crate::adapter::PdfCopyError::Unavailable(reason) => {
                                CopyFailure::Unavailable(reason.into())
                            }
                            crate::adapter::PdfCopyError::Source(error) => {
                                CopyFailure::Source(error)
                            }
                        });
                    }
                    if std::str::from_utf8(&bytes).is_err() {
                        return Err(CopyFailure::Unavailable(
                            "source_encoding_not_supported".into(),
                        ));
                    }
                    if crate::retrieval::source_relative_path_is_excluded(w.root(), relative)? {
                        return Err(CopyFailure::Unavailable("source_excluded".into()));
                    }
                    cancellation.check()?;
                    Ok(bytes)
                })();
                match copy {
                    Ok(bytes) => {
                        cancellation.check().map_err(|error| error.to_string())?;
                        if copied_paths.insert(path.to_owned()){files.push((format!("sources/{path}"), bytes));}
                        source_coverage.push(json!({"path":path,"requested_hash":reference["content_sha256"],"status":"copied_current"}));
                    }
                    Err(CopyFailure::Source(error)) => return Err(error.to_string()),
                    Err(CopyFailure::Unavailable(error)) => source_coverage
                        .push(json!({"path":path,"requested_hash":reference["content_sha256"],"status":"unavailable","reason":error})),
                }
            }
        }
    }
    files.push(("manifest.json".into(),serde_json::to_vec_pretty(&json!({"schema":SCHEMA,"workspace_id":id,"serializer":SERIALIZER,"tables":listed,"source_coverage":source_coverage})).map_err(|e|e.to_string())?));
    let stage = parent.join(format!(
        ".magnesium-export-stage-{}",
        crate::workspace::os_random_hex(16).map_err(|e| e.to_string())?
    ));
    let publication = (|| -> Result<Option<PathBuf>, String> {
        cancellation.check().map_err(|error| error.to_string())?;
        match options.format {
            ExportFormat::Dir => {
                create_private_dir(&stage).map_err(|e| e.to_string())?;
                for (name, bytes) in &files {
                    #[cfg(test)]
                    crate::request::test_checkpoint("export_before_stage_write");
                    cancellation.check().map_err(|error| error.to_string())?;
                    crate::workspace::write_private_atomic(&stage.join(name), bytes)
                        .map_err(|e| e.to_string())?;
                }
            }
            ExportFormat::Zip => {
                use std::io::Write;
                let mut options = fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options.open(&stage).map_err(|e| e.to_string())?;
                restrict_private_path(&stage).map_err(|e| e.to_string())?;
                for chunk in build_zip(&files)?.chunks(64 * 1024) {
                    cancellation.check().map_err(|error| error.to_string())?;
                    file.write_all(chunk).map_err(|e| e.to_string())?;
                }
                crate::workspace::sync_to_disk(&file).map_err(|e| e.to_string())?;
            }
        }
        cancellation.check().map_err(|error| error.to_string())?;
        let backup = if existing {
            let backup = parent.join(format!(
                ".magnesium-export-previous-{}",
                crate::workspace::os_random_hex(16).map_err(|e| e.to_string())?
            ));
            let metadata = fs::symlink_metadata(&destination).map_err(|e| e.to_string())?;
            if metadata.file_type().is_symlink() {
                return Err("export destination changed to a symlink".into());
            }
            if metadata.is_dir() {
                protect_previous_export(&destination)?;
            }
            cancellation.check().map_err(|error| error.to_string())?;
            fs::rename(&destination, &backup).map_err(|e| e.to_string())?;
            Some(backup)
        } else {
            None
        };
        if !existing && fs::symlink_metadata(&destination).is_ok() {
            return Err("export destination appeared during preparation".into());
        }
        #[cfg(test)]
        crate::request::test_checkpoint("export_before_publication");
        let publish = cancellation
            .check()
            .map_err(std::io::Error::other)
            .and_then(|()| match options.format {
                ExportFormat::Dir => fs::rename(&stage, &destination),
                ExportFormat::Zip => {
                    fs::hard_link(&stage, &destination).and_then(|()| fs::remove_file(&stage))
                }
            });
        if let Err(error) = publish {
            if let Some(backup) = &backup
                && fs::symlink_metadata(&destination).is_err()
            {
                fs::rename(backup, &destination).map_err(|restore| {
                    format!(
                        "publication failed: {error}; previous export remains at {}: {restore}",
                        backup.display()
                    )
                })?;
            }
            return Err(error.to_string());
        }
        Ok(backup)
    })();
    if publication.is_err() {
        if stage.is_dir() {
            let _ = fs::remove_dir_all(&stage);
        } else {
            let _ = fs::remove_file(&stage);
        }
    }
    let previous_export_backup = publication?;
    Ok(
        json!({"schema":SCHEMA,"workspace_id":id,"destination":destination.to_string_lossy(),"previous_export_backup":previous_export_backup.as_ref().map(|p|p.to_string_lossy()),"format":match options.format{ExportFormat::Dir=>"dir",ExportFormat::Zip=>"zip"},"files":files.iter().map(|x|&x.0).collect::<Vec<_>>()}),
    )
}
pub(crate) fn run(
    destination: &Path,
    format: &str,
    include_source_copies: bool,
    overwrite: bool,
) -> ExitCode {
    let result = (|| {
        let root = std::env::current_dir().map_err(|e| e.to_string())?;
        let format = match format {
            "dir" => ExportFormat::Dir,
            "zip" => ExportFormat::Zip,
            _ => return Err("invalid export format".into()),
        };
        export_learner_data(
            &root,
            &ExportOptions {
                destination: destination.to_owned(),
                format,
                include_source_copies,
                overwrite,
            },
        )
    })();
    match result {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            ExitCode::FAILURE
        }
    }
}
fn build_zip(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    if files.len() > u16::MAX as usize {
        return Err("export exceeds ZIP32 file-count limit; use directory format".into());
    }
    let total = files
        .iter()
        .try_fold(22u64, |total, (name, bytes)| {
            total.checked_add(bytes.len() as u64 + name.len() as u64 * 2 + 76)
        })
        .ok_or("export size overflow")?;
    if total > u32::MAX as u64 {
        return Err("export exceeds ZIP32 size limit; use directory format".into());
    }
    let mut output = Vec::new();
    let mut central = Vec::new();
    let cancellation = crate::retrieval::OperationCancellation::none();
    for (relative, bytes) in files {
        cancellation.check().map_err(|error| error.to_string())?;
        let name = relative.as_bytes();
        if name.len() > u16::MAX as usize {
            return Err(format!("export path {} is too long for zip", relative));
        }
        let crc = crc32(bytes);
        let header_offset = output.len() as u32;
        write_u32(&mut output, 0x0403_4b50);
        write_u16(&mut output, 20);
        write_u16(&mut output, 1 << 11);
        write_u16(&mut output, 0);
        write_u16(&mut output, 0);
        write_u16(&mut output, 0);
        write_u32(&mut output, crc);
        write_u32(&mut output, bytes.len() as u32);
        write_u32(&mut output, bytes.len() as u32);
        write_u16(&mut output, name.len() as u16);
        write_u16(&mut output, 0);
        output.extend_from_slice(name);
        for chunk in bytes.chunks(64 * 1024) {
            cancellation.check().map_err(|error| error.to_string())?;
            output.extend_from_slice(chunk);
        }
        write_u32(&mut central, 0x0201_4b50);
        write_u16(&mut central, 20);
        write_u16(&mut central, 20);
        write_u16(&mut central, 1 << 11);
        write_u16(&mut central, 0);
        write_u16(&mut central, 0);
        write_u16(&mut central, 0);
        write_u32(&mut central, crc);
        write_u32(&mut central, bytes.len() as u32);
        write_u32(&mut central, bytes.len() as u32);
        write_u16(&mut central, name.len() as u16);
        write_u16(&mut central, 0);
        write_u16(&mut central, 0);
        write_u16(&mut central, 0);
        write_u16(&mut central, 0);
        write_u32(&mut central, 0);
        write_u32(&mut central, header_offset);
        central.extend_from_slice(name);
    }
    let central_offset = output.len() as u32;
    let central_len = central.len() as u32;
    output.extend_from_slice(&central);
    write_u32(&mut output, 0x0605_4b50);
    write_u16(&mut output, 0);
    write_u16(&mut output, 0);
    write_u16(&mut output, files.len() as u16);
    write_u16(&mut output, files.len() as u16);
    write_u32(&mut output, central_len);
    write_u32(&mut output, central_offset);
    write_u16(&mut output, 0);
    Ok(output)
}

fn write_u16(output: &mut Vec<u8>, value: u16) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn write_u32(output: &mut Vec<u8>, value: u32) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests;
