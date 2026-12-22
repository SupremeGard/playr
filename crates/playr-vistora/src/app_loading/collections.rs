use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{collection_member_title, collection_name_lookup};
use super::super::components;
use super::super::navigation::Page;
use super::super::services::collections_service::{self, Collection, MoveDirection};
use super::super::services::error::Result;
use super::super::services::visibility_service::{self, VisibilityPolicy};
use super::super::services::{MediaRef, ProfileContext};
use super::super::state::collections_state::{
    member_moved_message, member_removed_message, member_toggle_message,
};

pub(super) struct MutationOutcome<T> {
    pub(super) result: Result<T>,
    pub(super) collections: Option<Vec<Collection>>,
}

pub(super) fn mutate_and_reload<T>(
    ctx: &ProfileContext,
    visibility: VisibilityPolicy,
    mutate: impl FnOnce(&ProfileContext) -> Result<T>,
) -> MutationOutcome<T> {
    let result = mutate(ctx);
    let collections = result.as_ref().ok().map(|_| {
        visibility_service::visible_collections(collections_service::list(ctx), visibility)
    });
    MutationOutcome {
        result,
        collections,
    }
}

impl VistoraView {
    pub(super) fn spawn_collection_mutation<T, F, A>(
        &mut self,
        cx: &mut Context<Self>,
        work: F,
        apply: A,
    ) where
        T: Send + 'static,
        F: FnOnce() -> MutationOutcome<T> + Send + 'static,
        A: FnOnce(&mut Self, &mut Window, &mut Context<Self>, MutationOutcome<T>) + 'static,
    {
        if self.profiles_ctl.writes_blocked() || !self.collections_ctl.begin_mutation() {
            return;
        }
        Self::spawn_background_task(cx, work, move |view, window, cx, outcome| {
            view.collections_ctl.finish_mutation();
            apply(view, window, cx, outcome);
            cx.notify();
        });
    }

    pub(crate) fn handle_collection_action(
        &mut self,
        action: components::collections::CollectionAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use components::collections::CollectionAction;
        if self.profiles_ctl.pin_locked() {
            self.set_status("Unlock the profile PIN first", cx);
            cx.notify();
            return;
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error, cx);
            cx.notify();
            return;
        }
        if self.profiles_ctl.writes_blocked() {
            cx.notify();
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        match action {
            CollectionAction::Create => {
                self.create_collection_from_input(&ctx, None, cx);
            }
            CollectionAction::CreateAndAdd(media) => {
                self.create_collection_from_input(&ctx, Some(&media), cx);
            }
            CollectionAction::ToggleMember(media, collection_id) => {
                self.collection_toggle_member(&media, &collection_id, cx);
            }
            CollectionAction::Open(collection_id) => {
                if self
                    .collections_ctl
                    .collections
                    .iter()
                    .any(|collection| collection.id == collection_id)
                {
                    self.open_collection_page(collection_id, cx);
                    return;
                }
                self.set_status_error("Collection not found", cx);
            }
            CollectionAction::Back => {
                self.back_from_collection(window, cx);
                return;
            }
            CollectionAction::BackToLibrary => {
                self.navigate_to_page(Page::Library, window, cx);
                return;
            }
            CollectionAction::BeginRename(collection_id) => {
                self.collections_ctl.collection_rename_target = Some(collection_id.clone());
                self.collections_ctl.collection_delete_target = None;
                if let Some(name) =
                    collection_name_lookup(&self.collections_ctl.collections, &collection_id)
                {
                    let input = self.collections_ctl.collection_rename_input.clone();
                    input.update(cx, |state, cx| state.set_value(name, window, cx));
                }
            }
            CollectionAction::ApplyRename => {
                self.apply_collection_rename(&ctx, cx);
            }
            CollectionAction::CancelRename => self.collections_ctl.collection_rename_target = None,
            CollectionAction::BeginDelete(collection_id) => {
                self.collections_ctl.collection_delete_target = Some(collection_id);
                self.collections_ctl.collection_rename_target = None;
            }
            CollectionAction::ConfirmDelete(collection_id) => {
                self.confirm_collection_delete(&ctx, &collection_id, cx);
            }
            CollectionAction::CancelDelete => self.collections_ctl.collection_delete_target = None,
            CollectionAction::RemoveMember(collection_id, member_id) => {
                self.collection_remove_member(&collection_id, &member_id, cx);
            }
            CollectionAction::MoveMember(collection_id, member_id, direction) => {
                self.collection_move_member(&collection_id, &member_id, direction, cx);
            }
        }
        cx.notify();
    }

