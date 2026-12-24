//! Portable document containers as single documents
//! (`docs/design/workspace.md#portable-document-containers`,
//! `docs/design/document.md#directory-archive-containers`).
//!
//! The container formats belong to `sumi-workspace`, which this crate may
//! not depend on (`docs/architecture.md#workspace-and-persistence`); the
//! application hands the format operations in through [`ContainerIo`] and
//! enables them with [`Persistence::with_containers`]. Everything else — the
//! session, atomic body writes, baselines and temporary-resource tracking —
//! stays here.
//!
//! - **Open**: the session's document path is the container itself; the
//!   text is the body member (`text.md`, …). A `.textpack` is extracted into
//!   a [`TempRegistry`] job directory under the application temporary
//!   directory; every path the extraction creates is recorded before it is
//!   written, and the job is finished when the last session clone holding it
//!   is dropped.
//! - **Save**: the body member is written atomically (same-folder temporary
//!   copy, `sync_all`, replace, read-back); then `info.json` is ensured and
//!   `assets/` files the body no longer references are backed up and
//!   removed. A `.textpack` is then recompressed over the archive with an
//!   atomic replace.
//! - **Baselines**: a `.textbundle` session's baseline is the body member;
//!   disk checks and guarded writes compare the body. A `.textpack` session's
//!   baseline is the archive as last read or written; it is recorded only,
//!   because `.textpack` does not take part in external-modification
//!   detection — its disk check always reports "unchanged".
//! - **References**: [`referenced_attachments`] collects the body's relative
//!   targets (images, links, link definitions and `src` / `href` attributes
//!   of raw HTML).

use crate::baseline::DiskBaseline;
use crate::error::PersistError;
use crate::fs::FileSystem;
use crate::load::{LoadOptions, load_file};
use crate::save::{Persistence, Session};
use crate::temp::{TempJob, TempKind, TempRegistry};
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use sumi_document::{Document, DocumentId, EditSettings};
use sumi_syntax::InlineKind;

/// Metadata member written by [`ContainerIo::ensure_info`] (recorded as a
/// temporary resource of a `.textpack` before it may be created).
const INFO_MEMBER: &str = "info.json";

/// Kind of portable container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerFormat {
    /// `.textbundle` directory.
    TextBundle,
    /// `.textpack` ZIP archive.
    TextPack,
}

/// A container operation failure reported by a [`ContainerIo`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ContainerError {
    /// Affected path.
    pub path: PathBuf,
    /// Stable error code of the format layer.
    pub code: &'static str,
    /// Diagnostic message (no document text).
    pub message: String,
}

/// A `.textpack` extracted into a working directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnpackedPack {
    /// Directory the archive was extracted into.
    pub extract_dir: PathBuf,
    /// Bundle root inside `extract_dir` (attachments resolve here).
    pub bundle_root: PathBuf,
    /// Body member.
    pub body: PathBuf,
    /// Name of a single wrapping `*.textbundle` folder, kept on repack.
    pub wrapper: Option<String>,
}

