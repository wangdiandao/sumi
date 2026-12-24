//! What one window checks spelling with: the "spell check" preference, the
//! language detected in the document, and the dictionary once it is loaded.

use super::service::{DownloadProgress, SpellService};
use crate::shell::state::AppState;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;
use sumi_document::prose::prose_blocks;
use sumi_editor::{Editor, EditorEvent, SPELL_DELAY, SpellConfig};
use sumi_spell::{AutoLanguage, LanguageTag, SpellSetting, language_sample, resolve_auto};

/// How long the status bar shows a changed state.
pub const ATTENTION_TIME: Duration = Duration::from_secs(4);

/// Spell checking state shown in the status bar and the language panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpellState {
    /// The preference is "Disabled".
    Off,
    /// Checking with this language (or loading its dictionary).
    On(LanguageTag),
    /// The chosen language has no installed dictionary.
    Missing(LanguageTag),
    /// The installed dictionary cannot be loaded.
    Broken(LanguageTag),
    /// A dictionary is being downloaded.
    Downloading(DownloadProgress),
}

/// Spell checking of one window.
pub struct SpellSession {
    service: Entity<SpellService>,
    editor: Entity<Editor>,
    setting: SpellSetting,
    /// Language in use while the preference is "Auto".
    auto: LanguageTag,
    /// Detected language without an installed dictionary.
    suggested: Option<LanguageTag>,
    sample: String,
    detect: Option<Task<()>>,
    parse: sumi_syntax::ParseOptions,
    state: SpellState,
    attention: Option<Task<()>>,
    editor_sub: Subscription,
    _subscriptions: Vec<Subscription>,
}

/// Stores the "spell check" preference; open windows follow it at once.
pub fn store_setting(value: &str, cx: &mut App) {
    crate::features::preferences::update(cx, |p| p.editor.spell_check = value.to_owned());
}

fn setting(cx: &App) -> SpellSetting {
    SpellSetting::from_pref(&AppState::get(cx).prefs.editor.spell_check)
}