    fn collection_member_title_or_id(&self, collection_id: &str, member_id: &str) -> String {
        collection_member_title(&self.collections_ctl.collections, collection_id, member_id)
            .unwrap_or_else(|| member_id.to_string())
    }

    pub(crate) fn collection_toggle_member(
        &mut self,
        media: &MediaRef,
        collection_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let visibility = self.profiles_ctl.visibility;
        let media_id = media.id.clone();
        let media_title = media.title.clone();
        let work_media = media.clone();
        let work_collection_id = collection_id.to_string();
        self.spawn_collection_mutation(
            cx,
            move || {
                mutate_and_reload(&ctx, visibility, |ctx| {
                    collections_service::toggle_member(ctx, &work_collection_id, &work_media)
                })
            },
            move |view, _window, cx, outcome| {
                let MutationOutcome {
                    result,
                    collections,
                } = outcome;
                match result {
                    Ok(collection) => {
                        if let Some(collections) = collections {
                            view.collections_ctl.replace_collections(collections);
                        }
                        let added = collection.contains_member(&media_id);
                        view.set_status(
                            member_toggle_message(&media_title, &collection.name, added),
                            cx,
                        );
                    }
                    Err(error) => view.set_status_error(error.to_string(), cx),
                }
            },
        );
    }

    pub(crate) fn collection_remove_member(
        &mut self,
        collection_id: &str,
        member_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let visibility = self.profiles_ctl.visibility;
        let title = self.collection_member_title_or_id(collection_id, member_id);
        let work_collection_id = collection_id.to_string();
        let work_member_id = member_id.to_string();
        self.spawn_collection_mutation(
            cx,
            move || {
                mutate_and_reload(&ctx, visibility, |ctx| {
                    collections_service::remove_member(ctx, &work_collection_id, &work_member_id)
                })
            },
            move |view, _window, cx, outcome| {
                let MutationOutcome {
                    result,
                    collections,
                } = outcome;
                match result {
                    Ok(collection) => {
                        if let Some(collections) = collections {
                            view.collections_ctl.replace_collections(collections);
                        }
                        view.set_status(member_removed_message(&title, &collection.name), cx);
                    }
                    Err(error) => view.set_status_error(error.to_string(), cx),
                }
            },
        );
    }

    pub(crate) fn collection_move_member(
        &mut self,
        collection_id: &str,
        member_id: &str,
        direction: MoveDirection,
        cx: &mut Context<Self>,
    ) {
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let visibility = self.profiles_ctl.visibility;
        let title = self.collection_member_title_or_id(collection_id, member_id);
        let work_collection_id = collection_id.to_string();
        let work_member_id = member_id.to_string();
        self.spawn_collection_mutation(
            cx,
            move || {
                mutate_and_reload(&ctx, visibility, |ctx| {
                    collections_service::move_member(
                        ctx,
                        &work_collection_id,
                        &work_member_id,
                        direction,
                    )
                })
            },
            move |view, _window, cx, outcome| {
                let MutationOutcome {
                    result,
                    collections,
                } = outcome;
                match result {
                    Ok(collection) => {
                        if let Some(collections) = collections {
                            view.collections_ctl.replace_collections(collections);
                        }
                        view.set_status(
                            member_moved_message(&title, direction, &collection.name),
                            cx,
                        );
                    }
                    Err(error) => view.set_status_error(error.to_string(), cx),
                }
            },
        );
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests;
