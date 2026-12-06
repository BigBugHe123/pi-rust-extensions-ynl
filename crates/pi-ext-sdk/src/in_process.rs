//! Dispatcher interface for the in-process ABI adapter.

use tokio::sync::mpsc;

use crate::Extension;

pub use crate::{protocol::Message, server::TransportTool};

pub fn tool_names(extension: &Extension) -> impl Iterator<Item = &str> {
    extension
        .registry
        .tools
        .iter()
        .map(|(spec, _)| spec.name.as_str())
}

pub async fn serve(
    extension: Extension,
    incoming: mpsc::UnboundedReceiver<Message>,
    tools: mpsc::UnboundedReceiver<TransportTool>,
    send: impl FnMut(Message) -> bool + Send + 'static,
) {
    crate::server::serve_messages(extension, incoming, tools, send).await;
}
