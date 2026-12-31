use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use anyhow::{Result, anyhow};
use eframe::egui::Context;

pub(in crate::ui) struct Task<T>(Receiver<Result<T>>);

impl<T: Send + 'static> Task<T> {
    pub(in crate::ui) fn start(
        ctx: &Context,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });

        Self(rx)
    }

    pub(in crate::ui) fn poll(&self) -> Option<Result<T>> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow!("The background task stopped."))),
        }
    }
}
