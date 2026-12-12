use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Result;
use http_body_util::BodyExt;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use novel_core::Novel;
use novel_core::config::SiteConfig;
use salvo::http::header;
use salvo::prelude::*;
use salvo::sse::{SseEvent, SseKeepAlive};
use tokio::sync::{broadcast, mpsc, watch};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use tracing::{info, warn};

const DEBOUNCE_MS: u64 = 200;
const LIVERELOAD_JS: &str = "new EventSource('/__livereload').onmessage = () => location.reload();";
const LIVERELOAD_TAG: &str = r#"<script src="/__livereload.js"></script>"#;

struct ReloadEvents(broadcast::Sender<()>);

#[handler]
impl ReloadEvents {
    async fn handle(&self, res: &mut Response) {
        let stream = BroadcastStream::new(self.0.subscribe()).filter_map(|event| {
            event
                .ok()
                .map(|_| Ok::<_, salvo::Error>(SseEvent::default().text("reload")))
        });
        SseKeepAlive::new(stream).stream(res);
    }
}

#[handler]
async fn livereload_js(res: &mut Response) {
    res.render(Text::Js(LIVERELOAD_JS));
}

#[derive(Clone)]
struct Output {
    dir: PathBuf,
    base: String,
}

struct LocalFiles {
    output: watch::Receiver<Output>,
    live_reload: bool,
}

#[handler]
impl LocalFiles {
    async fn handle(
        &self,
        req: &mut Request,
        depot: &mut Depot,
        res: &mut Response,
        ctrl: &mut FlowCtrl,
    ) {
        let output = self.output.borrow().clone();
        let base = output.base.trim_matches('/');
        if !base.is_empty() {
            let tail = req.params().tail().unwrap_or("").trim_start_matches('/');
            if req.uri().path() == "/" {
                res.render(Redirect::temporary(format!("/{base}/")));
                return;
            }
            let Some(relative) = tail.strip_prefix(base).and_then(|rest| {
                if rest.is_empty() {
                    Some("")
                } else {
                    rest.strip_prefix('/')
                }
            }) else {
                res.status_code(StatusCode::NOT_FOUND);
                return;
            };
            let relative = relative.to_owned();
            // Replace the local catch-all capture with the path inside this mount.
            *req.params_mut() = Default::default();
            req.params_mut().insert("**path", relative);
        }

        // Read HTML from the same directory-confined static handler used by preview.
        // Live documents need the complete, uncompressed body for script injection.
        let path = req.uri().path();
        let inject = self.live_reload && (path.ends_with('/') || path.ends_with(".html"));
        if inject {
            for name in [
                header::ACCEPT_ENCODING,
                header::RANGE,
                header::IF_NONE_MATCH,
                header::IF_MODIFIED_SINCE,
            ] {
                req.headers_mut().remove(name);
            }
        }
        novel_core::serve::static_files(&output.dir)
            .handle(req, depot, res, ctrl)
            .await;
        if !inject
            || res.status_code.is_some_and(|s| s != StatusCode::OK)
            || !res
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| s.starts_with("text/html"))
        {
            return;
        }
        match BodyExt::collect(res.take_body()).await {
            Ok(body) => {
                let mut bytes = body.to_bytes().to_vec();
                let end = bytes
                    .windows(7)
                    .rposition(|tag| tag.eq_ignore_ascii_case(b"</body>"))
                    .unwrap_or(bytes.len());
                bytes.splice(end..end, LIVERELOAD_TAG.bytes());
                for name in [
                    header::CONTENT_LENGTH,
                    header::ETAG,
                    header::LAST_MODIFIED,
                    header::ACCEPT_RANGES,
                ] {
                    res.headers_mut().remove(name);
                }
                res.add_header(header::CACHE_CONTROL, "no-store", true)
                    .expect("static header value");
                res.body(bytes);
            }
            Err(error) => {
                tracing::error!("Cannot read development page: {error}");
                res.render(StatusError::internal_server_error());
            }
        }
    }
}

