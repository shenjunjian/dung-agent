//! 共享 tokio Runtime 持有者（codex / opencode 客户端共用）。
//!
//! Runtime::drop 会阻塞等待 worker 退出，**禁止在异步上下文里执行**
//! （否则 tokio 直接 abort，整个 GUI 进程闪退）。最后一个 Arc 引用可能
//! 在任意线程（含 tokio worker）归零，因此 RuntimeCell::drop 把 Runtime
//! 移交给一条专用 std 线程释放，任何归零路径都安全。

use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct SharedRuntime(Arc<RuntimeCell>);

struct RuntimeCell(Mutex<Option<tokio::runtime::Runtime>>);

impl Drop for RuntimeCell {
    fn drop(&mut self) {
        if let Some(rt) = self.0.lock().unwrap().take() {
            std::thread::spawn(move || drop(rt));
        }
    }
}

impl SharedRuntime {
    pub fn new(rt: tokio::runtime::Runtime) -> Self {
        Self(Arc::new(RuntimeCell(Mutex::new(Some(rt)))))
    }

    /// 构建客户端专用 runtime（2 worker，够用且不抢占 UI 线程）。
    pub fn build() -> std::io::Result<Self> {
        Ok(Self::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?,
        ))
    }

    pub fn spawn<F>(&self, fut: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.0.0.lock().unwrap().as_ref().expect("runtime alive").spawn(fut)
    }

    pub fn block_on<F: std::future::Future>(&self, fut: F) -> F::Output {
        self.0.0.lock().unwrap().as_ref().expect("runtime alive").block_on(fut)
    }
}