/// Container format operations supplied by the application.
pub trait ContainerIo: Send + Sync {
    /// The container format named by `path`'s extension (no I/O; whether a
    /// `.textbundle` really is a directory is checked by the caller).
    fn format_of(&self, path: &Path) -> Option<ContainerFormat>;
    /// Body member of the bundle directory `root`.
    fn find_body(&self, root: &Path) -> Result<PathBuf, ContainerError>;
    /// Creates a new bundle directory at `root` (which must not exist) with
    /// `info.json`, an empty `text.md` and `assets/`; returns the body path.
    fn create_bundle(&self, root: &Path) -> Result<PathBuf, ContainerError>;
    /// Validated members of the archive as `(relative path, is directory)`,
    /// without extracting anything.
    fn pack_members(&self, pack: &Path) -> Result<Vec<(PathBuf, bool)>, ContainerError>;
    /// Extracts the archive into `dir`, rejecting unsafe member paths.
    fn extract_pack(&self, pack: &Path, dir: &Path) -> Result<UnpackedPack, ContainerError>;
    /// Writes a default `info.json` when it is missing or unreadable; keeps
    /// every key of an existing one.
    fn ensure_info(&self, root: &Path) -> Result<(), ContainerError>;
    /// Backs up into `backup_dir`, then removes, the files under `assets/`
    /// of `root` that are not in `referenced` (paths relative to `root`).
    /// Returns the removed relative paths.
    fn remove_unreferenced(
        &self,
        root: &Path,
        referenced: &[PathBuf],
        backup_dir: &Path,
    ) -> Result<Vec<PathBuf>, ContainerError>;
    /// Recompresses `unpacked` and atomically replaces the archive `pack`.
    fn repack(&self, pack: &Path, unpacked: &UnpackedPack) -> Result<(), ContainerError>;
}

/// What [`Persistence::with_containers`] needs to open and save containers.
#[derive(Clone)]
pub struct ContainerSupport {
    /// Format operations.
    pub io: Arc<dyn ContainerIo>,
    /// Registry of the application temporary directory (`.textpack`
    /// extraction).
    pub temp: Arc<TempRegistry>,
    /// Folder receiving backups of removed attachments, one sub-folder per
    /// container and save.
    pub backup_dir: PathBuf,
}

impl fmt::Debug for ContainerSupport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContainerSupport")
            .field("temp", &self.temp.root())
            .field("backup_dir", &self.backup_dir)
            .finish_non_exhaustive()
    }
}

/// Ownership of a `.textpack` working directory: the temporary job is
/// finished (its recorded resources removed) when the last session clone
/// holding it is dropped.
#[derive(Debug)]
struct TempLease {
    registry: Arc<TempRegistry>,
    job: TempJob,
}

impl TempLease {
    fn new(registry: &Arc<TempRegistry>) -> Self {
        Self {
            registry: Arc::clone(registry),
            job: registry.begin_job(),
        }
    }

    /// Records the absolute `path` (inside the registry root) before it is
    /// created.
    fn record(&self, path: &Path, kind: TempKind) -> Result<(), PersistError> {
        let rel = path.strip_prefix(self.registry.root()).map_err(|_| {
            PersistError::io(
                path,
                io::Error::new(io::ErrorKind::InvalidInput, "outside the temporary root"),
                None,
            )
        })?;
        self.registry.register(self.job, rel, kind).map(drop)
    }

    /// Records `rel` (relative to `base`) and all its ancestors below `base`.
    fn record_tree(&self, base: &Path, rel: &Path, kind: TempKind) -> Result<(), PersistError> {
        let mut acc = base.to_path_buf();
        let parts: Vec<_> = rel.components().collect();
        for (i, part) in parts.iter().enumerate() {
            acc.push(part);
            let k = if i + 1 == parts.len() {
                kind
            } else {
                TempKind::Dir
            };
            self.record(&acc, k)?;
        }
        Ok(())
    }
}

impl Drop for TempLease {
    fn drop(&mut self) {
        let _ = self.registry.finish(self.job);
    }
}

#[derive(Debug, Clone)]
struct PackState {
    unpacked: UnpackedPack,
    lease: Arc<TempLease>,
}

impl PartialEq for PackState {
    fn eq(&self, other: &Self) -> bool {
        self.unpacked == other.unpacked && self.lease.job == other.lease.job
    }
}

impl Eq for PackState {}

/// Where an open container keeps its members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerBinding {
    format: ContainerFormat,
    root: PathBuf,
    body: PathBuf,
    pack: Option<PackState>,
}

impl ContainerBinding {
    /// Container format.
    #[must_use]
    pub fn format(&self) -> ContainerFormat {
        self.format
    }

