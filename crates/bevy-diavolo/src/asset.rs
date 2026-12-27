//! Dialogue files as Bevy assets (feature `asset`).

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, LoadContext, LoadState};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use diavolo_player::{RawDialogueData, imported_paths};
use std::collections::BTreeMap;

/// The asset of a dialogue file, with the files it imports.
///
/// Files with the extension `.dialogue.yml` can be loaded with [`AssetServer::load`]. Loading a
/// file with any other extension (including `.dialogue.yaml`) fails. The loader parses and
/// validates the dialogue, so mistakes in the file are reported as a failure to load the asset.
///
/// The loader reads the files the dialogue imports too, declaration files (`.dialogue.d.yml`)
/// included, from the same asset source. With file watching, a change to one of them loads
/// the dialogue again.
#[derive(Asset, TypePath, Debug, Clone, PartialEq, Eq)]
pub struct DialogueAsset {
    /// The content of the dialogue file.
    pub source: String,
    /// The path of the dialogue file in its asset source. `None` for one made of a string.
    pub path: Option<String>,
    /// The content of the files the dialogue imports, by path: see
    /// [`RawDialogueData::imported_files`].
    pub imported_files: BTreeMap<String, String>,
}

impl DialogueAsset {
    /// Parses and validates `source`, a dialogue without `imports`, and makes it an asset.
    pub fn parse(source: impl Into<String>) -> Result<Self, DialogueLoaderError> {
        Self::from_data(RawDialogueData::new(source))
    }

    /// Parses and validates the dialogue of `data` with the files it imports, and makes it an
    /// asset. The actors and the args are left out: they are given when it is played.
    pub fn from_data(data: RawDialogueData) -> Result<Self, DialogueLoaderError> {
        data.load()
            .map_err(|e| DialogueLoaderError::Parse(e.to_string()))?;
        Ok(Self {
            source: data.raw_dialogue,
            path: data.path,
            imported_files: data.imported_files,
        })
    }
}

/// The loader of [`DialogueAsset`].
#[derive(Debug, Default, TypePath)]
pub struct DialogueLoader;

/// Errors of [`DialogueLoader`].
#[derive(Debug, thiserror::Error)]
pub enum DialogueLoaderError {
    #[error("failed to read the dialogue file: {0}")]
    Io(#[from] std::io::Error),
    #[error("the dialogue file is not valid UTF-8: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error("failed to read the imported file {path}: {error}")]
    Import { path: String, error: String },
    #[error("failed to parse the dialogue: {0}")]
    Parse(String),
    #[error("dialogue files must have the `.dialogue.yml` extension: {0}")]
    UnsupportedExtension(String),
}

impl AssetLoader for DialogueLoader {
    type Asset = DialogueAsset;
    type Settings = ();
    type Error = DialogueLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        load_context: &mut LoadContext<'_>,
    ) -> Result<DialogueAsset, DialogueLoaderError> {
        // `AssetServer::load` with a type picks this loader by the type, even if the extension
        // differs.
        let path = load_context.path().path();
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(EXTENSION_SUFFIX))
        {
            return Err(DialogueLoaderError::UnsupportedExtension(
                path.display().to_string(),
            ));
        }
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let source = String::from_utf8(bytes)?;
        // Asset paths have `/` on every system, but a `Path` made of parts may not.
        let path = path.to_string_lossy().replace('\\', "/");
        let imported_files = read_imports(&path, &source, load_context).await?;
        DialogueAsset::from_data(RawDialogueData {
            path: Some(path),
            imported_files,
            ..RawDialogueData::new(source)
        })
    }

    fn extensions(&self) -> &[&str] {
        &[EXTENSION]
    }
}

