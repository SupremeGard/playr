use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::services::profile_service::{self, PinStatus, Profile, ProfileList};
use super::super::state::profiles_state::PinPanelOp;

fn validate_pin_inputs(new_pin: &str, confirm: &str) -> Result<(), String> {
    if new_pin != confirm {
        return Err("PINs do not match".to_string());
    }
    profile_service::validate_new_pin(new_pin).map_err(|error| error.to_string())
}

struct PinPanelCompletion {
    slug: String,
    result: super::super::services::error::Result<Profile>,
    list: Option<ProfileList>,
    success: &'static str,
}

impl VistoraView {
    pub(super) fn clear_pin_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::clear_input(&self.profiles_ctl.profile_pin_current.clone(), window, cx);
        Self::clear_input(&self.profiles_ctl.profile_pin_new.clone(), window, cx);
        Self::clear_input(&self.profiles_ctl.profile_pin_confirm.clone(), window, cx);
    }

    fn apply_pin_panel_result(
        &mut self,
        result: super::super::services::error::Result<Profile>,
        success: &str,
    ) {
        match result {
            Ok(profile) => self.profiles_ctl.apply_pin_success(&profile, success),
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    fn complete_pin_panel_op(
        &mut self,
        done: PinPanelCompletion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.profiles_ctl.finish_pin_panel_op();
        let PinPanelCompletion {
            slug,
            result,
            list,
            success,
        } = done;
        if let Some(list) = list {
            self.profiles_ctl.apply_profile_list(list);
        }
        if self.profiles_ctl.profile_pin_target.as_deref() != Some(slug.as_str()) {
            cx.notify();
            return;
        }
        let cleared = result.is_ok();
        self.apply_pin_panel_result(result, success);
        if cleared {
            self.clear_pin_inputs(window, cx);
        }
        cx.notify();
    }

    fn spawn_pin_panel_op(
        &mut self,
        slug: String,
        success: &'static str,
        work: impl FnOnce(
            Option<&std::path::Path>,
            &str,
        ) -> super::super::services::error::Result<Profile>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        let root = self.profiles_ctl.state_root.clone();
        let task_slug = slug.clone();
        Self::spawn_background_task(
            cx,
            move || {
                let result = work(root.as_deref(), &task_slug);
                let list = result
                    .as_ref()
                    .ok()
                    .map(|_| profile_service::list(root.as_deref()));
                (result, list)
            },
            move |view, window, cx, (result, list)| {
                view.complete_pin_panel_op(
                    PinPanelCompletion {
                        slug,
                        result,
                        list,
                        success,
                    },
                    window,
                    cx,
                );
            },
        );
    }

    pub(super) fn apply_profile_pin(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_pin_target.clone() else {
            return;
        };
        if self.profiles_ctl.pin_panel_busy {
            return;
        }
        let new_pin = Self::raw_input_value(&self.profiles_ctl.profile_pin_new.clone(), cx);
        let confirm = Self::raw_input_value(&self.profiles_ctl.profile_pin_confirm.clone(), cx);
        if self.profiles_ctl.pin_status_for(&slug) == Some(PinStatus::Corrupt) {
            match validate_pin_inputs(&new_pin, &confirm) {
                Ok(()) => {
                    self.profiles_ctl.pin_reset_armed = true;
                    self.profiles_ctl.profile_message = None;
                }
                Err(message) => {
                    self.profiles_ctl.pin_reset_armed = false;
                    self.profiles_ctl.profile_message = Some(message);
                }
            }
            cx.notify();
            return;
        }
        if new_pin != confirm {
            self.profiles_ctl.profile_message = Some("PINs do not match".to_string());
            cx.notify();
            return;
        }
        if !self.profiles_ctl.begin_pin_panel_op() {
            return;
        }
        let op = self.profiles_ctl.pin_panel_op(&slug);
        let current = match op {
            PinPanelOp::Change => {
                Self::raw_input_value(&self.profiles_ctl.profile_pin_current.clone(), cx)
            }
            PinPanelOp::Set => String::new(),
        };
        self.profiles_ctl.profile_message = None;
        cx.notify();
        self.spawn_pin_panel_op(
            slug,
            "PIN updated for",
            move |root, slug| match op {
                PinPanelOp::Change => profile_service::change_pin(root, slug, &current, &new_pin),
                PinPanelOp::Set => profile_service::set_pin(root, slug, &new_pin),
            },
            cx,
        );
    }

    pub(super) fn confirm_reset_profile_pin(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_pin_target.clone() else {
            self.profiles_ctl.pin_reset_armed = false;
            cx.notify();
            return;
        };
        if !self.profiles_ctl.pin_reset_armed {
            return;
        }
        if self.profiles_ctl.pin_status_for(&slug) != Some(PinStatus::Corrupt) {
            self.profiles_ctl.pin_reset_armed = false;
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_panel_busy {
            return;
        }
        let new_pin = Self::raw_input_value(&self.profiles_ctl.profile_pin_new.clone(), cx);
        let confirm = Self::raw_input_value(&self.profiles_ctl.profile_pin_confirm.clone(), cx);
        if let Err(message) = validate_pin_inputs(&new_pin, &confirm) {
            self.profiles_ctl.profile_message = Some(message);
            cx.notify();
            return;
        }
        if !self.profiles_ctl.begin_pin_panel_op() {
            return;
        }
        self.profiles_ctl.profile_message = None;
        cx.notify();
        self.spawn_pin_panel_op(
            slug,
            "PIN updated for",
            move |root, slug| profile_service::set_pin(root, slug, &new_pin),
            cx,
        );
    }

    pub(super) fn cancel_pin_reset_confirmation(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_panel_busy {
            return;
        }
        self.profiles_ctl.pin_reset_armed = false;
        self.profiles_ctl.profile_message = None;
        cx.notify();
    }

    pub(super) fn remove_profile_pin(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_pin_target.clone() else {
            return;
        };
        if !self.profiles_ctl.begin_pin_panel_op() {
            return;
        }
        let current = Self::raw_input_value(&self.profiles_ctl.profile_pin_current.clone(), cx);
        self.profiles_ctl.profile_message = None;
        cx.notify();
        self.spawn_pin_panel_op(
            slug,
            "PIN removed for",
            move |root, slug| profile_service::remove_pin(root, slug, &current),
            cx,
        );
    }
}
