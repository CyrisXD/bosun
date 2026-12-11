//! Fan-out of change signals and live chat events to connected clients.

use bosun_proto::ChatEvent;
use tokio::sync::broadcast;

#[derive(Debug, Clone)]
pub enum Signal {
    /// Content-free: something under `topic` changed, re-read it.
    Changed(String),
    Chat {
        chat_id: String,
        event: Box<ChatEvent>,
    },
}

#[derive(Clone)]
pub struct Hub {
    tx: broadcast::Sender<Signal>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    pub fn new() -> Self {
        Self { tx: broadcast::channel(1024).0 }
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Signal> {
        self.tx.subscribe()
    }
    pub fn changed(&self, topic: impl Into<String>) {
        let _ = self.tx.send(Signal::Changed(topic.into()));
    }
    pub fn chat(&self, chat_id: &str, event: ChatEvent) {
        let _ = self.tx.send(Signal::Chat { chat_id: chat_id.to_string(), event: Box::new(event) });
    }
}
