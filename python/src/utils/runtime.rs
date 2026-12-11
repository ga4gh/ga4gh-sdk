//! Python I/O runs without the GIL on a process-lifetime runtime.
//!
//! Multi-thread runtime drivers remain alive between calls, retaining HTTP pools.
//! Only owned Rust data crosses the GIL boundary. Convert errors to strings there
//! (the current SDK's boxed errors are not Send); create Python exceptions after
//! reacquiring the GIL. No Python callbacks or borrowed Python objects run here, except
//! token providers, which take the GIL on a blocking thread of the runtime (see
//! `Configuration.set_token_provider()`).
//!
//! Synchronous calls block on the runtime with [`io`]. Asynchronous calls run on the same
//! runtime as `asyncio` futures, with [`future_into_py`].
use pyo3::{exceptions::PyRuntimeError, prelude::*};
use std::future::Future;
use std::sync::{Arc, OnceLock};
use tokio::runtime::Runtime;
use tokio::sync::{oneshot, Semaphore};

static RUNTIME: OnceLock<Result<Runtime, std::io::Error>> = OnceLock::new();

/// The process-lifetime runtime, started on first use.
fn runtime() -> Result<&'static Runtime, String> {
    started(RUNTIME.get_or_init(Runtime::new), "async runtime")
}

/// The runtime that `build` gave, or why `what` couldn't be started.
fn started<'a>(
    build: &'a Result<Runtime, std::io::Error>,
    what: &str,
) -> Result<&'a Runtime, String> {
    build
        .as_ref()
        .map_err(|e| format!("Cannot start {what}: {e}"))
}

/// The runtime, also handed to `pyo3-async-runtimes` for [`future_into_py`].
fn shared_runtime() -> Result<&'static Runtime, String> {
    static SHARED: OnceLock<()> = OnceLock::new();
    let runtime = runtime()?;
    SHARED.get_or_init(|| {
        // Fails only if `pyo3-async-runtimes` already has a runtime: no call in this crate
        // starts one before this.
        let _ = pyo3_async_runtimes::tokio::init_with_runtime(runtime);
    });
    Ok(runtime)
}

pub fn io<T: Send>(
    py: Python<'_>,
    operation: impl FnOnce(&Runtime) -> Result<T, String> + Send,
) -> PyResult<T> {
    py.detach(|| operation(runtime()?))
        .map_err(PyRuntimeError::new_err)
}

/// Runs a call of a Rust client with [`io`]: `call` builds the request's future without the
/// GIL. Its errors raise `RuntimeError` with `Failed to <what>: <error>`.
pub fn request<T, F, Fut, E>(py: Python<'_>, what: &str, call: F) -> PyResult<T>
where
    T: Send,
    F: FnOnce() -> Fut + Send,
    Fut: Future<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    io(py, |rt| {
        rt.block_on(call())
            .map_err(|error| format!("Failed to {what}: {error}"))
    })
}

/// How many async calls run at once; further calls wait for a slot.
pub const ASYNC_CALL_THREADS: usize = 256;

/// The name of the threads that run async calls.
const ASYNC_CALL_THREAD_NAME: &str = "ga4gh-async-call";

/// The pool of threads for [`spawn_io`]: the blocking pool of a runtime of its own.
///
/// It is separate from the blocking pool of [`runtime`], which the SDK's requests need
/// themselves, for example for DNS lookups: calls that wait there can't starve them.
fn call_threads() -> Result<&'static Runtime, String> {
    static CALLS: OnceLock<Result<Runtime, std::io::Error>> = OnceLock::new();
    let build = CALLS.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(ASYNC_CALL_THREADS)
            .thread_name(ASYNC_CALL_THREAD_NAME)
            .build()
    });
    started(build, "async call threads")
}

fn call_slots() -> Arc<Semaphore> {
    static SLOTS: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SLOTS
        .get_or_init(|| Arc::new(Semaphore::new(ASYNC_CALL_THREADS)))
        .clone()
}

