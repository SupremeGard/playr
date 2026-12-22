mod actions;
mod pin_gate;
mod pin_panel;
mod storage;
#[cfg(all(test, feature = "vistora-tests"))]
pub(crate) mod test_support;
#[cfg(all(test, feature = "vistora-tests"))]
mod tests;

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::app::VistoraView;

impl VistoraView {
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
