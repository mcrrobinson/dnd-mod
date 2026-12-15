//! Server data reload listeners for the campaign's JSON folders (Java's
//! `SimpleSynchronousResourceReloadListener`s): quests, factions, dialogue, encounters.
//! Prepare parses every file; apply publishes the result.

use std::sync::Arc;

use mod_api::{
    FileToIdConverter, Identifier, ReloadApply, ReloadResourceError, ServerReloadContext,
    ServerReloadListener, ServerReloadListeners,
};

/// Parses the folder's files (`id`, bytes) and returns the publish step.
pub type Prepare = fn(Vec<(String, Vec<u8>)>) -> Box<dyn FnOnce() + Send>;

struct JsonFolder {
    prepare: Prepare,
}

impl ServerReloadListener for JsonFolder {
    fn prepare(
        &self,
        context: &ServerReloadContext,
    ) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let files: Vec<(String, Vec<u8>)> = context
            .list()
            .filter_map(|id| {
                context
                    .read(id)
                    .map(|bytes| (id.to_string(), bytes.to_vec()))
            })
            .collect();
        let publish = (self.prepare)(files);
        Ok(<dyn ReloadApply>::new(publish))
    }
}

/// Registers a listener named `dndclasses:<folder>` over `data/*/<folder>/**.json`.
pub fn add(listeners: &mut dyn ServerReloadListeners, folder: &str, prepare: Prepare) {
    let (Ok(id), Ok(converter)) = (
        Identifier::from_parts("dndclasses", folder),
        FileToIdConverter::json(folder),
    ) else {
        return;
    };
    if let Err(e) = listeners.add_listener(id, converter, Arc::new(JsonFolder { prepare })) {
        super::util::log_warn(
            "DnD",
            format!("could not register the {folder} reload listener: {e:?}"),
        );
    }
}

pub fn quests(files: Vec<(String, Vec<u8>)>) -> Box<dyn FnOnce() + Send> {
    let loaded = super::load(&files);
    Box::new(move || super::publish(loaded))
}

pub fn factions(files: Vec<(String, Vec<u8>)>) -> Box<dyn FnOnce() + Send> {
    let loaded = crate::faction::load(&files);
    Box::new(move || crate::faction::publish(loaded))
}

pub fn encounters(files: Vec<(String, Vec<u8>)>) -> Box<dyn FnOnce() + Send> {
    let loaded = crate::dm::encounter::load(&files);
    Box::new(move || crate::dm::encounter::publish(loaded))
}
