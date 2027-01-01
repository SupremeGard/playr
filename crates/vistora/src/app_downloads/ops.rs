use gpui_kit::AppContext as _;
use gpui_kit::{AsyncApp, Context, Window};

use crate::persistence::{FlushMode, PersistErrorReport, PersistPayload, PersistQueue};
use crate::services::ProfileContext;
use crate::services::downloads_service::{CompletionReceiver, DownloadEntry, ShutdownWaiter};

use super::VistoraView;

pub(crate) async fn join_download_shutdown(shutdown: ShutdownWaiter, cx: &mut AsyncApp) {
    cx.background_spawn(async move {
        #[cfg(all(test, feature = "vistora-tests"))]
        shutdown.await;
        #[cfg(not(all(test, feature = "vistora-tests")))]
        shutdown.wait();
    })
    .await;
}

pub(super) async fn wait_completion<T>(done: CompletionReceiver<T>, cx: &mut AsyncApp) -> Option<T>
where
    T: Send + 'static,
{
    #[cfg(all(test, feature = "vistora-tests"))]
    {
        let _ = cx;
        done.await.ok()
    }
    #[cfg(not(all(test, feature = "vistora-tests")))]
    {
        cx.background_spawn(async move { done.wait_blocking().ok() })
            .await
    }
}

pub(super) fn spawn_completion<T, G>(
    cx: &mut Context<VistoraView>,
    done: CompletionReceiver<T>,
    on_done: G,
) where
    T: Send + 'static,
    G: FnOnce(&mut VistoraView, T, &mut Context<VistoraView>) + 'static,
{
    let task = cx.spawn(async move |this, cx| {
        let Some(value) = wait_completion(done, cx).await else {
            return;
        };
        let _ = this.update(cx, |view, cx| on_done(view, value, cx));
    });
    task.detach();
}

pub(super) fn spawn_completion_with_closed<T, G, C>(
    cx: &mut Context<VistoraView>,
    done: CompletionReceiver<T>,
    on_done: G,
    on_closed: C,
) where
    T: Send + 'static,
    G: FnOnce(&mut VistoraView, T, &mut Context<VistoraView>) + 'static,
    C: FnOnce(T) + 'static,
{
    let task = cx.spawn(async move |this, cx| {
        let Some(value) = wait_completion(done, cx).await else {
            return;
        };
        let mut pending = Some(value);
        let updated = this.update(cx, |view, cx| {
            if let Some(value) = pending.take() {
                on_done(view, value, cx);
            }
        });
        if updated.is_err()
            && let Some(value) = pending
        {
            on_closed(value);
        }
    });
    task.detach();
}

pub(super) fn spawn_window_completion<T, G>(
    cx: &mut Context<VistoraView>,
    done: CompletionReceiver<T>,
    on_done: G,
) where
    T: Send + 'static,
    G: FnOnce(&mut VistoraView, T, &mut Window, &mut Context<VistoraView>) + 'static,
{
    let task = cx.spawn(async move |this, cx| {
        let Some(value) = wait_completion(done, cx).await else {
            return;
        };
        let _ = this.update_in(cx, |view, window, cx| {
            on_done(view, value, window, cx);
        });
    });
    task.detach();
}

pub(super) fn spawn_download_job<T, F, G>(
    runtime: &crate::services::downloads_service::DownloadRuntime,
    cx: &mut Context<VistoraView>,
    job: F,
    on_done: G,
) -> bool
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
    G: FnOnce(&mut VistoraView, T, &mut Context<VistoraView>) + 'static,
{
    let Some(done) = runtime.spawn_blocking(job) else {
        return false;
    };
    spawn_completion(cx, done, on_done);
    true
}

pub(super) fn spawn_download_window_job<T, F, G>(
    runtime: &crate::services::downloads_service::DownloadRuntime,
    cx: &mut Context<VistoraView>,
    job: F,
    on_done: G,
) -> bool
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
    G: FnOnce(&mut VistoraView, T, &mut Window, &mut Context<VistoraView>) + 'static,
{
    let Some(done) = runtime.spawn_blocking(job) else {
        return false;
    };
    spawn_window_completion(cx, done, on_done);
    true
}

pub(crate) fn flush_downloads_snapshot(
    queue: &PersistQueue,
    ctx: &ProfileContext,
    entries: Vec<DownloadEntry>,
) -> Option<(PersistErrorReport, String)> {
    let _ = queue.schedule(
        ctx,
        PersistPayload::Downloads(entries),
        PersistErrorReport::Downloads,
    );
    queue.flush_pending(FlushMode::Write)
}