fn rebuild(project_root: &Path) -> Result<(Output, Vec<(PathBuf, RecursiveMode)>)> {
    let site = crate::load_cli_site(project_root)?.build()?;
    let config = site.config();
    let dir = novel_core::project::output_dir(config, project_root)?;
    let docs = novel_core::project::docs_root(config, project_root)?;
    let mut inputs = collect_watch_paths(project_root, config, &docs);
    for path in site.embedded_files() {
        if !path.starts_with(&docs) {
            push_watch_path(&mut inputs, path.to_owned(), RecursiveMode::NonRecursive);
        }
    }
    site.write_to_default_output()?;
    Ok((
        Output {
            dir,
            base: config.base.clone(),
        },
        inputs,
    ))
}

type WatchInputs = Vec<(PathBuf, RecursiveMode)>;

fn watch_inputs(inputs: &WatchInputs, events: mpsc::Sender<PathBuf>) -> Result<RecommendedWatcher> {
    let wanted = inputs.clone();
    let mut watcher = notify::recommended_watcher(move |event: Result<Event, notify::Error>| {
        if let Ok(event) = event
            && matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any
            )
        {
            for path in event.paths {
                if wanted.iter().any(|(input, mode)| {
                    path == *input
                        || input.starts_with(&path)
                        || (*mode == RecursiveMode::Recursive && path.starts_with(input))
                }) {
                    // One pending event already schedules a full rebuild.
                    let _ = events.try_send(path);
                }
            }
        }
    })?;
    let mut registrations = Vec::new();
    for (input, mode) in inputs {
        // Parent watches survive atomic file replacement and notice missing
        // input directories as they are created.
        if let Some(parent) = input.ancestors().skip(1).find(|p| p.is_dir()) {
            push_watch_path(
                &mut registrations,
                parent.to_owned(),
                RecursiveMode::NonRecursive,
            );
        }
        if input.is_dir() && *mode == RecursiveMode::Recursive {
            push_watch_path(&mut registrations, input.clone(), *mode);
        }
    }
    for (path, mode) in registrations {
        watcher.watch(&path, mode)?;
    }
    Ok(watcher)
}

pub async fn run_dev_server(project_root: &Path, host: &str, port: u16) -> Result<()> {
    warn_if_public_bind(host);
    let project_root = project_root.to_owned();
    let (output, inputs) = rebuild(&project_root)?;
    let (output_tx, output_rx) = watch::channel(output);
    let (reload_tx, _) = broadcast::channel(16);
    let (events, mut rx) = mpsc::channel(1);
    let mut watcher = watch_inputs(&inputs, events.clone())?;
    let notify = reload_tx.clone();
    tokio::spawn(async move {
        while let Some(mut changed) = rx.recv().await {
            // Coalesce a burst, but still rebuild during uninterrupted writes.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
            while tokio::time::Instant::now() < deadline {
                let quiet = tokio::time::Instant::now() + Duration::from_millis(DEBOUNCE_MS);
                let Ok(Some(next)) = tokio::time::timeout_at(quiet.min(deadline), rx.recv()).await
                else {
                    break;
                };
                changed = next;
            }
            info!("Rebuilding after {}", changed.display());
            let started = Instant::now();
            let root = project_root.clone();
            match tokio::task::spawn_blocking(move || rebuild(&root)).await {
                Ok(Ok((output, inputs))) => {
                    match watch_inputs(&inputs, events.clone()) {
                        Ok(next) => {
                            drop(std::mem::replace(&mut watcher, next));
                        }
                        Err(e) => warn!("Cannot update input watches: {e}"),
                    }
                    output_tx.send_replace(output);
                    let _ = notify.send(());
                    info!("Rebuild complete in {} ms", started.elapsed().as_millis());
                }
                Ok(Err(e)) => tracing::error!("Rebuild failed: {e}"),
                Err(e) => tracing::error!("Rebuild task failed: {e}"),
            }
        }
    });
    let router = Router::new()
        .push(Router::with_path("__livereload").get(ReloadEvents(reload_tx)))
        .push(Router::with_path("__livereload.js").get(livereload_js))
        .push(Router::with_path("{**path}").get(LocalFiles {
            output: output_rx,
            live_reload: true,
        }));
    info!("Dev server running at {}", server_url(host, port));
    Server::new(TcpListener::new(bind_address(host, port)).bind().await)
        .serve(router)
        .await;
    Ok(())
}