impl SpellSession {
    /// Starts checking `editor`.
    pub fn new(
        service: Entity<SpellService>,
        editor: Entity<Editor>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe(&service, |this, _, cx| {
                // An installed dictionary may be the one detection wanted.
                this.redetect(cx);
                this.apply(cx);
            }),
            cx.observe_global::<AppState>(Self::preferences_changed),
        ];
        let parse = editor.read(cx).document().settings().parse.clone();
        let editor_sub = cx.subscribe(&editor, Self::on_editor_event);
        let mut this = Self {
            service,
            editor,
            setting: setting(cx),
            auto: LanguageTag::default(),
            suggested: None,
            sample: String::new(),
            detect: None,
            parse,
            state: SpellState::Off,
            attention: None,
            editor_sub,
            _subscriptions: subscriptions,
        };
        this.redetect(cx);
        this.apply(cx);
        // Opening a document is not a change worth showing.
        this.attention = None;
        this
    }

    /// Follows a different editor (the window's session was replaced).
    pub fn set_editor(&mut self, editor: Entity<Editor>, cx: &mut Context<'_, Self>) {
        self.editor_sub = cx.subscribe(&editor, Self::on_editor_event);
        self.editor = editor;
        self.auto = LanguageTag::default();
        self.suggested = None;
        self.sample.clear();
        self.detect = None;
        self.redetect(cx);
        self.apply(cx);
        cx.notify();
    }

    /// The dictionaries.
    pub fn service(&self) -> &Entity<SpellService> {
        &self.service
    }

    /// The preference.
    pub fn setting(&self) -> &SpellSetting {
        &self.setting
    }

    /// The language automatic detection uses now.
    pub fn auto_language(&self) -> &LanguageTag {
        &self.auto
    }

    /// The document's language when its dictionary is not installed (only
    /// with automatic detection).
    pub fn suggested(&self) -> Option<&LanguageTag> {
        self.suggested.as_ref()
    }

    /// The state to show.
    pub fn state(&self) -> &SpellState {
        &self.state
    }

    /// Whether the state changed a moment ago or needs the user.
    pub fn wants_attention(&self) -> bool {
        self.attention.is_some() || matches!(self.state, SpellState::Downloading(_))
    }

    /// The editor this window checks.
    pub fn editor(&self) -> &Entity<Editor> {
        &self.editor
    }

    fn preferences_changed(&mut self, cx: &mut Context<'_, Self>) {
        let parse = self.editor.read(cx).document().settings().parse.clone();
        if parse != self.parse {
            // Other dialect options change what is body text.
            self.parse = parse;
            self.editor.update(cx, |e, cx| e.recheck_spelling(cx));
        }
        let setting = setting(cx);
        if setting != self.setting {
            self.setting = setting;
            self.sample.clear();
            self.redetect(cx);
            self.apply(cx);
        }
    }

    fn on_editor_event(&mut self, _: Entity<Editor>, ev: &EditorEvent, cx: &mut Context<'_, Self>) {
        if !matches!(ev, EditorEvent::Edited) || self.setting != SpellSetting::Auto {
            return;
        }
        // Only the start of the document matters, but typing there should
        // not switch dictionaries at every letter.
        self.detect = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SPELL_DELAY).await;
            this.update(cx, |this, cx| {
                this.redetect(cx);
                this.apply(cx);
            })
            .ok();
        }));
    }

    /// Identifies the language of the document's first blocks again when
    /// they, or the installed dictionaries, changed.
    fn redetect(&mut self, cx: &mut Context<'_, Self>) {
        if self.setting != SpellSetting::Auto {
            self.suggested = None;
            return;
        }
        let service = self.service.read(cx);
        let arrived = self
            .suggested
            .as_ref()
            .is_some_and(|t| service.is_installed(t));
        let doc = self.editor.read(cx).document();
        let blocks: Vec<String> = {
            let mut chars = 0;
            prose_blocks(doc.tree(), doc.indexed(), &doc.settings().parse)
                .map(|b| b.text)
                .take_while(|t| {
                    let more = chars < sumi_spell::SAMPLE_CHARS;
                    chars += t.trim().chars().count();
                    more
                })
                .collect()
        };
        let sample = language_sample(blocks.iter().map(String::as_str));
        if sample == self.sample && !arrived {
            return;
        }
        let resolved = resolve_auto(&sample, &self.auto, service.store());
        self.sample = sample;
        self.suggested = None;
        match resolved {
            AutoLanguage::Keep => {}
            AutoLanguage::Switch(tag) => self.auto = tag,
            AutoLanguage::NeedsDownload(tag) => {
                self.suggested = Some(tag);
                self.call_attention(cx);
            }
        }
    }

    /// Gives the editor the dictionary and word lists that apply now.
    fn apply(&mut self, cx: &mut Context<'_, Self>) {
        let language = match &self.setting {
            SpellSetting::Auto => Some(self.auto.clone()),
            SpellSetting::Disabled => None,
            SpellSetting::Language(tag) => Some(tag.clone()),
        };
        let config = language.as_ref().and_then(|tag| {
            self.service.update(cx, |s, cx| {
                Some(SpellConfig {
                    dictionary: s.dictionary(tag, cx)?,
                    user: s.user().clone(),
                    ignored: s.ignored().clone(),
                })
            })
        });
        let same = match (self.editor.read(cx).spelling(), &config) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                Arc::ptr_eq(&a.dictionary, &b.dictionary)
                    && Arc::ptr_eq(&a.user, &b.user)
                    && Arc::ptr_eq(&a.ignored, &b.ignored)
            }
            _ => false,
        };
        if !same {
            self.editor.update(cx, |e, cx| e.set_spelling(config, cx));
        }
        let service = self.service.read(cx);
        let state = match (service.progress(), language) {
            (Some(progress), _) => SpellState::Downloading(progress),
            (None, None) => SpellState::Off,
            (None, Some(tag)) if service.load_error(&tag).is_some() => SpellState::Broken(tag),
            (None, Some(tag)) if service.is_installed(&tag) => SpellState::On(tag),
            (None, Some(tag)) => SpellState::Missing(tag),
        };
        if state != self.state {
            self.state = state;
            self.call_attention(cx);
        }
        cx.notify();
    }

    fn call_attention(&mut self, cx: &mut Context<'_, Self>) {
        self.attention = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ATTENTION_TIME).await;
            this.update(cx, |this, cx| {
                this.attention = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
}
