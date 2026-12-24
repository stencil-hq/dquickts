//! QuickJS runtime related types.

use super::{
    opaque::Opaque, raw::RawRuntime, Decorators, InterruptHandler, MemoryUsage, PromiseHook,
    RejectionTracker, Suspender,
};
use crate::allocator::Allocator;
#[cfg(feature = "loader")]
use crate::loader::{Loader, Resolver};
use crate::{qjs, result::JobException, Context, Mut, Ref, Result, Weak};
use alloc::{ffi::CString, vec::Vec};
use core::{ptr::NonNull, result::Result as StdResult};
#[cfg(feature = "parallel")]
use std::sync::mpsc::{self, Sender};

/// A weak handle to the runtime.
///
/// Holding onto this struct does not prevent the runtime from being dropped.
#[derive(Clone)]
pub struct WeakRuntime {
    inner: Weak<Mut<RawRuntime>>,
    #[cfg(feature = "parallel")]
    pending_free: Sender<NonNull<qjs::JSContext>>,
}

impl WeakRuntime {
    pub fn try_ref(&self) -> Option<Runtime> {
        self.inner.upgrade().map(|inner| Runtime {
            inner,
            #[cfg(feature = "parallel")]
            pending_free: self.pending_free.clone(),
        })
    }
}

/// QuickJS runtime, entry point of the library.
#[derive(Clone)]
pub struct Runtime {
    pub(crate) inner: Ref<Mut<RawRuntime>>,
    #[cfg(feature = "parallel")]
    pub(crate) pending_free: Sender<NonNull<qjs::JSContext>>,
}

impl Runtime {
    /// Create a new runtime.
    ///
    /// Will generally only fail if not enough memory was available.
    ///
    /// # Features
    /// *If the `"rust-alloc"` feature is enabled the Rust's global allocator will be used in favor of libc's one.*
    pub fn new() -> Result<Self> {
        let opaque = Opaque::new();
        #[cfg(feature = "parallel")]
        let (pending_free, pending_free_recv) = mpsc::channel();
        let rt = unsafe {
            RawRuntime::new(
                opaque,
                #[cfg(feature = "parallel")]
                pending_free_recv,
            )?
        };
        Ok(Self {
            inner: Ref::new(Mut::new(rt)),
            #[cfg(feature = "parallel")]
            pending_free,
        })
    }

    /// Create a new runtime using specified allocator
    ///
    /// Will generally only fail if not enough memory was available.
    pub fn new_with_alloc<A>(allocator: A) -> Result<Self>
    where
        A: Allocator + 'static,
    {
        let opaque = Opaque::new();
        #[cfg(feature = "parallel")]
        let (pending_free, pending_free_recv) = mpsc::channel();
        let rt = unsafe {
            RawRuntime::new_with_allocator(
                opaque,
                allocator,
                #[cfg(feature = "parallel")]
                pending_free_recv,
            )?
        };
        Ok(Self {
            inner: Ref::new(Mut::new(rt)),
            #[cfg(feature = "parallel")]
            pending_free,
        })
    }

    /// Get weak ref to runtime
    pub fn weak(&self) -> WeakRuntime {
        WeakRuntime {
            inner: Ref::downgrade(&self.inner),
            #[cfg(feature = "parallel")]
            pending_free: self.pending_free.clone(),
        }
    }

    /// Set a closure which is called when a promise is created, resolved, or chained.
    #[inline]
    pub fn set_promise_hook(&self, tracker: Option<PromiseHook>) {
        unsafe {
            self.inner.lock().set_promise_hook(tracker);
        }
    }

    /// Set a closure which is called when a Promise is rejected.
    #[inline]
    pub fn set_host_promise_rejection_tracker(&self, tracker: Option<RejectionTracker>) {
        unsafe {
            self.inner
                .lock()
                .set_host_promise_rejection_tracker(tracker);
        }
    }

    /// Set a closure which is regularly called by the engine when it is executing code.
    /// If the provided closure returns `true` the interpreter will raise and uncatchable
    /// exception and return control flow to the caller.
    #[inline]
    pub fn set_interrupt_handler(&self, handler: Option<InterruptHandler>) {
        unsafe {
            self.inner.lock().set_interrupt_handler(handler);
        }
    }

    /// Returns a handle which suspends the running JavaScript of this runtime (see
    /// [`Suspender`]).
    pub fn suspender(&self) -> Suspender {
        self.inner.lock().get_opaque().suspender()
    }

    /// Returns whether an execution is suspended (see [`Suspender`]).
    pub fn is_suspended(&self) -> bool {
        self.inner.lock().is_suspended()
    }