    /// Bundle root: the `.textbundle` directory, or the extracted bundle of
    /// a `.textpack`. Relative attachments resolve against it.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The body member actually read and written.
    #[must_use]
    pub fn body(&self) -> &Path {
        &self.body
    }

    /// The temporary job owning a `.textpack` working directory.
    #[must_use]
    pub fn temp_job(&self) -> Option<TempJob> {
        self.pack.as_ref().map(|p| p.lease.job)
    }
}

impl Session {
    /// The open container, when the document is a `.textbundle` /
    /// `.textpack`.
    #[must_use]
    pub fn container(&self) -> Option<&ContainerBinding> {
        self.container.as_ref()
    }

    /// The document's file (or container) was moved or renamed on disk by
    /// this application: later saves go to `to`. A `.textbundle` keeps its
    /// members inside, so its body follows; a `.textpack` keeps working in
    /// its temporary directory.
    pub fn relocate(&mut self, to: PathBuf) {
        if let Some(c) = &mut self.container
            && c.pack.is_none()
            && let Ok(member) = c.body.strip_prefix(&c.root)
        {
            c.body = to.join(member);
            c.root.clone_from(&to);
        }
        self.document.set_path(Some(to));
    }

    /// Directory relative attachments resolve against: the container root
    /// for a container, else the document's folder (`None` while untitled).
    #[must_use]
    pub fn resource_root(&self) -> Option<&Path> {
        match &self.container {
            Some(c) => Some(&c.root),
            None => self.document.path().and_then(|p| p.parent()),
        }
    }

    /// The file whose bytes the document text comes from: the body member
    /// of a container, else the document path.
    #[must_use]
    pub fn text_source(&self) -> Option<&Path> {
        match &self.container {
            Some(c) => Some(&c.body),
            None => self.document.path().map(PathBuf::as_path),
        }
    }
}

