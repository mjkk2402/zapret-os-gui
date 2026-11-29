//! Forward per-connection upstream diagnostics without exposing proxy secrets.
use tauri::{AppHandle, Emitter};
use tracing::{field::{Field, Visit}, Event, Subscriber};
use tracing_subscriber::{layer::{Context, SubscriberExt}, Layer};

struct Message(String);
impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" { self.0 = format!("{value:?}"); }
    }
}
struct TerminalLayer(AppHandle);
impl<S: Subscriber> Layer<S> for TerminalLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        // Never forward server startup banners, which include proxy secrets.
        if !(meta.target().starts_with("tg_ws_proxy_rs::proxy") || meta.target().starts_with("tg_ws_proxy_rs::ws_client")) { return; }
        let mut message = Message(String::new());
        event.record(&mut message);
        if message.0.is_empty() { return; }
        let level = if *meta.level() <= tracing::Level::WARN { "warn" } else { "info" };
        let _ = self.0.emit("terminal-log", serde_json::json!({"message": format!("Telegram: {}", message.0), "level": level}));
    }
}
pub fn dispatch(app: AppHandle) -> tracing::Dispatch {
    tracing::Dispatch::new(tracing_subscriber::registry().with(TerminalLayer(app)))
}