fn collect_watch_paths(
    project_root: &Path,
    config: &SiteConfig,
    docs_root: &Path,
) -> Vec<(PathBuf, RecursiveMode)> {
    let mut out = Vec::new();
    push_watch_path(&mut out, docs_root.to_path_buf(), RecursiveMode::Recursive);

    push_watch_path(
        &mut out,
        project_root.join("novel.toml"),
        RecursiveMode::NonRecursive,
    );

    push_watch_path(
        &mut out,
        project_root.join("templates"),
        RecursiveMode::Recursive,
    );

    if let Some(path) = project_relative_path(project_root, config.theme.pack.as_deref()) {
        push_watch_path(&mut out, path, RecursiveMode::Recursive);
    }

    if let Some(path) = project_relative_path(project_root, config.theme.custom_css.as_deref()) {
        push_watch_path(&mut out, path, RecursiveMode::NonRecursive);
    }

    for entry in &config.sass.entries {
        if let Some(input) = entry.first()
            && let Some(path) = project_relative_path(project_root, Some(input.as_str()))
        {
            push_watch_path(&mut out, path, RecursiveMode::NonRecursive);
        }
    }

    for load_path in &config.sass.load_paths {
        if let Some(path) = project_relative_path(project_root, Some(load_path.as_str())) {
            push_watch_path(&mut out, path, RecursiveMode::Recursive);
        }
    }

    out
}

fn push_watch_path(out: &mut Vec<(PathBuf, RecursiveMode)>, path: PathBuf, mode: RecursiveMode) {
    if let Some((_, existing_mode)) = out.iter_mut().find(|(existing, _)| existing == &path) {
        if mode == RecursiveMode::Recursive {
            *existing_mode = mode;
        }
        return;
    }
    out.push((path, mode));
}

fn project_relative_path(project_root: &Path, configured: Option<&str>) -> Option<PathBuf> {
    let configured = configured?.trim();
    if configured.is_empty() {
        return None;
    }

    let relative = Path::new(configured);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        warn!("Ignoring watch path outside project root: {}", configured);
        return None;
    }

    Some(project_root.join(relative))
}

/// Serve a static directory (for preview)
pub async fn serve_static(dir: &Path, base: &str, host: &str, port: u16) -> Result<()> {
    warn_if_public_bind(host);
    let (_, output) = watch::channel(Output {
        dir: dir.to_owned(),
        base: base.to_owned(),
    });
    let router = Router::with_path("{**path}").get(LocalFiles {
        output,
        live_reload: false,
    });
    info!("Preview server running at {}", server_url(host, port));
    Server::new(TcpListener::new(bind_address(host, port)).bind().await)
        .serve(router)
        .await;
    Ok(())
}

fn host_is_loopback(host: &str) -> bool {
    let host = host.trim();
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let unbracketed = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    unbracketed
        .parse::<IpAddr>()
        .map(|address| address.is_loopback())
        .unwrap_or(false)
}

fn warn_if_public_bind(host: &str) {
    if !host_is_loopback(host) {
        warn!(
            "Security warning: binding to non-loopback host '{}' exposes the generated site to other machines; verify the output contains no secrets",
            host
        );
    }
}