    /// Sets how TypeScript code compiled from now on compiles decorators (default
    /// [`Decorators::Standard`]).
    pub fn set_decorators(&self, decorators: Decorators) {
        self.inner.lock().get_opaque().set_decorators(decorators)
    }

    /// Rebuilds the snapshot `base` (with the delta `delta` applied on top of it if any) in
    /// this runtime, which must have no context. See [`snapshot`](crate::snapshot).
    ///
    /// # Errors
    /// [`Error::Snapshot`](crate::Error::Snapshot) if the snapshot is invalid, comes from
    /// another build of the program, uses other natives, or if the runtime is not empty.
    /// The runtime cannot be used after an error.
    pub fn read_snapshot(
        &self,
        host: &crate::snapshot::SnapshotHost,
        base: &[u8],
        delta: Option<&[u8]>,
    ) -> Result<crate::snapshot::Restored> {
        crate::snapshot::read(self, host, base, delta)
    }

    /// Detaches the base of the delta snapshots (see
    /// [`SnapshotKind::Base`](crate::snapshot::SnapshotKind::Base)): its objects can be
    /// garbage collected again.
    pub fn drop_snapshot_base(&self) {
        unsafe { qjs::JS_DropSnapshotBase(self.inner.lock().rt.as_ptr()) }
    }

    /// Set the module loader
    #[cfg(feature = "loader")]
    #[cfg_attr(feature = "doc-cfg", doc(cfg(feature = "loader")))]
    pub fn set_loader<R, L>(&self, resolver: R, loader: L)
    where
        R: Resolver + 'static,
        L: Loader + 'static,
    {
        unsafe {
            self.inner.lock().set_loader(resolver, loader);
        }
    }

    /// Set the info of the runtime
    pub fn set_info<S: Into<Vec<u8>>>(&self, info: S) -> Result<()> {
        let string = CString::new(info)?;
        unsafe {
            self.inner.lock().set_info(string);
        }
        Ok(())
    }

    /// Set a limit on the max amount of memory the runtime will use.
    ///
    /// Setting the limit to 0 is equivalent to unlimited memory.
    pub fn set_memory_limit(&self, limit: usize) {
        unsafe {
            self.inner.lock().set_memory_limit(limit);
        }
    }

    /// Set a limit on the max size of stack the runtime will use.
    ///
    /// The default values is 256x1024 bytes.
    pub fn set_max_stack_size(&self, limit: usize) {
        unsafe {
            self.inner.lock().set_max_stack_size(limit);
        }
    }

    /// Set a memory threshold for garbage collection.
    pub fn set_gc_threshold(&self, threshold: usize) {
        unsafe {
            self.inner.lock().set_gc_threshold(threshold);
        }
    }

    /// Set debug flags for dumping memory
    ///
    /// The flags are the `JS_DUMP_*` constants of [`qjs`](crate::qjs). They are
    /// ignored unless the engine is built with the dumps, which any of the `dump-*`
    /// features does.
    pub fn set_dump_flags(&self, flags: u64) {
        unsafe {
            self.inner.lock().set_dump_flags(flags);
        }
    }

    /// Manually run the garbage collection.
    ///
    /// Most of QuickJS values are reference counted and
    /// will automatically free themselves when they have no more
    /// references. The garbage collector is only for collecting
    /// cyclic references.
    pub fn run_gc(&self) {
        unsafe {
            self.inner.lock().run_gc();
        }
    }

    /// Get memory usage stats
    pub fn memory_usage(&self) -> MemoryUsage {
        unsafe { self.inner.lock().memory_usage() }
    }

    /// Test for pending jobs
    ///
    /// Returns true when at least one job is pending.
    #[inline]
    pub fn is_job_pending(&self) -> bool {
        self.inner.lock().is_job_pending()
    }

    /// Execute first pending job
    ///
    /// Returns true when job was executed or false when queue is empty or error when exception thrown under execution.
    #[inline]
    pub fn execute_pending_job(&self) -> StdResult<bool, JobException> {
        let mut lock = self.inner.lock();
        lock.update_stack_top();
        lock.execute_pending_job().map_err(|e| {
            let ptr = NonNull::new(e).expect("QuickJS returned null ptr for job error");
            // JS_ExecutePendingJob returns a borrowed context pointer;
            // dup it so Context can own a reference.
            unsafe { qjs::JS_DupContext(ptr.as_ptr()) };
            JobException(unsafe { Context::from_raw(ptr, self.clone()) })
        })
    }