/// Runs the future that `make` creates unless `cancelled` resolves first.
///
/// `cancelled` resolves when its sender is dropped with the future of [`spawn_io`], so the
/// error of a cancelled call reaches no caller.
async fn run_until_cancelled<F, Fut, T>(
    make: F,
    cancelled: oneshot::Receiver<()>,
) -> Result<T, String>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    tokio::select! {
        biased;
        _ = cancelled => Err("The request was cancelled".to_owned()),
        // Construct the SDK future only after the cancellation branch is checked.
        result = async move { make().await } => result,
    }
}

/// Runs the future that `make` creates on the runtime and gives its result.
///
/// The SDK's futures are not `Send` (they hold boxed errors across awaits), so they can't
/// be spawned as tasks. Each one runs in a thread of its own pool instead (up to
/// [`ASYNC_CALL_THREADS`] at once), which blocks on it on the runtime. Further calls wait
/// for a slot before entering the blocking pool. The future that this function returns is
/// `Send`; dropping it drops the SDK's future, which cancels its request, or skips the call
/// if it hasn't started yet.
pub async fn spawn_io<F, Fut, T>(make: F) -> Result<T, String>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + 'static,
    T: Send + 'static,
{
    spawn_io_with_slots(make, call_slots()).await
}

/// [`spawn_io`] with the call pool `slots`: waits for a slot, then runs the
/// call on the call threads; a closed pool fails the call without running it.
async fn spawn_io_with_slots<F, Fut, T>(make: F, slots: Arc<Semaphore>) -> Result<T, String>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + 'static,
    T: Send + 'static,
{
    let runtime = runtime()?;
    // A cancelled waiter leaves this queue without scheduling a blocking task.
    let slot = slots
        .acquire_owned()
        .await
        .map_err(|_| "The async call pool is closed".to_owned())?;
    // Dropped with the returned future, which ends the `select!` below.
    let (_cancel, cancelled) = oneshot::channel::<()>();
    let task = call_threads()?.spawn_blocking(move || {
        let _slot = slot;
        runtime.block_on(run_until_cancelled(make, cancelled))
    });
    match task.await {
        Ok(result) => result,
        Err(error) => Err(format!("The request failed: {error}")),
    }
}

