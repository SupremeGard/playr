use gpui_kit::Context;

use super::super::app::VistoraView;
use super::super::navigation::Page;
use super::super::services::collections_service;
use super::super::services::{MediaRef, ProfileContext};
use super::collections::{MutationOutcome, mutate_and_reload};

impl VistoraView {
    pub(super) fn create_collection_from_input(
        &mut self,
        ctx: &ProfileContext,
        seed: Option<&MediaRef>,
        cx: &mut Context<Self>,
    ) {
        let name = Self::input_value(&self.collections_ctl.collection_new_name_input.clone(), cx);
        let visibility = self.profiles_ctl.visibility;
        let work_ctx = ctx.clone();
        let seed = seed.cloned();
        let seed_title = seed.as_ref().map(|media| media.title.clone());
        self.spawn_collection_mutation(
            cx,
            move || {
                mutate_and_reload(&work_ctx, visibility, |ctx| {
                    seed.as_ref().map_or_else(
                        || collections_service::create(ctx, &name),
                        |media| collections_service::create_with_member(ctx, &name, media),
                    )
                })
            },
            move |view, window, cx, outcome| {
                let MutationOutcome {
                    result,
                    collections,
                } = outcome;
                match result {
                    Ok(created) => {
                        Self::clear_input(
                            &view.collections_ctl.collection_new_name_input.clone(),
                            window,
                            cx,
                        );
                        if let Some(collections) = collections {
                            view.collections_ctl.replace_collections(collections);
                        }
                        view.set_status(
                            match seed_title {
                                Some(title) => format!(
                                    "Created collection “{}” and added “{}”",
                                    created.name, title
                                ),
                                None => format!("Created collection “{}”", created.name),
                            },
                            cx,
                        );
                    }
                    Err(error) => view.set_status_error(error.to_string(), cx),
                }
            },
        );
    }

    pub(super) fn apply_collection_rename(&mut self, ctx: &ProfileContext, cx: &mut Context<Self>) {
        let Some(collection_id) = self.collections_ctl.collection_rename_target.clone() else {
            return;
        };
        let name = Self::input_value(&self.collections_ctl.collection_rename_input.clone(), cx);
        let visibility = self.profiles_ctl.visibility;
        let work_ctx = ctx.clone();
        let target_id = collection_id.clone();
        self.spawn_collection_mutation(
            cx,
            move || {
                mutate_and_reload(&work_ctx, visibility, |ctx| {
                    collections_service::rename(ctx, &collection_id, &name)
                })
            },
            move |view, window, cx, outcome| {
                let MutationOutcome {
                    result,
                    collections,
                } = outcome;
                match result {
                    Ok(renamed) => {
                        if view.collections_ctl.collection_rename_target.as_deref()
                            == Some(target_id.as_str())
                        {
                            view.collections_ctl.collection_rename_target = None;
                            Self::clear_input(
                                &view.collections_ctl.collection_rename_input.clone(),
                                window,
                                cx,
                            );
                        }
                        if let Some(collections) = collections {
                            view.collections_ctl.replace_collections(collections);
                        }
                        view.set_status(format!("Renamed collection to “{}”", renamed.name), cx);
                    }
                    Err(error) => view.set_status_error(error.to_string(), cx),
                }
            },
        );
    }

    pub(super) fn confirm_collection_delete(
        &mut self,
        ctx: &ProfileContext,
        collection_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(confirmation) = self.collections_ctl.delete_confirmation(collection_id) else {
            self.set_status("Choose “Delete collection” first", cx);
            return;
        };
        let visibility = self.profiles_ctl.visibility;
        let work_ctx = ctx.clone();
        let target_id = collection_id.to_string();
        let work_id = target_id.clone();
        self.spawn_collection_mutation(
            cx,
            move || {
                mutate_and_reload(&work_ctx, visibility, |ctx| {
                    collections_service::delete(ctx, &work_id)
                })
            },
            move |view, window, cx, outcome| {
                let MutationOutcome {
                    result,
                    collections,
                } = outcome;
                match result {
                    Ok(()) => {
                        if view.collections_ctl.collection_delete_target.as_deref()
                            == Some(target_id.as_str())
                        {
                            view.collections_ctl.collection_delete_target = None;
                        }
                        if view.collections_ctl.collection_rename_target.as_deref()
                            == Some(target_id.as_str())
                        {
                            view.collections_ctl.collection_rename_target = None;
                        }
                        if let Some(collections) = collections {
                            view.collections_ctl.replace_collections(collections);
                        }
                        view.set_status(
                            format!(
                                "Deleted collection “{}” — its titles were not deleted",
                                confirmation.name
                            ),
                            cx,
                        );
                        if confirmation.was_selected
                            && view.collections_ctl.selected_collection.as_deref()
                                == Some(target_id.as_str())
                        {
                            view.collections_ctl.selected_collection = None;
                            if view.page == Page::Collection {
                                view.back_from_collection(window, cx);
                            }
                        }
                    }
                    Err(error) => view.set_status_error(error.to_string(), cx),
                }
            },
        );
    }
}
