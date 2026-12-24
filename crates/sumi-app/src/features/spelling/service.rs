//! Dictionaries shared by all windows: installed languages, loading,
//! downloads, and the learned and ignored words.

use crate::shell::state::AppState;
use gpui_kit::*;
use rust_i18n::t;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use sumi_net::{DownloadRequest, NetError, Sha256Digest, Transport};
use sumi_spell::{
    CancelToken, DictionaryFetcher, DictionaryStore, DownloadFiles, FetchError, LanguageTag,
    RemoteFile, SpellDictionary, SpellError, UserDictionary, WordSet, catalog_entry,
};

/// Refresh interval of the download progress.
const PROGRESS_TICK: Duration = Duration::from_millis(200);

/// The service of the running application.
struct Installed(Entity<SpellService>);

impl Global for Installed {}

/// What selects the language once its dictionary is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterDownload {
    /// Store the language in Preferences.
    Select,
    /// Leave Preferences alone (automatic detection picks it up).
    KeepSetting,
}

/// A running download.
struct Download {
    id: u64,
    tag: LanguageTag,
    cancel: CancelToken,
    received: Arc<AtomicU64>,
    total: u64,
}

/// Progress of the running download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadProgress {
    /// Language.
    pub tag: LanguageTag,
    /// 0–100.
    pub percent: u64,
}

/// Dictionaries, learned words and ignored words.
pub struct SpellService {
    store: DictionaryStore,
    /// Parent of the per-download directories (`None` without a user data
    /// directory: nothing can be downloaded).
    temp: Option<PathBuf>,
    transport: Arc<dyn Transport>,
    /// What to download for a language (the catalog, except in tests).
    remote: fn(&LanguageTag) -> Option<DownloadFiles>,
    user: Arc<UserDictionary>,
    /// Why the user dictionary cannot be changed (it could not be read, and
    /// writing would lose the words in it).
    user_error: Option<String>,
    ignored: Arc<WordSet>,
    /// The last suggestions looked up: language, word, result.
    suggestions: Option<(LanguageTag, String, Vec<String>)>,
    installed: BTreeSet<LanguageTag>,
    loaded: HashMap<LanguageTag, Arc<SpellDictionary>>,
    loading: HashSet<LanguageTag>,
    broken: HashMap<LanguageTag, String>,
    download: Option<Download>,
    last_id: u64,
    failure: Option<(LanguageTag, String)>,
}

/// Creates the service over `transport`.
pub fn install(transport: Arc<dyn Transport>, cx: &mut App) {
    let dirs = AppState::get(cx).dirs.clone();
    let service = cx.new(|_| {
        let (store, user, user_error) = match &dirs {
            Some(dirs) => {
                let path = dirs.user_dictionary();
                let (user, error) = match UserDictionary::load(dirs) {
                    Ok(user) => (user, None),
                    Err(e) => (UserDictionary::empty(path), Some(e.to_string())),
                };
                (DictionaryStore::new(dirs), user, error)
            }
            // No user data directory: the built-in dictionaries only.
            None => (
                DictionaryStore::at(PathBuf::from("no-user-data")),
                UserDictionary::empty(PathBuf::from("no-user-data")),
                Some(String::new()),
            ),
        };
        let mut service = SpellService {
            store,
            temp: dirs.as_ref().map(|d| d.temp().join("dictionaries")),
            transport,
            remote: |tag| catalog_entry(tag)?.download_files(),
            user: Arc::new(user),
            user_error,
            ignored: Arc::default(),
            suggestions: None,
            installed: BTreeSet::new(),
            loaded: HashMap::new(),
            loading: HashSet::new(),
            broken: HashMap::new(),
            download: None,
            last_id: 0,
            failure: None,
        };
        service.refresh_installed();
        service
    });
    cx.set_global(Installed(service));
}

/// The service, if the application installed one.
pub fn get(cx: &App) -> Option<Entity<SpellService>> {
    cx.try_global::<Installed>().map(|i| i.0.clone())
}

impl SpellService {
    fn refresh_installed(&mut self) {
        self.installed = self.store.installed().into_iter().map(|d| d.tag).collect();
    }

    /// Replaces what is downloaded for each language.
    #[cfg(test)]
    pub fn set_remote_for_test(&mut self, remote: fn(&LanguageTag) -> Option<DownloadFiles>) {
        self.remote = remote;
    }

    /// The dictionary files.
    pub fn store(&self) -> &DictionaryStore {
        &self.store
    }