/// Reads every file the dialogue at `path` imports, and those they import, as dependencies of
/// its asset. Whether they are right is checked with the dialogue.
async fn read_imports(
    path: &str,
    source: &str,
    load_context: &mut LoadContext<'_>,
) -> Result<BTreeMap<String, String>, DialogueLoaderError> {
    let asset_source = load_context.path().source().clone_owned();
    let mut files = BTreeMap::new();
    let mut to_read = imported_paths(path, source);
    while let Some(path) = to_read.pop() {
        // The dialogue itself is reported as an import cycle when it is loaded.
        if files.contains_key(&path) {
            continue;
        }
        let failed = |error: String| DialogueLoaderError::Import {
            path: path.clone(),
            error,
        };
        let asset_path = AssetPath::from(path.clone()).with_source(asset_source.clone());
        let bytes = load_context
            .read_asset_bytes(asset_path)
            .await
            .map_err(|error| failed(error.to_string()))?;
        let content = String::from_utf8(bytes).map_err(|error| failed(error.to_string()))?;
        to_read.extend(imported_paths(&path, &content));
        files.insert(path, content);
    }
    Ok(files)
}

/// The extension of dialogue files.
const EXTENSION: &str = "dialogue.yml";
const EXTENSION_SUFFIX: &str = ".dialogue.yml";

/// A dialogue to play with [`DialogueCommand::PlayAsset`](crate::DialogueCommand::PlayAsset), and
/// its context. A [`RawDialogueData`] whose dialogue is an asset.
#[derive(Debug, Clone, PartialEq)]
pub struct AssetDialogueData {
    pub dialogue: Handle<DialogueAsset>,
    /// Actors as a JSON array string.
    pub actors: Option<String>,
    /// Args as a JSON object string.
    pub args: Option<String>,
    /// Whether the dialogue may show system messages (`options.kind: system`). `Some(false)`
    /// refuses a dialogue that has any, e.g. one generated by an AI agent. `None` allows them.
    pub allow_system_messages: Option<bool>,
    /// The seed of the dialogue's random numbers: see [`RawDialogueData::seed`].
    pub seed: Option<u64>,
}

impl AssetDialogueData {
    pub fn new(dialogue: Handle<DialogueAsset>) -> Self {
        Self {
            dialogue,
            actors: None,
            args: None,
            allow_system_messages: None,
            seed: None,
        }
    }

    /// Sets the actors (a JSON array string).
    pub fn actors(mut self, actors: impl Into<String>) -> Self {
        self.actors = Some(actors.into());
        self
    }

    /// Sets the args (a JSON object string).
    pub fn args(mut self, args: impl Into<String>) -> Self {
        self.args = Some(args.into());
        self
    }

    /// Allows or refuses system messages (`options.kind: system`).
    pub fn allow_system_messages(mut self, allow: bool) -> Self {
        self.allow_system_messages = Some(allow);
        self
    }

    /// Sets the seed of the dialogue's random numbers.
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }
}

/// Whether [`AssetDialogueData`] can be played.
pub(crate) enum Resolved {
    Ready(RawDialogueData),
    /// Not loaded yet.
    Pending,
    Failed(String),
}

/// The system parameter for looking up the asset to play.
#[derive(SystemParam)]
pub(crate) struct DialogueAssets<'w> {
    assets: Option<Res<'w, Assets<DialogueAsset>>>,
    server: Option<Res<'w, AssetServer>>,
}

impl DialogueAssets<'_> {
    pub(crate) fn resolve(&self, data: &AssetDialogueData) -> Resolved {
        if let Some(asset) = self.assets.as_ref().and_then(|a| a.get(&data.dialogue)) {
            return Resolved::Ready(RawDialogueData {
                raw_dialogue: asset.source.clone(),
                path: asset.path.clone(),
                imported_files: asset.imported_files.clone(),
                actors: data.actors.clone(),
                args: data.args.clone(),
                allow_system_messages: data.allow_system_messages,
                seed: data.seed,
            });
        }
        let state = self
            .server
            .as_ref()
            .and_then(|server| server.get_load_state(&data.dialogue));
        match state {
            Some(LoadState::Failed(error)) => Resolved::Failed(format!(
                "failed to load dialogue asset {:?}: {error}",
                data.dialogue.path()
            )),
            // Even a loaded asset may only be added to `Assets` in the next frame.
            Some(LoadState::NotLoaded | LoadState::Loading | LoadState::Loaded) => {
                Resolved::Pending
            }
            // A handle the server does not know (not made by `Assets::add`, removed, and so on)
            // will never be loaded, however long we wait.
            None => Resolved::Failed(format!(
                "dialogue asset {:?} does not exist",
                data.dialogue.id()
            )),
        }
    }
}
