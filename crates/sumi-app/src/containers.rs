//! `.textbundle` / `.textpack` support: the `sumi-workspace` container
//! formats handed to `sumi-persist` through its [`ContainerIo`] trait
//! (`docs/architecture.md#workspace-and-persistence`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use sumi_config::AppDirs;
use sumi_persist::{
    ContainerError, ContainerFormat, ContainerIo, ContainerSupport, TempRegistry, UnpackedPack,
};
use sumi_workspace::{BundleError, ContainerKind, ExtractedTextPack};

/// `creatorIdentifier` written into a new `info.json`.
const CREATOR_IDENTIFIER: &str = "Sumi";

/// The container formats of `sumi-workspace`.
#[derive(Debug, Clone, Copy, Default)]
pub struct WorkspaceContainers;

fn err(e: &BundleError, path: &Path) -> ContainerError {
    let path = match e {
        BundleError::NoBody(p) | BundleError::AlreadyExists(p) => p.clone(),
        BundleError::InvalidArchive { path, .. } | BundleError::Io { path, .. } => path.clone(),
        BundleError::UnsafeMember(_) => path.to_path_buf(),
    };
    ContainerError {
        path,
        code: e.code(),
        message: e.to_string(),
    }
}

fn extracted(pack: &Path, u: &UnpackedPack) -> ExtractedTextPack {
    ExtractedTextPack {
        pack: pack.to_path_buf(),
        extract_dir: u.extract_dir.clone(),
        bundle_root: u.bundle_root.clone(),
        body: u.body.clone(),
        wrapper: u.wrapper.clone(),
    }
}

impl ContainerIo for WorkspaceContainers {
    fn format_of(&self, path: &Path) -> Option<ContainerFormat> {
        sumi_workspace::container_kind(path).map(|k| match k {
            ContainerKind::TextBundle => ContainerFormat::TextBundle,
            ContainerKind::TextPack => ContainerFormat::TextPack,
        })
    }

    fn find_body(&self, root: &Path) -> Result<PathBuf, ContainerError> {
        sumi_workspace::find_body(root).map_err(|e| err(&e, root))
    }

    fn create_bundle(&self, root: &Path) -> Result<PathBuf, ContainerError> {
        sumi_workspace::create_text_bundle(root, CREATOR_IDENTIFIER, "md")
            .map_err(|e| err(&e, root))
    }

    fn pack_members(&self, pack: &Path) -> Result<Vec<(PathBuf, bool)>, ContainerError> {
        sumi_workspace::textpack_members(pack).map_err(|e| err(&e, pack))
    }

    fn extract_pack(&self, pack: &Path, dir: &Path) -> Result<UnpackedPack, ContainerError> {
        let x = sumi_workspace::extract_textpack(pack, dir).map_err(|e| err(&e, pack))?;
        Ok(UnpackedPack {
            extract_dir: x.extract_dir,
            bundle_root: x.bundle_root,
            body: x.body,
            wrapper: x.wrapper,
        })
    }

    fn ensure_info(&self, root: &Path) -> Result<(), ContainerError> {
        sumi_workspace::ensure_info(root, CREATOR_IDENTIFIER)
            .map(drop)
            .map_err(|e| err(&e, root))
    }

    fn remove_unreferenced(
        &self,
        root: &Path,
        referenced: &[PathBuf],
        backup_dir: &Path,
    ) -> Result<Vec<PathBuf>, ContainerError> {
        sumi_workspace::clean_unreferenced_assets(root, referenced, backup_dir)
            .map_err(|e| err(&e, root))
    }

    fn repack(&self, pack: &Path, unpacked: &UnpackedPack) -> Result<(), ContainerError> {
        sumi_workspace::repack_textpack(&extracted(pack, unpacked)).map_err(|e| err(&e, pack))
    }
}

/// Container support on top of the launch's temporary-resource registry;
/// removed attachments are backed up under the drafts-and-backups folder.
pub fn support(dirs: &AppDirs, temp: Arc<TempRegistry>) -> ContainerSupport {
    ContainerSupport {
        io: Arc::new(WorkspaceContainers),
        temp,
        backup_dir: dirs.drafts().join("container-backups"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use sumi_document::{DocumentId, EditSettings, Origin};
    use sumi_persist::{LoadOptions, Persistence, StdFs};

    #[test]
    fn opens_and_saves_a_bundle_through_the_workspace_formats() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::at(dir.path().join("data"));
        let (temp, _) = TempRegistry::open(StdFs, dirs.temp()).unwrap();
        let p = Persistence::new().with_containers(support(&dirs, Arc::new(temp)));
        let root = dir.path().join("D.textbundle");
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("text.md"), "old\n").unwrap();
        std::fs::write(root.join("assets/x.png"), "x").unwrap();
        let opts = LoadOptions {
            encoding: None,
            fallback_line_ending: sumi_text::LineEnding::Lf,
        };
        let (mut s, _) = p
            .open(DocumentId(1), &root, &opts, EditSettings::default())
            .unwrap();
        assert_eq!(
            s.document().path().unwrap().file_name().unwrap(),
            "D.textbundle"
        );
        s.document_mut()
            .replace_all("new\n", Origin::Typing, 0)
            .unwrap();
        p.save(&mut s).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("text.md")).unwrap(),
            "new\n"
        );
        assert!(root.join("info.json").is_file());
        assert!(!root.join("assets/x.png").exists());
        assert!(dirs.drafts().join("container-backups").is_dir());
    }
}