    /// Execute pending jobs in order, including the jobs they enqueue, until none is left or
    /// `max_jobs` were executed (`None`: no limit).
    ///
    /// Same as calling [`Runtime::execute_pending_job`] in a loop, with a single lock of the
    /// runtime and a single call into the engine. Returns the number of executed jobs, or
    /// stops at the first job which threw and returns its error, the jobs after it staying
    /// pending.
    #[inline]
    pub fn execute_pending_jobs(&self, max_jobs: Option<usize>) -> StdResult<usize, JobException> {
        let mut lock = self.inner.lock();
        lock.update_stack_top();
        lock.execute_pending_jobs(max_jobs).map_err(|e| {
            let ptr = NonNull::new(e).expect("QuickJS returned null ptr for job error");
            // JS_ExecutePendingJobs returns a borrowed context pointer;
            // dup it so Context can own a reference.
            unsafe { qjs::JS_DupContext(ptr.as_ptr()) };
            JobException(unsafe { Context::from_raw(ptr, self.clone()) })
        })
    }
}

// Since all functions which use runtime are behind a mutex
// sending the runtime to other threads should be fine.
#[cfg(feature = "parallel")]
unsafe impl Send for Runtime {}
#[cfg(feature = "parallel")]
unsafe impl Send for WeakRuntime {}

// Since a global lock needs to be locked for safe use
// using runtime in a sync way should be safe as
// simultaneous accesses is synchronized behind a lock.
#[cfg(feature = "parallel")]
unsafe impl Sync for Runtime {}
#[cfg(feature = "parallel")]
unsafe impl Sync for WeakRuntime {}

