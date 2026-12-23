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
