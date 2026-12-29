//! Explicit, per-view service registration. The model never chooses an endpoint.
use super::*;
use gpui::{Image, Task};
use std::{pin::Pin, time::Duration};

type Response<T> = std::result::Result<T, String>;
type Pending<T> = Pin<Box<dyn Future<Output = Response<T>> + Send>>;
type Handler<A, T> = Arc<dyn Fn(A) -> Pending<T> + Send + Sync>;

fn handler<A, T, F>(call: impl Fn(A) -> F + Send + Sync + 'static) -> Handler<A, T>
where
    F: Future<Output = Response<T>> + Send + 'static,
{
    Arc::new(move |args| Box::pin(call(args)))
}

/// Async handlers run on GPUI's background pool. Use nonblocking futures and
/// return sanitized user-facing errors. Each view owns its own outstanding work.
#[derive(Default, Clone)]
pub struct Services {
    tools: BTreeMap<String, Handler<Value, Value>>,
    images: Option<Handler<ImageRequest, ImageAsset>>,
    maps: Option<Handler<MapRequest, Arc<MapData>>>,
}

impl Services {
    /// Register a read-only data tool. Validate the untrusted arguments in the handler.
    /// Once a tool is registered, this registry is the complete query allowlist.
    pub fn query<F>(
        mut self,
        name: &str,
        call: impl Fn(Value) -> F + Send + Sync + 'static,
    ) -> Result<Self>
    where
        F: Future<Output = Response<Value>> + Send + 'static,
    {
        crate::answer::check_tool(name)?;
        if self.tools.insert(name.into(), handler(call)).is_some() {
            return Err(Error::Invalid("duplicate query tool"));
        }
        Ok(self)
    }

    pub fn images<F>(mut self, call: impl Fn(ImageRequest) -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = Response<Arc<Image>>> + Send + 'static,
    {
        self.images = Some(handler(move |req| {
            let future = call(req);
            async move { future.await.map(ImageAsset::new) }
        }));
        self
    }

    /// A photo together with an optional attribution page.
    pub fn image_assets<F>(
        mut self,
        call: impl Fn(ImageRequest) -> F + Send + Sync + 'static,
    ) -> Self
    where
        F: Future<Output = Response<ImageAsset>> + Send + 'static,
    {
        self.images = Some(handler(call));
        self
    }

    pub fn maps<F>(mut self, call: impl Fn(MapRequest) -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = Response<Arc<MapData>>> + Send + 'static,
    {
        self.maps = Some(handler(call));
        self
    }
}

#[derive(Default)]
pub(super) struct Jobs {
    services: Services,
    queries: Vec<(Query, Option<Task<()>>)>,
    images: HashMap<ImageRequest, Task<()>>,
    maps: Vec<(MapRequest, Task<()>)>,
}

impl IntelligentUi {
    /// Registered handlers consume their requests instead of also emitting
    /// events. Unconfigured resources can still be handled via UiEvent.
    pub fn with_services(mut self, services: Services) -> Self {
        self.image_requests |= services.images.is_some();
        self.map_requests |= services.maps.is_some();
        self.jobs.services = services;
        self
    }

    /// Restart an active query including an explicitly requested retry.
    pub fn refresh(&mut self, query: &Query, cx: &mut Context<Self>) -> Result<()> {
        let mut draft = self.runtime.clone();
        draft.invalidate(query)?;
        self.replace(draft, false, cx)?;
        self.jobs.queries.retain(|(q, _)| q != query);
        Ok(())
    }

    pub(super) fn retain_services(&mut self) {
        self.jobs.queries.retain(|(q, _)| {
            !self.document.partial && self.document.queries.iter().any(|(active, _)| active == q)
        });
        self.jobs
            .images
            .retain(|req, _| self.images.contains_key(req));
        self.jobs
            .maps
            .retain(|(req, _)| self.maps.iter().any(|(active, _)| active == req));
    }

    pub(super) fn query_events(&mut self, cx: &mut Context<Self>) {
        if self.document.partial {
            return;
        }
        for (q, status) in &self.document.queries {
            if *status != QueryStatus::Pending
                || self.jobs.queries.iter().any(|(active, _)| active == q)
            {
                continue;
            }
            let req = q.clone();
            if self.jobs.services.tools.is_empty() {
                self.jobs.queries.push((req.clone(), None));
                cx.emit(UiEvent::Query(req));
                continue;
            }
            let handler = self.jobs.services.tools.get(&req.tool).cloned();
            let disabled = self
                .options
                .language
                .pick("Unregistered data tool", "未注册此数据工具");
            let bg = cx.background_executor().clone();
            let task = cx.spawn(async move |weak, cx| {
                loop {
                    let reply = if let Some(tool) = handler.clone() {
                        let args = req.args.clone();
                        bg.spawn(async move { tool(args).await }).await
                    } else {
                        Err(disabled.to_string())
                    };
                    let success = reply.is_ok();
                    let active = weak.update(cx, |ui, cx| {
                        match ui.resolve(&req, reply, cx) {
                            Ok(()) => true,
                            Err(Error::StaleQuery) => false,
                            Err(err) => {
                                // Invalid results must not leave the query in the loading state.
                                if let Err(problem) = ui.resolve(&req, Err(err.to_string()), cx) {
                                    ui.report(problem, cx);
                                }
                                false
                            }
                        }
                    });
                    let Some(seconds) = req.refresh_seconds else {
                        break;
                    };
                    if !matches!(active, Ok(true)) || !success {
                        break;
                    }
                    // Wait after completion. A slow request can never overlap itself.
                    bg.timer(Duration::from_secs(seconds)).await;
                }
            });
            self.jobs.queries.push((q.clone(), Some(task)));
        }
    }

    pub(super) fn request_image(&mut self, req: ImageRequest, cx: &mut Context<Self>) {
        let Some(handler) = self.jobs.services.images.clone() else {
            cx.emit(UiEvent::Image(req));
            return;
        };
        let input = req.clone();
        let task = cx.background_spawn(async move { handler(input).await });
        let key = req.clone();
        self.jobs.images.insert(
            key,
            cx.spawn(async move |weak, cx| {
                let reply = task.await;
                let _removed = weak.update(cx, |ui, cx| {
                    if ui.images.contains_key(&req)
                        && let Err(err) = ui.resolve_image_asset(&req, reply, cx)
                    {
                        ui.report(err, cx);
                    }
                });
            }),
        );
    }

    pub(super) fn request_map(&mut self, req: MapRequest, cx: &mut Context<Self>) {
        let Some(handler) = self.jobs.services.maps.clone() else {
            cx.emit(UiEvent::Map(req));
            return;
        };
        let input = req.clone();
        let task = cx.background_spawn(async move { handler(input).await });
        self.jobs.maps.push((
            req.clone(),
            cx.spawn(async move |weak, cx| {
                let reply = task.await;
                let _removed = weak.update(cx, |ui, cx| {
                    if ui.maps.iter().any(|(active, _)| active == &req)
                        && let Err(err) = ui.resolve_map(&req, reply, cx)
                    {
                        ui.report(err, cx);
                    }
                });
            }),
        ));
    }
}