#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn base_runtime() {
        let rt = Runtime::new().unwrap();
        rt.set_info("test runtime").unwrap();
        rt.set_memory_limit(0xFFFF);
        rt.set_gc_threshold(0xFF);
        rt.run_gc();
    }

    #[test]
    fn set_max_stack_size_large_values() {
        let rt = Runtime::new().unwrap();
        rt.set_max_stack_size(usize::MAX);
        let ctx = crate::Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            ctx.eval::<i32, _>("1 + 1").unwrap();
        });
        rt.set_max_stack_size(isize::MAX as usize);
        ctx.with(|ctx| {
            ctx.eval::<i32, _>("1 + 1").unwrap();
        });
        rt.set_max_stack_size(0);
        ctx.with(|ctx| {
            ctx.eval::<i32, _>("1 + 1").unwrap();
        });
        rt.set_max_stack_size(256 * 1024);
        ctx.with(|ctx| {
            ctx.eval::<i32, _>("1 + 1").unwrap();
        });
    }

    #[test]
    fn execute_pending_jobs() {
        let rt = Runtime::new().unwrap();
        let ctx = crate::Context::full(&rt).unwrap();
        assert_eq!(rt.execute_pending_jobs(None).unwrap(), 0);
        ctx.with(|ctx| {
            ctx.eval::<(), _>(
                r#"
                globalThis.log = [];
                Promise.resolve().then(() => {
                    log.push(1);
                    Promise.resolve().then(() => log.push(3));
                });
                Promise.resolve().then(() => log.push(2));
                "#,
            )
            .unwrap();
        });
        assert_eq!(rt.execute_pending_jobs(Some(0)).unwrap(), 0);
        assert_eq!(rt.execute_pending_jobs(Some(1)).unwrap(), 1);
        // the job enqueued by the first one runs too
        assert_eq!(rt.execute_pending_jobs(None).unwrap(), 2);
        assert!(!rt.is_job_pending());
        ctx.with(|ctx| {
            assert_eq!(
                ctx.eval::<crate::StdString, _>("log.join()").unwrap(),
                "1,2,3"
            );
        });
    }

    #[test]
    fn execute_pending_jobs_stops_at_error() {
        use crate::{Exception, Function};

        let rt = Runtime::new().unwrap();
        let ctx = crate::Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            ctx.eval::<(), _>("globalThis.ran = 0; globalThis.f = () => { ran++ };")
                .unwrap();
            let f: Function = ctx.globals().get("f").unwrap();
            let thrower: Function = ctx.eval("() => { throw new Error('boom') }").unwrap();
            f.defer(()).unwrap();
            thrower.defer(()).unwrap();
            f.defer(()).unwrap();
        });
        let err = rt.execute_pending_jobs(None).unwrap_err();
        err.0.with(|ctx| {
            let e = ctx
                .catch()
                .into_object()
                .and_then(Exception::from_object)
                .expect("the job threw an exception");
            assert_eq!(e.message().as_deref(), Some("boom"));
            assert_eq!(ctx.globals().get::<_, i32>("ran").unwrap(), 1);
        });
        assert!(rt.is_job_pending());
        assert_eq!(rt.execute_pending_jobs(None).unwrap(), 1);
        ctx.with(|ctx| {
            assert_eq!(ctx.globals().get::<_, i32>("ran").unwrap(), 2);
        });
    }

    #[test]
    fn context_dropped_while_lock_held() {
        let rt = Runtime::new().unwrap();
        let ctx1 = crate::Context::full(&rt).unwrap();
        let ctx2 = crate::Context::full(&rt).unwrap();

        ctx1.with(|_| {
            drop(ctx2);
        });
    }

    #[test]
    #[cfg(feature = "parallel")]
    fn context_parked_by_other_thread_is_still_freed() {
        use std::sync::{Arc, Barrier};
        use std::{thread, time::Duration};

        let rt = Runtime::new().unwrap();
        let ctx1 = crate::Context::full(&rt).unwrap();
        let ctx2 = crate::Context::full(&rt).unwrap();

        let barrier = Arc::new(Barrier::new(2));
        let barrier_holder = barrier.clone();
        let holder = thread::spawn(move || {
            ctx1.with(|_| {
                barrier_holder.wait();
                thread::sleep(Duration::from_millis(100));
            });
        });

        barrier.wait();
        // The lock is held by the other thread, so this parks rather than
        // freeing. Tearing the runtime down afterwards has to release it;
        // `JS_FreeRuntime` aborts if any context is still alive.
        drop(ctx2);

        holder.join().unwrap();
        drop(rt);
    }

    #[test]
    fn memory_stack_and_interrupt_limits() {
        use alloc::boxed::Box;
        use alloc::sync::Arc;
        use core::sync::atomic::{AtomicUsize, Ordering};

        // Memory limit triggers an exception rather than crashing
        let rt = Runtime::new().unwrap();
        let ctx = crate::Context::full(&rt).unwrap();
        rt.set_memory_limit(1024 * 1024);
        ctx.with(|ctx| {
            let err = ctx
                .eval::<crate::Value, _>("new Uint8Array(16 * 1024 * 1024)")
                .expect_err("allocation above memory limit must fail");
            assert!(matches!(err, crate::Error::Exception));
            let _ = ctx.catch();
        });

        // Stack overflow limit is enforced by js_get_stack_pointer()
        let rt = Runtime::new().unwrap();
        rt.set_max_stack_size(128 * 1024);
        let ctx = crate::Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            let err = ctx
                .eval::<crate::Value, _>("function f(n) { return f(n + 1); } f(0);")
                .expect_err("unbounded recursion must trigger stack overflow");
            assert!(matches!(err, crate::Error::Exception));
            let exc = ctx.catch();
            let msg: crate::StdString = exc
                .as_object()
                .and_then(|o| o.get("message").ok())
                .unwrap_or_default();
            assert!(msg.contains("stack overflow"), "unexpected error: {msg}");
        });

        // Interrupt handler aborts infinite loops
        let rt = Runtime::new().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        rt.set_interrupt_handler(Some(Box::new(move || {
            hits_clone.fetch_add(1, Ordering::Relaxed) >= 3
        })));
        let ctx = crate::Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            let err = ctx
                .eval::<crate::Value, _>("while (true) {}")
                .expect_err("interrupt handler must stop infinite loop");
            assert!(matches!(err, crate::Error::Exception));
            assert!(ctx.has_uncatchable_exception());
            let _ = ctx.catch();
        });
        assert!(hits.load(Ordering::Relaxed) >= 3);
    }

    #[test]
    fn clock_and_random() {
        let rt = Runtime::new().unwrap();
        let ctx = crate::Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            let ok: bool = ctx
                .eval(
                    r#"
                    const now = Date.now();
                    const p0 = performance.now();
                    const r0 = Math.random();
                    const r1 = Math.random();
                    const p1 = performance.now();
                    now > 1700000000000 &&
                        Number.isFinite(performance.timeOrigin) &&
                        Math.abs(now - performance.timeOrigin) < 60000 &&
                        p0 >= 0 &&
                        p1 >= p0 &&
                        r0 >= 0 && r0 < 1 &&
                        r1 >= 0 && r1 < 1 &&
                        r0 !== r1
                    "#,
                )
                .unwrap();
            assert!(ok);
        });
    }

    #[test]
    #[cfg(all(feature = "std", not(target_family = "wasm")))]
    fn atomics_ops_and_wait_notify() {
        use std::thread;

        let rt = Runtime::new().unwrap();
        unsafe { qjs::JS_SetCanBlock(rt.inner.lock().rt.as_ptr(), 1) };
        let ctx = crate::Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            let ok: bool = ctx
                .eval(
                    r#"
                    const sab = new SharedArrayBuffer(32);
                    const i8 = new Int8Array(sab);
                    const i16 = new Int16Array(sab);
                    const i32 = new Int32Array(sab);
                    const i64 = new BigInt64Array(sab);

                    Atomics.store(i8, 0, 5);
                    const a8 = Atomics.add(i8, 0, 3);
                    Atomics.store(i16, 2, 10);
                    const a16 = Atomics.sub(i16, 2, 4);
                    Atomics.store(i32, 2, 0x0f);
                    Atomics.and(i32, 2, 0x06);
                    Atomics.or(i32, 2, 0x10);
                    Atomics.xor(i32, 2, 0x02);
                    const prev32 = Atomics.compareExchange(i32, 2, 0x14, 99);
                    const exch32 = Atomics.exchange(i32, 2, 123);

                    Atomics.store(i64, 2, 100n);
                    const a64 = Atomics.add(i64, 2, 23n);
                    const prev64 = Atomics.compareExchange(i64, 2, 123n, 456n);

                    Atomics.pause();
                    Atomics.pause(1);

                    Atomics.store(i32, 7, 0);
                    const neq = Atomics.wait(i32, 7, 1, 10);
                    const to0 = Atomics.wait(i32, 7, 0, 0);
                    const to10 = Atomics.wait(i32, 7, 0, 10);

                    a8 === 5 && Atomics.load(i8, 0) === 8 &&
                        a16 === 10 && Atomics.load(i16, 2) === 6 &&
                        prev32 === 0x14 && exch32 === 99 && Atomics.load(i32, 2) === 123 &&
                        a64 === 100n && prev64 === 123n && Atomics.load(i64, 2) === 456n &&
                        Atomics.isLockFree(4) && Atomics.isLockFree(8) &&
                        neq === "not-equal" && to0 === "timed-out" && to10 === "timed-out"
                    "#,
                )
                .unwrap();
            assert!(ok);
        });

        // Cross-thread Atomics.wait / Atomics.notify sharing the same backing store
        let shared = [
            core::sync::atomic::AtomicI32::new(0),
            core::sync::atomic::AtomicI32::new(0),
            core::sync::atomic::AtomicI32::new(0),
            core::sync::atomic::AtomicI32::new(0),
        ];
        let ptr_addr = shared.as_ptr() as usize;

        fn attach_sab(ctx: &crate::Ctx<'_>, ptr_addr: usize) {
            unsafe {
                let sab = qjs::JS_NewArrayBuffer(
                    ctx.as_ptr(),
                    ptr_addr as *mut u8,
                    16,
                    None,
                    core::ptr::null_mut(),
                    1,
                );
                let sab = crate::Value::from_js_value(ctx.clone(), sab);
                ctx.globals().set("sab", sab).unwrap();
            }
        }

        let (wait_res, woken) = thread::scope(|s| {
            let waiter = s.spawn(move || {
                let rt = Runtime::new().unwrap();
                unsafe { qjs::JS_SetCanBlock(rt.inner.lock().rt.as_ptr(), 1) };
                let ctx = crate::Context::full(&rt).unwrap();
                ctx.with(|ctx| {
                    attach_sab(&ctx, ptr_addr);
                    ctx.eval::<crate::StdString, _>(
                        r#"
                        const ia = new Int32Array(sab);
                        Atomics.store(ia, 1, 1);
                        Atomics.wait(ia, 0, 0, 5000)
                        "#,
                    )
                    .unwrap()
                })
            });

            let notifier = s.spawn(move || {
                let rt = Runtime::new().unwrap();
                let ctx = crate::Context::full(&rt).unwrap();
                ctx.with(|ctx| {
                    attach_sab(&ctx, ptr_addr);
                    ctx.eval::<i32, _>(
                        r#"
                        const ia = new Int32Array(sab);
                        while (Atomics.load(ia, 1) === 0) {
                            Atomics.pause();
                        }
                        let n = 0;
                        while ((n = Atomics.notify(ia, 0, 1)) === 0) {
                            Atomics.pause();
                        }
                        n
                        "#,
                    )
                    .unwrap()
                })
            });

            (waiter.join().unwrap(), notifier.join().unwrap())
        });
        assert_eq!(wait_res, "ok");
        assert_eq!(woken, 1);
    }
}
