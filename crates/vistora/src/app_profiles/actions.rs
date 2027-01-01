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
        self.spawn_profile_mutation(
            cx,
            move |root| profile_service::create(root, &slug, &name, avatar),
            move |view, window, cx, profile, list| {
                Self::clear_input(&view.profiles_ctl.profile_new_slug.clone(), window, cx);
                Self::clear_input(&view.profiles_ctl.profile_new_name.clone(), window, cx);
                if let Some(list) = list {
                    view.profiles_ctl.apply_profile_list(list);
                }
                view.profiles_ctl.profile_message =
                    Some(format!("Created profile {}", profile.label()));
            },
        );
    }

    fn apply_profile_rename(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_rename_target.clone() else {
            return;
        };
        let name = Self::input_value(&self.profiles_ctl.profile_rename_input.clone(), cx);
        let target = slug.clone();
        self.spawn_profile_mutation(
            cx,
            move |root| profile_service::rename_display(root, &slug, &name),
            move |view, window, cx, _profile, list| {
                if view.profiles_ctl.profile_rename_target.as_deref() == Some(target.as_str()) {
                    view.profiles_ctl.complete_rename(&target);
                    Self::clear_input(&view.profiles_ctl.profile_rename_input.clone(), window, cx);
                }
                if let Some(list) = list {
                    view.profiles_ctl.apply_profile_list(list);
                }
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
        let target = slug.clone();
        self.spawn_profile_mutation(
            cx,
            move |root| profile_service::delete(root, &slug),
            move |view, window, cx, (), list| {
                if view.profiles_ctl.profile_delete_target.as_deref() == Some(target.as_str()) {
                    view.profiles_ctl.complete_delete(&target);
                    Self::clear_input(&view.profiles_ctl.profile_delete_input.clone(), window, cx);
                }
                if let Some(list) = list {
                    view.profiles_ctl.apply_profile_list(list);
                }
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
        let slug = slug.to_string();
        self.spawn_profile_mutation(
            cx,
            move |root| profile_service::set_avatar(root, &slug, current.next()),
            move |view, _window, _cx, _profile, list| {
                if let Some(list) = list {
                    view.profiles_ctl.apply_profile_list(list);
                }
                view.profiles_ctl.profile_message = None;
            },
        );
    }
}
