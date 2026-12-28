use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::pages;
use super::super::services::profile_service;

impl VistoraView {
    pub(crate) fn handle_profile_action(
        &mut self,
        action: pages::settings::ProfileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use pages::settings::ProfileAction;
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error, cx);
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_locked() {
            self.profiles_ctl.profile_message = Some("Unlock the profile PIN first".to_string());
            cx.notify();
            return;
        }
        match action {
            ProfileAction::Create => self.create_profile_from_inputs(cx),
            ProfileAction::NextAvatar => self.profiles_ctl.cycle_new_avatar(),
            ProfileAction::BeginRename(slug) => {
                if !self.profiles_ctl.pin_panel_busy {
                    self.profiles_ctl.begin_rename(slug);
                }
            }
            ProfileAction::ApplyRename => self.apply_profile_rename(cx),
            ProfileAction::CancelRename => {
                if !self.profiles_ctl.pin_panel_busy {
                    self.profiles_ctl.cancel_rename();
                }
            }
            ProfileAction::BeginDelete(slug) => {
                if !self.profiles_ctl.pin_panel_busy {
                    self.profiles_ctl.begin_delete(slug);
                }
            }
            ProfileAction::ConfirmDelete => self.confirm_profile_delete(cx),
            ProfileAction::CancelDelete => {
                if !self.profiles_ctl.pin_panel_busy {
                    self.profiles_ctl.cancel_delete();
                }
            }
            ProfileAction::CycleAvatar(slug) => self.cycle_profile_avatar(&slug, cx),
            ProfileAction::BeginPin(slug) => {
                if !self.profiles_ctl.pin_panel_busy {
                    self.profiles_ctl.begin_pin(slug);
                }
            }
            ProfileAction::CancelPin => {
                if !self.profiles_ctl.pin_panel_busy {
                    self.profiles_ctl.cancel_pin_target();
                    self.clear_pin_inputs(window, cx);
                }
            }
            ProfileAction::ApplyPin => self.apply_profile_pin(window, cx),
            ProfileAction::ConfirmPinReset => self.confirm_reset_profile_pin(cx),
            ProfileAction::CancelPinReset => self.cancel_pin_reset_confirmation(cx),
            ProfileAction::RemovePin => self.remove_profile_pin(window, cx),
            ProfileAction::Switch(slug) => {
                self.switch_profile_flushing_pending(&slug, cx);
                return;
            }
        }
        cx.notify();
    }

    fn create_profile_from_inputs(&mut self, cx: &mut Context<Self>) {
        let slug = Self::input_value(&self.profiles_ctl.profile_new_slug.clone(), cx);
        let name = Self::input_value(&self.profiles_ctl.profile_new_name.clone(), cx);
        let avatar = self.profiles_ctl.profile_new_avatar;
        let root = self.profiles_ctl.state_root.clone();
        if !self.profiles_ctl.begin_profile_mutation() {
            return;
        }
        Self::spawn_background_task(
            cx,
            move || {
                let result = profile_service::create(root.as_deref(), &slug, &name, avatar);
                let list = result
                    .as_ref()
                    .ok()
                    .map(|_| profile_service::list(root.as_deref()));
                (result, list)
            },
            move |view, window, cx, (result, list)| {
                view.profiles_ctl.finish_profile_mutation();
                match result {
                    Ok(profile) => {
                        Self::clear_input(&view.profiles_ctl.profile_new_slug.clone(), window, cx);
                        Self::clear_input(&view.profiles_ctl.profile_new_name.clone(), window, cx);
                        if let Some(list) = list {
                            view.profiles_ctl.apply_profile_list(list);
                        }
                        view.profiles_ctl.profile_message =
                            Some(format!("Created profile {}", profile.label()));
                    }
                    Err(error) => view.profiles_ctl.profile_message = Some(error.to_string()),
                }
                cx.notify();
            },
        );
    }

    fn apply_profile_rename(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_rename_target.clone() else {
            return;
        };
        let name = Self::input_value(&self.profiles_ctl.profile_rename_input.clone(), cx);
        let root = self.profiles_ctl.state_root.clone();
        if !self.profiles_ctl.begin_profile_mutation() {
            return;
        }
        let target = slug.clone();
        Self::spawn_background_task(
            cx,
            move || {
                let result = profile_service::rename_display(root.as_deref(), &slug, &name);
                let list = result
                    .as_ref()
                    .ok()
                    .map(|_| profile_service::list(root.as_deref()));
                (result, list)
            },
            move |view, window, cx, (result, list)| {
                view.profiles_ctl.finish_profile_mutation();
                match result {
                    Ok(_profile) => {
                        if view.profiles_ctl.profile_rename_target.as_deref()
                            == Some(target.as_str())
                        {
                            view.profiles_ctl.complete_rename(&target);
                            Self::clear_input(
                                &view.profiles_ctl.profile_rename_input.clone(),
                                window,
                                cx,
                            );
                        }
                        if let Some(list) = list {
                            view.profiles_ctl.apply_profile_list(list);
                        }
                    }
                    Err(error) => view.profiles_ctl.profile_message = Some(error.to_string()),
                }
                cx.notify();
            },
        );
    }

    fn confirm_profile_delete(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_delete_target.clone() else {
            return;
        };
        let typed = Self::input_value(&self.profiles_ctl.profile_delete_input.clone(), cx);
        if typed != slug {
            self.profiles_ctl.refuse_delete_mismatch(&slug);
            return;
        }
        let root = self.profiles_ctl.state_root.clone();
        if !self.profiles_ctl.begin_profile_mutation() {
            return;
        }
        let target = slug.clone();
        Self::spawn_background_task(
            cx,
            move || {
                let result = profile_service::delete(root.as_deref(), &slug);
                let list = result
                    .as_ref()
                    .ok()
                    .map(|()| profile_service::list(root.as_deref()));
                (result, list)
            },
            move |view, window, cx, (result, list)| {
                view.profiles_ctl.finish_profile_mutation();
                match result {
                    Ok(()) => {
                        if view.profiles_ctl.profile_delete_target.as_deref()
                            == Some(target.as_str())
                        {
                            view.profiles_ctl.complete_delete(&target);
                            Self::clear_input(
                                &view.profiles_ctl.profile_delete_input.clone(),
                                window,
                                cx,
                            );
                        }
                        if let Some(list) = list {
                            view.profiles_ctl.apply_profile_list(list);
                        }
                    }
                    Err(error) => view.profiles_ctl.profile_message = Some(error.to_string()),
                }
                cx.notify();
            },
        );
    }

    fn cycle_profile_avatar(&mut self, slug: &str, cx: &mut Context<Self>) {
        let current = self
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == slug)
            .map(|profile| profile.avatar);
        let Some(current) = current else {
            return;
        };
        let root = self.profiles_ctl.state_root.clone();
        if !self.profiles_ctl.begin_profile_mutation() {
            return;
        }
        let slug = slug.to_string();
        Self::spawn_background_task(
            cx,
            move || {
                let result = profile_service::set_avatar(root.as_deref(), &slug, current.next());
                let list = result
                    .as_ref()
                    .ok()
                    .map(|_| profile_service::list(root.as_deref()));
                (result, list)
            },
            move |view, _window, cx, (result, list)| {
                view.profiles_ctl.finish_profile_mutation();
                match result {
                    Ok(_) => {
                        if let Some(list) = list {
                            view.profiles_ctl.apply_profile_list(list);
                        }
                        view.profiles_ctl.profile_message = None;
                    }
                    Err(error) => view.profiles_ctl.profile_message = Some(error.to_string()),
                }
                cx.notify();
            },
        );
    }
}