/// Relative attachment targets of the document body: image and link
/// destinations, link reference definitions, and the `src` / `href`
/// attribute values of raw HTML (a plain text scan). URLs with a scheme,
/// fragment-only links and absolute paths are skipped; `?query` and
/// `#fragment` suffixes are cut and `%XX` escapes decoded.
#[must_use]
pub fn referenced_attachments(doc: &Document) -> Vec<PathBuf> {
    let text = doc.text();
    let tree = doc.tree();
    let index = sumi_text::ScalarIndex::new(text);
    let mut dests: Vec<String> = Vec::new();
    for i in 0..tree.blocks().len() {
        for token in sumi_syntax::block_inlines(tree, i, text, &index, &doc.settings().parse) {
            match token.kind {
                InlineKind::Image { dest, .. } | InlineKind::Link { dest, .. } => dests.push(dest),
                _ => {}
            }
        }
    }
    dests.extend(tree.link_definitions().values().map(|d| d.dest.clone()));
    dests.extend(html_attribute_values(text));
    let mut seen = HashSet::new();
    dests
        .iter()
        .filter_map(|d| relative_target(d))
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

/// Values of `src=` / `href=` attributes anywhere in `text`.
fn html_attribute_values(text: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    for attr in ["src", "href"] {
        let mut from = 0;
        while let Some(found) = lower[from..].find(attr) {
            let start = from + found;
            from = start + attr.len();
            let preceded = lower[..start]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
            let rest = lower[from..].trim_start();
            if !preceded || !rest.starts_with('=') {
                continue;
            }
            let value_at = text.len() - rest.len() + 1;
            let value = text[value_at..].trim_start();
            let (quote, body) = match value.chars().next() {
                Some(q @ ('"' | '\'')) => (Some(q), &value[1..]),
                _ => (None, value),
            };
            let end = match quote {
                Some(q) => body.find(q),
                None => body.find(|c: char| c.is_whitespace() || c == '>'),
            }
            .unwrap_or(body.len());
            out.push(body[..end].to_owned());
        }
    }
    out
}

/// A destination as a path relative to the container root, if it is one.
fn relative_target(dest: &str) -> Option<PathBuf> {
    let dest = dest.trim();
    let dest = dest
        .strip_prefix('<')
        .and_then(|d| d.strip_suffix('>'))
        .unwrap_or(dest);
    let cut = dest.find(['?', '#']).unwrap_or(dest.len());
    let dest = &dest[..cut];
    if dest.is_empty() || dest.starts_with(['/', '\\']) {
        return None;
    }
    // `scheme:` (http:, data:, mailto:, file:, C:) is not a relative path.
    if let Some(colon) = dest.find(':') {
        let scheme = &dest[..colon];
        if !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return None;
        }
    }
    let path = PathBuf::from(percent_decode(dest));
    (!path.is_absolute()).then_some(path)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).and_then(|b| (*b as char).to_digit(16)),
                bytes.get(i + 2).and_then(|b| (*b as char).to_digit(16)),
            )
        {
            // Two hex digits always fit in a byte.
            out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'%'));
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `rel` with only normal components (no `..`, root or prefix).
fn contained(rel: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in rel.components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

fn container_err(e: ContainerError) -> PersistError {
    PersistError::Container(e)
}

impl<F: FileSystem> Persistence<F> {
    /// Enables `.textbundle` / `.textpack` documents
    /// (`docs/design/product.md#first-launch-default-settings`: on, no UI
    /// switch). Without it containers are not recognized.
    #[must_use]
    pub fn with_containers(mut self, support: ContainerSupport) -> Self {
        self.containers = Some(support);
        self
    }

    /// The container format of the existing entry at `path` (a
    /// `.textbundle` directory or a `.textpack` file), when containers are
    /// enabled.
    pub fn container_format(&self, path: &Path) -> Option<ContainerFormat> {
        let support = self.containers.as_ref()?;
        let format = support.io.format_of(path)?;
        let is_dir = self.fs.stat(path).ok()?.is_dir;
        (is_dir == (format == ContainerFormat::TextBundle)).then_some(format)
    }

    /// Opens a container whose format was already detected.
    pub(crate) fn open_container(
        &self,
        id: DocumentId,
        path: &Path,
        format: ContainerFormat,
        options: &LoadOptions,
        settings: EditSettings,
    ) -> Result<(Session, Vec<crate::LoadWarning>), PersistError> {
        let support = self.containers.as_ref().ok_or(PersistError::NoPath)?;
        let canonical = self
            .fs
            .canonicalize(path)
            .map_err(|e| PersistError::io(path, e, None))?;
        let (binding, archive) = match format {
            ContainerFormat::TextBundle => {
                let body = support.io.find_body(&canonical).map_err(container_err)?;
                let binding = ContainerBinding {
                    format,
                    root: canonical.clone(),
                    body,
                    pack: None,
                };
                (binding, None)
            }
            ContainerFormat::TextPack => {
                let lease = Arc::new(TempLease::new(&support.temp));
                let unpacked = self.extract(support, &lease, &canonical)?;
                let stat = self
                    .fs
                    .stat(&canonical)
                    .map_err(|e| PersistError::io(&canonical, e, None))?;
                let bytes = self
                    .fs
                    .read(&canonical)
                    .map_err(|e| PersistError::io(&canonical, e, None))?;
                let baseline = DiskBaseline::new(&bytes, Some(&stat));
                let binding = ContainerBinding {
                    format,
                    root: unpacked.bundle_root.clone(),
                    body: unpacked.body.clone(),
                    pack: Some(PackState { unpacked, lease }),
                };
                (binding, Some((baseline, stat.read_only)))
            }
        };
        let mut loaded = load_file(&self.fs, &binding.body, options)?;
        loaded.info.canonical_path = Some(canonical);
        if let Some((baseline, read_only)) = archive {
            loaded.baseline = baseline;
            loaded.info.read_only = read_only;
        }
        let warnings = std::mem::take(&mut loaded.warnings);
        let mut session = Session::from_loaded(id, loaded, settings);
        session.container = Some(binding);
        Ok((session, warnings))
    }

    /// Extracts `pack` into a new job directory, recording every path first.
    fn extract(
        &self,
        support: &ContainerSupport,
        lease: &TempLease,
        pack: &Path,
    ) -> Result<UnpackedPack, PersistError> {
        let dir = support
            .temp
            .root()
            .join(format!("textpack-{}-{}", lease.job.launch, lease.job.id));
        lease.record(&dir, TempKind::Dir)?;
        let members = support.io.pack_members(pack).map_err(container_err)?;
        for (rel, is_dir) in &members {
            let Some(rel) = contained(rel) else { continue };
            let kind = if *is_dir {
                TempKind::Dir
            } else {
                TempKind::File
            };
            lease.record_tree(&dir, &rel, kind)?;
        }
        support.io.extract_pack(pack, &dir).map_err(container_err)
    }

    /// Writes a container save job: body member, `info.json`, attachment
    /// cleanup and, for `.textpack`, the repack.
    pub(crate) fn write_container(
        &self,
        job: &crate::SaveJob,
        binding: &ContainerBinding,
        expected: Option<&DiskBaseline>,
    ) -> Result<crate::SaveReceipt, PersistError> {
        let support = self.containers.as_ref().ok_or(PersistError::NoPath)?;
        let mut body_job = job.clone();
        body_job.target = binding.body.clone();
        body_job.container = None;
        // `.textpack` does not take part in external-modification checks.
        let guard = if binding.pack.is_some() {
            None
        } else {
            expected
        };
        let body_receipt = self.write_inner(&body_job, guard)?;
        if let Some(pack) = &binding.pack {
            pack.lease
                .record(&binding.root.join(INFO_MEMBER), TempKind::File)?;
        }
        support
            .io
            .ensure_info(&binding.root)
            .map_err(container_err)?;
        support
            .io
            .remove_unreferenced(
                &binding.root,
                &job.references,
                &backup_dir(&support.backup_dir, &job.target),
            )
            .map_err(container_err)?;
        let baseline = match &binding.pack {
            None => body_receipt.baseline,
            Some(pack) => {
                support
                    .io
                    .repack(&job.target, &pack.unpacked)
                    .map_err(container_err)?;
                let bytes = self
                    .fs
                    .read(&job.target)
                    .map_err(|e| PersistError::io(&job.target, e, None))?;
                let stat = self.fs.stat(&job.target).ok();
                DiskBaseline::new(&bytes, stat.as_ref())
            }
        };
        Ok(crate::SaveReceipt {
            path: job.target.clone(),
            baseline,
            container: Some(binding.clone()),
            ..body_receipt
        })
    }

    /// The container format of a Save As target (an existing entry must
    /// have the matching kind).
    pub(crate) fn target_container_format(&self, target: &Path) -> Option<ContainerFormat> {
        let support = self.containers.as_ref()?;
        let format = support.io.format_of(target)?;
        match self.fs.stat(target) {
            Ok(stat) => (stat.is_dir == (format == ContainerFormat::TextBundle)).then_some(format),
            Err(_) => Some(format),
        }
    }

    /// Prepares a Save As target container and copies the attachments the
    /// body references (relative, inside `source_root`) into it.
    pub(crate) fn prepare_container_target(
        &self,
        source_root: Option<&Path>,
        references: &[PathBuf],
        target: &Path,
        format: ContainerFormat,
    ) -> Result<ContainerBinding, PersistError> {
        let support = self.containers.as_ref().ok_or(PersistError::NoPath)?;
        match format {
            ContainerFormat::TextBundle => {
                let body = if self.fs.stat(target).is_ok() {
                    support
                        .io
                        .find_body(target)
                        .unwrap_or_else(|_| target.join("text.md"))
                } else {
                    support.io.create_bundle(target).map_err(container_err)?
                };
                copy_references(source_root, references, target, None)?;
                Ok(ContainerBinding {
                    format,
                    root: target.to_path_buf(),
                    body,
                    pack: None,
                })
            }
            ContainerFormat::TextPack => {
                let lease = Arc::new(TempLease::new(&support.temp));
                let dir = support
                    .temp
                    .root()
                    .join(format!("textpack-{}-{}", lease.job.launch, lease.job.id));
                lease.record(&dir, TempKind::Dir)?;
                lease.record(&dir.join(INFO_MEMBER), TempKind::File)?;
                lease.record(&dir.join("assets"), TempKind::Dir)?;
                lease.record(&dir.join("text.md"), TempKind::File)?;
                let body = support.io.create_bundle(&dir).map_err(container_err)?;
                lease.record(&body, TempKind::File)?;
                copy_references(source_root, references, &dir, Some(&lease))?;
                let unpacked = UnpackedPack {
                    extract_dir: dir.clone(),
                    bundle_root: dir.clone(),
                    body: body.clone(),
                    wrapper: None,
                };
                Ok(ContainerBinding {
                    format,
                    root: dir,
                    body,
                    pack: Some(PackState { unpacked, lease }),
                })
            }
        }
    }
}

/// Copies each existing relative reference from `source_root` to the same
/// relative path under `dest_root`, never overwriting.
fn copy_references(
    source_root: Option<&Path>,
    references: &[PathBuf],
    dest_root: &Path,
    lease: Option<&TempLease>,
) -> Result<(), PersistError> {
    let Some(source_root) = source_root else {
        return Ok(());
    };
    for rel in references.iter().filter_map(|r| contained(r)) {
        let from = source_root.join(&rel);
        let to = dest_root.join(&rel);
        if !from.is_file() || to.exists() {
            continue;
        }
        if let Some(lease) = lease {
            lease.record_tree(dest_root, &rel, TempKind::File)?;
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| PersistError::io(parent, e, None))?;
        }
        fs::copy(&from, &to).map_err(|e| PersistError::io(&to, e, None))?;
    }
    Ok(())
}

