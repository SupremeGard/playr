mod actions;
mod pin_gate;
mod pin_panel;
mod storage;
#[cfg(all(test, feature = "vistora-tests"))]
pub(crate) mod test_support;
#[cfg(all(test, feature = "vistora-tests"))]
mod tests;

use std::path::Path;

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::app::VistoraView;
use super::services::error::Result;
use super::services::profile_service::{self, ProfileList};

pub(crate) struct ProfileMutation<T> {
    pub(crate) result: Result<T>,
    pub(crate) list: Option<ProfileList>,
}

impl<T> ProfileMutation<T> {
    pub(crate) fn run(root: Option<&Path>, work: impl FnOnce(Option<&Path>) -> Result<T>) -> Self {
        let result = work(root);
        let list = result.as_ref().ok().map(|_| profile_service::list(root));
        Self { result, list }
    }
}

impl VistoraView {
    pub(crate) fn spawn_profile_mutation<T, W, S>(
        &mut self,
        cx: &mut Context<Self>,
        work: W,
        on_success: S,
    ) where
        T: Send + 'static,
        W: FnOnce(Option<&Path>) -> Result<T> + Send + 'static,
        S: FnOnce(&mut Self, &mut Window, &mut Context<Self>, T, Option<ProfileList>) + 'static,
    {
        let root = self.profiles_ctl.state_root.clone();
        if !self.profiles_ctl.begin_profile_mutation() {
            return;
        }
        Self::spawn_background_task(
            cx,
            move || ProfileMutation::run(root.as_deref(), work),
            move |view, window, cx, mutation| {
                view.profiles_ctl.finish_profile_mutation();
                match mutation.result {
                    Ok(value) => on_success(view, window, cx, value, mutation.list),
                    Err(error) => view.profiles_ctl.profile_message = Some(error.to_string()),
                }
                cx.notify();
            },
        );
    }

    pub(crate) fn spawn_background_task<T, F, A>(cx: &mut Context<Self>, work: F, apply: A)
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
        A: FnOnce(&mut Self, &mut Window, &mut Context<Self>, T) + 'static,
    {
        let task = cx.spawn(async move |this, cx| {
            let output = cx.background_spawn(async move { work() }).await;
            let updated = this.update_in(cx, move |view, window, cx| {
                apply(view, window, cx, output);
            });
            if updated.is_err() {
                tracing::debug!("background task completion ignored: view closed");
            }
        });
        task.detach();
    }

    pub(crate) fn raw_input_value(input: &Entity<InputState>, cx: &mut Context<Self>) -> String {
        input.read(cx).value().to_string()
    }

    pub(crate) fn input_value(input: &Entity<InputState>, cx: &mut Context<Self>) -> String {
        input.read(cx).value().trim().to_string()
    }

    pub(crate) fn clear_input(
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
    }
}