/// Runs `future` on the runtime and returns an `asyncio.Future` of the running event loop.
///
/// The future runs without the GIL. Cancelling the `asyncio.Future` drops it. Raises
/// `RuntimeError` if no event loop is running.
pub fn future_into_py<F, T>(py: Python<'_>, future: F) -> PyResult<Bound<'_, PyAny>>
where
    F: Future<Output = PyResult<T>> + Send + 'static,
    T: for<'p> IntoPyObject<'p> + Send + 'static,
{
    shared_runtime().map_err(PyRuntimeError::new_err)?;
    pyo3_async_runtimes::tokio::future_into_py(py, future)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn spawn_io_runs_futures_that_are_not_send() {
        let result = runtime().unwrap().block_on(spawn_io(|| async {
            let value = Rc::new(5); // Not `Send`, and held across the await.
            tokio::task::yield_now().await;
            Ok(*value)
        }));
        assert_eq!(result, Ok(5));
    }

    struct SetOnDrop(Arc<AtomicBool>);

    impl Drop for SetOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    async fn wait_for_release(
        guard: SetOnDrop,
        started: oneshot::Sender<()>,
        release: oneshot::Receiver<()>,
    ) -> Result<(), String> {
        let _guard = guard;
        let _ = started.send(());
        let _ = release.await;
        Ok(())
    }

    fn call_factory(
        flag: Arc<AtomicBool>,
    ) -> impl FnOnce() -> std::future::Ready<Result<(), String>> {
        move || {
            flag.store(true, Ordering::SeqCst);
            std::future::ready(Ok(()))
        }
    }

    #[test]
    fn spawn_io_leaves_the_blocking_pool_of_the_runtime_to_requests() {
        let names = runtime().unwrap().block_on(spawn_io(|| async {
            let call = std::thread::current().name().map(str::to_owned);
            // Such as the DNS lookups of the SDK's requests.
            let request =
                tokio::task::spawn_blocking(|| std::thread::current().name().map(str::to_owned))
                    .await
                    .unwrap();
            Ok((call, request))
        }));
        let (call, request) = names.unwrap();
        assert_eq!(call.as_deref(), Some(ASYNC_CALL_THREAD_NAME));
        assert_ne!(request.as_deref(), Some(ASYNC_CALL_THREAD_NAME));
    }

    #[test]
    fn dropping_spawn_io_drops_its_future() {
        let completed = Arc::new(AtomicBool::new(false));
        let (started_tx, _started_rx) = oneshot::channel::<()>();
        let (release_tx, release_rx) = oneshot::channel::<()>();
        let _ = release_tx.send(());
        let finished = runtime().unwrap().block_on(spawn_io({
            let flag = completed.clone();
            move || wait_for_release(SetOnDrop(flag), started_tx, release_rx)
        }));
        assert_eq!(finished, Ok(()));
        assert!(completed.load(Ordering::SeqCst));

        let dropped = Arc::new(AtomicBool::new(false));
        let flag = dropped.clone();
        let (started, started_rx) = oneshot::channel::<()>();
        let (hold_tx, hold_rx) = oneshot::channel::<()>();
        let call = spawn_io(move || wait_for_release(SetOnDrop(flag), started, hold_rx));
        runtime().unwrap().block_on(async {
            tokio::pin!(call);
            tokio::select! {
                _ = &mut call => panic!("the pending future finished"),
                _ = started_rx => {}
            }
        });
        drop(hold_tx);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dropped.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "the future is still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn failed_runtime_start_names_what_could_not_start() {
        let build = Err(std::io::Error::other("no threads left"));
        assert_eq!(
            started(&build, "async call threads").err().as_deref(),
            Some("Cannot start async call threads: no threads left")
        );
    }

    #[test]
    fn closed_call_pool_rejects_calls_without_running_them() {
        let slots = Arc::new(Semaphore::new(1));
        slots.close();
        // The call would succeed if it ran.
        let call = spawn_io_with_slots(|| std::future::ready(Ok(())), slots);
        let result = runtime().unwrap().block_on(call);
        assert_eq!(result, Err("The async call pool is closed".to_owned()));
    }

    #[test]
    fn panicking_call_fails_the_request() {
        let call =
            spawn_io(|| -> std::future::Ready<Result<(), String>> { panic!("the call panicked") });
        let error = runtime().unwrap().block_on(call).unwrap_err();
        assert!(error.starts_with("The request failed: "), "{error}");
        assert!(error.contains("panicked"), "{error}");
    }

    #[test]
    fn async_calls_share_the_runtime_of_sync_calls() {
        let runtime = shared_runtime().unwrap();
        assert!(std::ptr::eq(
            pyo3_async_runtimes::tokio::get_runtime(),
            runtime
        ));
    }

    #[test]
    fn cancellation_before_start_does_not_construct_the_call() {
        let constructed = Arc::new(AtomicBool::new(false));
        let (cancel, cancelled) = oneshot::channel::<()>();
        drop(cancel);
        let result = runtime().unwrap().block_on(run_until_cancelled(
            call_factory(constructed.clone()),
            cancelled,
        ));
        assert_eq!(result, Err("The request was cancelled".to_owned()));
        assert!(!constructed.load(Ordering::SeqCst));

        let completed = Arc::new(AtomicBool::new(false));
        let (_keep, pending) = oneshot::channel::<()>();
        let ok = runtime().unwrap().block_on(run_until_cancelled(
            call_factory(completed.clone()),
            pending,
        ));
        assert_eq!(ok, Ok(()));
        assert!(completed.load(Ordering::SeqCst));
    }

    #[test]
    fn cancellation_while_waiting_for_a_slot_does_not_queue_a_call() {
        let slots = Arc::new(Semaphore::new(1));
        let constructed = Arc::new(AtomicBool::new(false));
        runtime().unwrap().block_on(async {
            let slot = slots.clone().acquire_owned().await.unwrap();
            let mut call = Box::pin(spawn_io_with_slots(
                call_factory(constructed.clone()),
                slots,
            ));
            tokio::select! {
                biased;
                result = &mut call => panic!("call ran without a slot: {result:?}"),
                _ = tokio::task::yield_now() => {}
            }
            drop(call);
            drop(slot);
            tokio::task::yield_now().await;
        });
        assert!(!constructed.load(Ordering::SeqCst));
    }
}