    /// Whether `tag` can be used without a download.
    pub fn is_installed(&self, tag: &LanguageTag) -> bool {
        self.installed.contains(tag)
    }

    /// Installed languages, bundled ones included.
    pub fn installed(&self) -> impl Iterator<Item = &LanguageTag> {
        self.installed.iter()
    }

    /// Learned words.
    pub fn user(&self) -> &Arc<UserDictionary> {
        &self.user
    }

    /// Words ignored until Sumi quits.
    pub fn ignored(&self) -> &Arc<WordSet> {
        &self.ignored
    }

    /// Why an installed dictionary could not be loaded.
    pub fn load_error(&self, tag: &LanguageTag) -> Option<&str> {
        self.broken.get(tag).map(String::as_str)
    }

    /// The loaded dictionary. When it is installed but not loaded yet, it is
    /// loaded in the background and observers are notified.
    pub fn dictionary(
        &mut self,
        tag: &LanguageTag,
        cx: &mut Context<'_, Self>,
    ) -> Option<Arc<SpellDictionary>> {
        if let Some(dict) = self.loaded.get(tag) {
            return Some(dict.clone());
        }
        if !self.is_installed(tag)
            || self.broken.contains_key(tag)
            || !self.loading.insert(tag.clone())
        {
            return None;
        }
        let (store, wanted) = (self.store.clone(), tag.clone());
        let task = cx
            .background_executor()
            .spawn(async move { store.load(&wanted) });
        let tag = tag.clone();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.loading.remove(&tag);
                match result {
                    Ok(dict) => {
                        this.loaded.insert(tag, Arc::new(dict));
                    }
                    Err(e) => {
                        this.broken.insert(tag, e.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        None
    }

    // ----- words -------------------------------------------------------------

    /// "Learn Spelling" / "Unlearn Spelling"; the error is shown to the user.
    pub fn set_learned(
        &mut self,
        word: &str,
        learned: bool,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), String> {
        if let Some(e) = &self.user_error {
            return Err(e.clone());
        }
        // Copies the words when a running check still reads them.
        let user = Arc::make_mut(&mut self.user);
        let changed = if learned {
            user.learn(word)
        } else {
            user.unlearn(word)
        };
        changed.map_err(|e| e.to_string())?;
        cx.notify();
        Ok(())
    }

    /// "Ignore Spelling": accepted in all windows until Sumi quits.
    pub fn ignore(&mut self, word: &str, cx: &mut Context<'_, Self>) {
        if Arc::make_mut(&mut self.ignored).insert(word) {
            cx.notify();
        }
    }

    /// Suggestions for `word`, if they were the last ones looked up.
    pub fn suggestions(&self, tag: &LanguageTag, word: &str) -> Option<&[String]> {
        self.suggestions
            .as_ref()
            .filter(|(t, w, _)| t == tag && w == word)
            .map(|(_, _, found)| found.as_slice())
    }

    /// Keeps the result of a search.
    pub fn set_suggestions(&mut self, tag: LanguageTag, word: String, found: Vec<String>) {
        self.suggestions = Some((tag, word, found));
    }

    // ----- downloads -----------------------------------------------------------

    /// Bytes to download for `tag`; `None` when there is nothing to download
    /// or no place to store it.
    pub fn download_size(&self, tag: &LanguageTag) -> Option<u64> {
        self.temp.as_ref()?;
        Some((self.remote)(tag)?.total_size())
    }

    /// The running download.
    pub fn progress(&self) -> Option<DownloadProgress> {
        self.download.as_ref().map(|d| DownloadProgress {
            tag: d.tag.clone(),
            percent: (d.received.load(Ordering::Relaxed) * 100)
                .checked_div(d.total)
                .unwrap_or(0)
                .min(100),
        })
    }

    /// Language and reason of the last failed download.
    pub fn failure(&self) -> Option<&(LanguageTag, String)> {
        self.failure.as_ref()
    }

    /// Abandons the running download; nothing is installed.
    pub fn cancel_download(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(d) = self.download.take() {
            d.cancel.cancel();
            cx.notify();
        }
    }

    /// Downloads, verifies and installs the dictionary of `tag`, replacing a
    /// running download. Started only by a user action.
    pub fn download(&mut self, tag: LanguageTag, after: AfterDownload, cx: &mut Context<'_, Self>) {
        if self.is_installed(&tag) {
            return;
        }
        let (Some(files), Some(temp)) = ((self.remote)(&tag), self.temp.clone()) else {
            return;
        };
        if let Some(running) = self.download.take() {
            running.cancel.cancel();
        }
        self.failure = None;
        self.last_id += 1;
        let id = self.last_id;
        let cancel = CancelToken::new();
        let received = Arc::new(AtomicU64::new(0));
        let fetcher = NetFetcher {
            transport: self.transport.clone(),
            // A directory of its own: a cancelled transfer may still be
            // winding down when the next one starts.
            dir: temp.join(format!("{}-{id}", std::process::id())),
            done: AtomicU64::new(0),
            received: received.clone(),
        };
        self.download = Some(Download {
            id,
            tag: tag.clone(),
            cancel: cancel.clone(),
            received,
            total: files.total_size(),
        });
        cx.notify();
        let (store, wanted) = (self.store.clone(), tag.clone());
        let task = cx
            .background_executor()
            .spawn(async move { store.download_from(&wanted, &files, &fetcher, &cancel) });
        cx.spawn(async move |this, cx| {
            let result = task.await.map(Arc::new);
            this.update(cx, |this, cx| {
                this.finish_download(id, tag, after, result, cx)
            })
            .ok();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_TICK).await;
                let running = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        this.download.as_ref().is_some_and(|d| d.id == id)
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
    }

    fn finish_download(
        &mut self,
        id: u64,
        tag: LanguageTag,
        after: AfterDownload,
        result: Result<Arc<SpellDictionary>, SpellError>,
        cx: &mut Context<'_, Self>,
    ) {
        if let Ok(dict) = result.as_ref()
            && !self.is_installed(&tag)
        {
            // Also for a transfer cancelled after its last check: the files
            // are there.
            self.refresh_installed();
            self.broken.remove(&tag);
            self.loaded.insert(tag.clone(), dict.clone());
            cx.notify();
        }
        if self.download.as_ref().is_none_or(|d| d.id != id) {
            return;
        }
        self.download = None;
        match result {
            Ok(_) => {
                if after == AfterDownload::Select {
                    cx.defer(move |cx| super::session::store_setting(tag.as_str(), cx));
                }
            }
            Err(SpellError::Fetch(FetchError::Cancelled)) => {}
            Err(e) => {
                let reason = match e {
                    SpellError::Fetch(FetchError::Failed(message)) => message,
                    SpellError::InvalidDictionary { .. } => t!("spell.invalid").to_string(),
                    _ => t!("spell.io_failed").to_string(),
                };
                self.failure = Some((tag, reason));
            }
        }
        cx.notify();
    }
}

/// Dictionary downloads through `sumi-net`: HTTPS only, size and SHA-256
/// checked before the bytes are used.
struct NetFetcher {
    transport: Arc<dyn Transport>,
    dir: PathBuf,
    /// Bytes of the files already finished.
    done: AtomicU64,
    /// Bytes received in total.
    received: Arc<AtomicU64>,
}

impl Drop for NetFetcher {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl DictionaryFetcher for NetFetcher {
    fn fetch(&self, file: &RemoteFile, cancel: &CancelToken) -> Result<Vec<u8>, FetchError> {
        let sha256 = Sha256Digest::from_hex(file.digest.sha256)
            .map_err(|e| FetchError::Failed(e.to_string()))?;
        let request =
            DownloadRequest::new(&file.url, sha256, "dictionary").with_size(file.digest.size);
        let net_cancel = sumi_net::CancelToken::new();
        let base = self.done.load(Ordering::Relaxed);
        let path = sumi_net::download_verified(
            &*self.transport,
            &request,
            &self.dir,
            &net_cancel,
            &mut |p| {
                self.received.store(base + p.received, Ordering::Relaxed);
                if cancel.is_cancelled() {
                    net_cancel.cancel();
                }
            },
        )
        .map_err(|e| describe(&e))?;
        self.done.store(base + file.digest.size, Ordering::Relaxed);
        read(&path)
    }
}

fn read(path: &Path) -> Result<Vec<u8>, FetchError> {
    std::fs::read(path).map_err(|_| FetchError::Failed(t!("spell.io_failed").to_string()))
}

fn describe(err: &NetError) -> FetchError {
    match err {
        NetError::Cancelled => FetchError::Cancelled,
        NetError::ChecksumMismatch { .. } => {
            FetchError::Failed(t!("spell.verify_failed").to_string())
        }
        other => FetchError::Failed(t!(other.message_key()).to_string()),
    }
}