fn bind_address(host: &str, port: u16) -> String {
    let host = host.trim();
    if host.starts_with('[') && host.ends_with(']') {
        format!("{host}:{port}")
    } else if host.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn server_url(host: &str, port: u16) -> String {
    format!("http://{}", bind_address(host, port))
}

#[cfg(test)]
mod tests {
    use novel_core::config::{SassConfig, ThemeConfig};

    use super::*;

    #[test]
    fn watch_paths_include_templates_theme_css_and_sass_inputs() {
        let project_root = Path::new("project");
        let config = SiteConfig {
            theme: ThemeConfig {
                pack: Some("themes/midnight".to_string()),
                custom_css: Some("assets/site.css".to_string()),
                ..ThemeConfig::default()
            },
            sass: SassConfig {
                entries: vec![vec![
                    "assets/scss/main.scss".to_string(),
                    "assets/css/main.css".to_string(),
                ]],
                load_paths: vec!["assets/scss".to_string()],
            },
            ..SiteConfig::default()
        };

        let paths: Vec<PathBuf> =
            collect_watch_paths(project_root, &config, Path::new("project/docs"))
                .into_iter()
                .map(|(path, _)| path)
                .collect();

        assert!(paths.contains(&PathBuf::from("project/docs")));
        assert!(paths.contains(&PathBuf::from("project/templates")));
        assert!(paths.contains(&PathBuf::from("project/themes/midnight")));
        assert!(paths.contains(&PathBuf::from("project/assets/site.css")));
        assert!(paths.contains(&PathBuf::from("project/assets/scss/main.scss")));
        assert!(paths.contains(&PathBuf::from("project/assets/scss")));
    }

    #[tokio::test]
    async fn external_file_embeds_trigger_refresh_and_survive_temporary_removal() {
        use std::fs;

        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("docs/guide")).unwrap();
        fs::create_dir(root.join("src")).unwrap();
        let source = root.join("src/excerpt.txt");
        fs::write(&source, "before").unwrap();
        let page = root.join("docs/guide/index.md");
        fs::write(
            &page,
            concat!(
                "# Guide\n\n",
                "~~~text file=\"<root>/src/excerpt.txt#L1\"\n~~~\n\n",
                "~~~text file=\"../../src/excerpt.txt\"\n~~~\n",
            ),
        )
        .unwrap();
        let (_, paths) = rebuild(&root).unwrap();
        assert_eq!(paths.iter().filter(|(path, _)| *path == source).count(), 1);
        let (tx, mut rx) = mpsc::channel(1);
        let _watcher = watch_inputs(&paths, tx).unwrap();
        let html = || fs::read_to_string(root.join("dist/guide/index.html")).unwrap();
        assert!(html().contains("before"));

        fs::write(&source, "edited").unwrap();
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .unwrap()
            .unwrap();
        // Windows may report the watched parent first. Either notification
        // schedules the same rebuild, and the single-slot channel coalesces them.
        assert!(
            event == source || Some(event.as_path()) == source.parent(),
            "{event:?}"
        );
        rebuild(&root).unwrap();
        assert!(html().contains("edited"));

        fs::remove_file(&source).unwrap();
        assert!(rebuild(&root).is_err());
        assert!(html().contains("edited"));
        while rx.try_recv().is_ok() {}
        fs::write(&source, "restored").unwrap();
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .unwrap()
            .unwrap();
        // Windows may report the watched parent first. Either notification
        // schedules the same rebuild, and the single-slot channel coalesces them.
        assert!(
            event == source || Some(event.as_path()) == source.parent(),
            "{event:?}"
        );
        rebuild(&root).unwrap();
        assert!(html().contains("restored"));

        fs::write(&page, "# No embed").unwrap();
        let (_, paths) = rebuild(&root).unwrap();
        assert!(!paths.iter().any(|(path, _)| *path == source));
    }

    #[test]
    fn loopback_detection_is_conservative() {
        for host in ["127.0.0.1", "::1", "[::1]", "localhost", "LOCALHOST"] {
            assert!(host_is_loopback(host), "{host}");
        }
        for host in ["0.0.0.0", "::", "192.168.1.10", "docs.example.com"] {
            assert!(!host_is_loopback(host), "{host}");
        }
    }

    #[test]
    fn ipv6_bind_addresses_and_urls_are_bracketed() {
        assert_eq!(bind_address("::1", 3000), "[::1]:3000");
        assert_eq!(bind_address("[::1]", 3000), "[::1]:3000");
        assert_eq!(server_url("::1", 3000), "http://[::1]:3000");
        assert_eq!(bind_address("127.0.0.1", 3000), "127.0.0.1:3000");
    }
}