/// `<backup root>/<container name>/<unix ms>` for one save.
fn backup_dir(root: &Path, container: &Path) -> PathBuf {
    let name = container
        .file_name()
        .map_or_else(|| "container".into(), |n| n.to_string_lossy().into_owned());
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    root.join(name).join(stamp.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sumi_text::FileFormat;

    fn doc(text: &str) -> Document {
        Document::new(
            DocumentId(1),
            text,
            FileFormat::default(),
            EditSettings::default(),
        )
    }

    #[test]
    fn collects_relative_targets() {
        let d = doc(concat!(
            "![a](assets/a.png) ![b](<./assets/b c.png> \"t\")\n\n",
            "[c](assets/c.pdf#page=2) [web](https://x.y/z.png) [top](#h)\n\n",
            "![d][ref]\n\n[ref]: assets/d%20e.png\n\n",
            "<img src=\"assets/e.png\" alt=x> <a href='assets/f.txt'>f</a>\n\n",
            "![abs](/root/g.png) ![data](data:image/png;base64,AA==)\n",
        ));
        let mut got = referenced_attachments(&d);
        got.sort();
        let mut want: Vec<PathBuf> = [
            "assets/a.png",
            "./assets/b c.png",
            "assets/c.pdf",
            "assets/d e.png",
            "assets/e.png",
            "assets/f.txt",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        want.sort();
        assert_eq!(got, want);
    }

    #[test]
    fn relative_target_rules() {
        assert_eq!(relative_target("C:/x.png"), None);
        assert_eq!(relative_target("mailto:a@b"), None);
        assert_eq!(relative_target("a%2"), Some(PathBuf::from("a%2")));
        assert_eq!(contained(Path::new("../x")), None);
        assert_eq!(
            contained(Path::new("./assets/x")),
            Some(PathBuf::from("assets/x"))
        );
    }
}
