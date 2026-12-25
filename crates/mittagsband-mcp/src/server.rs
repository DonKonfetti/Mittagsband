//! Protokoll: Werkzeuge und Handbuch anbieten, Aufrufe außerhalb des Verbindungsthreads
//! beantworten, Abbrüche weiterreichen.
use crate::{guide, tools};
use mittagsband_core::{
    application::{Error, Service, describe},
    context::{Cancelled, Context, DeadlineExceeded},
    journal,
};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
        Implementation, ListResourcesResult, ListToolsResult, PaginatedRequestParams,
        ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
        ResourceContents, ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::task::{JoinError, JoinHandle};

/// Codex wartet von sich aus höchstens 60 Sekunden; so erfährt der Agent noch den Grund.
const BUDGET: Duration = Duration::from_secs(45);
/// So viel länger darf ein Aufruf dauern, der das Zeitlimit nicht selbst bemerkt, etwa weil das
/// Betriebssystem beim Lesen einer Datei hängt.
const GRACE: Duration = Duration::from_secs(5);
/// Werkzeuge und Handbuch ändern sich nur mit dem Programm.
const FRESH_MS: u64 = 3_600_000;
const MARKDOWN: &str = "text/markdown";

pub struct Server {
    service: Arc<Service>,
}

impl Server {
    pub fn new(service: Service) -> Self {
        Self {
            service: Arc::new(service),
        }
    }

    async fn answer(
        &self,
        tool: &'static tools::Entry,
        input: String,
        context: &RequestContext<RoleServer>,
    ) -> CallToolResult {
        let ctx = Context::background().with_timeout(BUDGET);
        let service = self.service.clone();
        let inner = ctx.clone();
        let started = Instant::now();
        let task = tokio::task::spawn_blocking(move || {
            let result = (tool.answer)(&service, &inner, &input);
            journal::finished(tool.name, started, &result);
            result
        });
        let error = match finish(task, &ctx, context.ct.cancelled(), BUDGET + GRACE).await {
            Outcome::Finished(Ok(Ok(text))) => {
                return CallToolResult::success(vec![ContentBlock::text(text)]);
            }
            Outcome::Finished(Ok(Err(error))) => describe(&error),
            Outcome::Finished(Err(_)) => {
                // Den Ort des Absturzes hält bereits der Panic-Hook fest.
                tracing::error!(vorgang = tool.name, "Vorgang abgestürzt");
                Error::new("internal", "Der Vorgang wurde unerwartet beendet.")
            }
            Outcome::Cancelled => describe(&Cancelled.into()),
            Outcome::Overdue => {
                tracing::warn!(vorgang = tool.name, "Vorgang reagiert nicht");
                describe(&DeadlineExceeded.into())
            }
        };
        let text = tools::Failure::new(error).text();
        CallToolResult::error(vec![ContentBlock::text(text)])
    }
}

#[derive(Debug)]
enum Outcome<T> {
    Finished(Result<T, JoinError>),
    Cancelled,
    Overdue,
}

/// Wartet auf einen Vorgang, aber nie länger als `patience`. Ein hängender Vorgang läuft im
/// Hintergrund aus; er liest nur und hinterlässt nichts.
async fn finish<T>(
    task: JoinHandle<T>,
    ctx: &Context,
    cancelled: impl Future<Output = ()>,
    patience: Duration,
) -> Outcome<T> {
    let outcome = tokio::select! {
        result = task => return Outcome::Finished(result),
        () = cancelled => Outcome::Cancelled,
        () = tokio::time::sleep(patience) => Outcome::Overdue,
    };
    ctx.cancel();
    outcome
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources();
        let program = Implementation::new("mittagsband", env!("CARGO_PKG_VERSION"));
        ServerConfig::new(capabilities.build())
            .with_server_info(program.with_title("Mittagsband – Kursplanung"))
            .with_instructions(guide::INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = tools::TOOLS.iter().map(tools::Entry::describe).collect();
        Ok(ListToolsResult::with_all_items(tools)
            .with_ttl_ms(FRESH_MS)
            .with_cache_scope(CacheScope::Public))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(tool) = tools::TOOLS.iter().find(|tool| tool.name == request.name) else {
            return Err(ErrorData::invalid_params(
                "Dieses Werkzeug gibt es nicht.",
                None,
            ));
        };
        let input = serde_json::to_string(&request.arguments.unwrap_or_default())
            .map_err(|_| ErrorData::invalid_params("Die Angaben sind nicht lesbar.", None))?;
        Ok(self.answer(tool, input, &context).await.into())
    }

    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let topics = guide::Topic::ALL.map(|topic| {
            Resource::new(format!("{}{}", guide::URI, topic.name()), topic.name())
                .with_title(topic.title())
                .with_mime_type(MARKDOWN)
        });
        Ok(ListResourcesResult::with_all_items(topics.into())
            .with_ttl_ms(FRESH_MS)
            .with_cache_scope(CacheScope::Public))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let Some(topic) = tools::guide_topic(&request.uri) else {
            return Err(ErrorData::resource_not_found(
                "Dieses Thema gibt es nicht.",
                None,
            ));
        };
        let contents = ResourceContents::text(topic.text(), request.uri).with_mime_type(MARKDOWN);
        Ok(ReadResourceResult::new(vec![contents]).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Ein Vorgang, der weder Abbruch noch Zeitlimit bemerkt, hält die Antwort nicht auf.
    #[test]
    fn an_answer_never_waits_for_a_blocked_task() {
        const LONG: Duration = Duration::from_secs(60);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let started = Instant::now();
            for (patience, stopped) in [(LONG, true), (Duration::from_millis(20), false)] {
                let ctx = Context::background();
                let (release, blocked) = mpsc::channel::<()>();
                let task = tokio::task::spawn_blocking(move || blocked.recv());
                let cancelled = async {
                    if !stopped {
                        std::future::pending::<()>().await;
                    }
                };
                match finish(task, &ctx, cancelled, patience).await {
                    Outcome::Cancelled => assert!(stopped),
                    Outcome::Overdue => assert!(!stopped),
                    Outcome::Finished(_) => panic!("Der Vorgang ist noch blockiert"),
                }
                assert!(ctx.is_cancelled());
                drop(release);
            }
            assert!(started.elapsed() < LONG / 2);

            let ctx = Context::background();
            let task = tokio::task::spawn_blocking(|| 7);
            let outcome = finish(task, &ctx, std::future::pending(), LONG).await;
            assert!(matches!(outcome, Outcome::Finished(Ok(7))));
            assert!(!ctx.is_cancelled());
        });
    }
}
