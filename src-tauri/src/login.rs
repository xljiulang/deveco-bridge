use deveco_bridge::deveco_api::{LoginCallback, LoginSession};
use std::time::Duration;

pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(120);

pub enum LoginOutcome {
    Success,
    Cancelled,
    Failed(String),
}

pub enum LoginWaitOutcome {
    Callback(LoginCallback),
    Cancelled,
    TimedOut,
    Failed(String),
}

struct LoginInner {
    in_progress: bool,
    generation: u64,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
}

pub struct LoginTicket {
    pub generation: u64,
    pub cancel: tokio::sync::oneshot::Receiver<()>,
}

pub struct LoginState {
    inner: tokio::sync::Mutex<LoginInner>,
}

impl Default for LoginState {
    fn default() -> Self {
        Self {
            inner: tokio::sync::Mutex::new(LoginInner {
                in_progress: false,
                generation: 0,
                cancel: None,
            }),
        }
    }
}

impl LoginState {
    pub async fn try_begin(&self) -> Option<LoginTicket> {
        let mut inner = self.inner.lock().await;
        if inner.in_progress {
            return None;
        }
        inner.in_progress = true;
        inner.generation = inner.generation.wrapping_add(1);
        let (cancel, receiver) = tokio::sync::oneshot::channel();
        inner.cancel = Some(cancel);
        Some(LoginTicket {
            generation: inner.generation,
            cancel: receiver,
        })
    }

    pub async fn in_progress(&self) -> bool {
        self.inner.lock().await.in_progress
    }

    pub async fn is_current(&self, generation: u64) -> bool {
        let inner = self.inner.lock().await;
        inner.in_progress && inner.generation == generation
    }

    pub async fn finish(&self, generation: u64) -> bool {
        let mut inner = self.inner.lock().await;
        if !inner.in_progress || inner.generation != generation {
            return false;
        }
        inner.in_progress = false;
        inner.cancel = None;
        true
    }

    pub async fn finish_with<T>(&self, generation: u64, action: impl FnOnce() -> T) -> Option<T> {
        let mut inner = self.inner.lock().await;
        if !inner.in_progress || inner.generation != generation {
            return None;
        }
        inner.in_progress = false;
        inner.cancel = None;
        Some(action())
    }

    pub async fn cancel(&self) -> bool {
        let mut inner = self.inner.lock().await;
        if !inner.in_progress {
            return false;
        }
        inner.in_progress = false;
        inner.generation = inner.generation.wrapping_add(1);
        if let Some(cancel) = inner.cancel.take() {
            let _ = cancel.send(());
        }
        true
    }
}

pub async fn wait_for_login_callback(
    session: LoginSession,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    timeout: Duration,
) -> LoginWaitOutcome {
    tokio::select! {
        _ = &mut cancel => LoginWaitOutcome::Cancelled,
        result = tokio::time::timeout(timeout, session.wait_for_callback()) => match result {
            Ok(Ok(callback)) => LoginWaitOutcome::Callback(callback),
            Ok(Err(error)) => LoginWaitOutcome::Failed(error.to_string()),
            Err(_) => LoginWaitOutcome::TimedOut,
        },
    }
}

pub fn login_user_message(error: &str) -> String {
    if error.contains("中国区") {
        "仅支持中国区华为账号".to_string()
    } else if error.contains("回调端口") || error.contains("浏览器") {
        "无法打开系统浏览器，请检查默认浏览器设置".to_string()
    } else {
        "华为账号登录失败，请重新登录".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn login_state_serializes_cancel_and_stale_finishes() {
        let state = LoginState::default();
        let LoginTicket {
            generation: first_generation,
            cancel: first_cancel,
        } = state.try_begin().await.expect("first login should start");
        assert!(state.try_begin().await.is_none());

        assert!(state.cancel().await);
        assert!(first_cancel.await.is_ok());
        assert!(!state.is_current(first_generation).await);
        assert!(!state.finish(first_generation).await);

        let second = state.try_begin().await.expect("second login should start");
        assert!(second.generation > first_generation);
        assert!(!state.finish(first_generation).await);
        assert!(state.finish(second.generation).await);
        assert!(!state.in_progress().await);
    }

    #[tokio::test]
    async fn login_finish_with_runs_only_for_the_current_login() {
        let state = LoginState::default();
        let first = state.try_begin().await.unwrap();
        assert!(state.cancel().await);
        assert!(state.finish_with(first.generation, || 1).await.is_none());

        let second = state.try_begin().await.unwrap();
        assert_eq!(state.finish_with(second.generation, || 2).await, Some(2));
    }

    #[tokio::test]
    async fn login_wait_times_out_without_callback() {
        let session = LoginSession::bind("http://localhost").await.unwrap();
        let (_cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();

        let outcome = wait_for_login_callback(session, cancel_rx, Duration::from_millis(20)).await;

        assert!(matches!(outcome, LoginWaitOutcome::TimedOut));
    }

    #[tokio::test]
    async fn login_wait_can_be_cancelled() {
        let session = LoginSession::bind("http://localhost").await.unwrap();
        let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(wait_for_login_callback(
            session,
            cancel_rx,
            Duration::from_secs(5),
        ));

        cancel_tx.send(()).unwrap();

        assert!(matches!(task.await.unwrap(), LoginWaitOutcome::Cancelled));
    }
}
