//! Bounded progress messages. Closing the dialog detaches the request immediately.
use super::*;
use panels::{Layer, Operation::Commit, op};
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::AtomicBool;
use widgets::*;

#[derive(Default, Debug, PartialEq)]
pub struct Progress {
    pub status: String,
    pub percent: Option<u64>,
}
pub fn stream(input: impl Read, stop: &AtomicBool, mut update: impl FnMut(Progress)) -> Result<()> {
    let mut input = BufReader::new(input);
    let mut line = Vec::new();
    loop {
        if stop.load(Ordering::Acquire) {
            return Err("Stopped.".into());
        }
        line.clear();
        let n = input
            .by_ref()
            .take(65537)
            .read_until(b'\n', &mut line)
            .map_err(|_| "Could not read the download progress.")?;
        if n == 0 {
            break;
        }
        if stop.load(Ordering::Acquire) {
            return Err("Stopped.".into());
        }
        if n > 65536 {
            return Err("Model server sent an oversized message.".into());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let v: serde_json::Value =
            serde_json::from_slice(&line).map_err(|_| "Invalid download progress.")?;
        if v.get("error").is_some() {
            return Err("Model download failed. Check the name and server.".into());
        }
        let status = v["status"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            .ok_or("Invalid download status.")?;
        if status == "success" {
            return Ok(());
        }
        let percent = v["total"].as_u64().filter(|n| *n > 0).map(|total| {
            let completed = v["completed"].as_u64().unwrap_or_default().min(total);
            ((completed as u128 * 100 + total as u128 / 2) / total as u128) as u64
        });
        update(Progress {
            status: status.into(),
            percent,
        });
    }
    Err("The download stopped before it finished.".into())
}
pub struct Download {
    pub progress: Progress,
    pub stop: engine::Stop,
}
impl Drop for Download {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}
enum Update {
    Progress(Progress),
    Finished(Result<Vec<String>>),
}
fn preferred<'a>(name: &str, models: &'a [String]) -> Option<&'a String> {
    models.iter().find(|m| m.as_str() == name).or_else(|| {
        models
            .iter()
            .find(|m| m.strip_suffix(":latest") == Some(name))
    })
}
impl Desktop {
    pub(super) fn pull_server(&self) -> Result<String> {
        if self.server_check || !self.jobs.is_empty() {
            return Err("Wait for the current request to finish.".into());
        }
        let server = self.data.selected_server()?;
        if engine::endpoint(&server, false)?.1 {
            return Err("Load the model in your local server, then refresh models.".into());
        }
        Ok(server)
    }
    pub fn download(&mut self, name: String, cx: &mut Context<Self>) -> Result<()> {
        if self.panel.download.is_some() {
            return Ok(());
        }
        let server = self.pull_server()?;
        if !name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            || name.len() > 200
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
        {
            return Err("Enter a valid model name.".into());
        }
        let stop = engine::Stop::default();
        let cancel = stop.clone();
        let selected = server.clone();
        let original = self.data.model.clone();
        let (tx, rx) = async_channel::bounded(4);
        self.panel.download = Some(Download {
            stop: stop.clone(),
            progress: Progress {
                status: "Connecting…".into(),
                percent: None,
            },
        });
        self.editor = Editor::default();
        let requested = name.clone();
        std::thread::spawn(move || {
            let result = engine::pull(&server, &requested, &cancel, |info| {
                let _ = tx.try_send(Update::Progress(info));
            });
            let _ = tx.send_blocking(Update::Finished(result));
        });
        cx.spawn(async move |this, cx| {
            loop {
                let event = rx
                    .recv()
                    .await
                    .unwrap_or_else(|_| Update::Finished(Err("Download stopped.".into())));
                let done = matches!(event, Update::Finished(_));
                let Ok(active) = this.update(cx, |app, cx| {
                    let Some(current) = app
                        .panel
                        .download
                        .as_mut()
                        .filter(|d| std::sync::Arc::ptr_eq(&d.stop, &stop))
                    else {
                        return false;
                    };
                    if app.panel.overlay != Some(Layer::Model)
                        || app.data.selected_server().ok().as_ref() != Some(&selected)
                    {
                        app.panel.download = None;
                        return false;
                    }
                    match event {
                        Update::Progress(info) => current.progress = info,
                        Update::Finished(result) => {
                            app.panel.download = None;
                            match result {
                                Ok(models) => {
                                    app.health.connected(&selected);
                                    if original == app.data.model
                                        && app.jobs.is_empty()
                                        && let Some(model) = preferred(&name, &models)
                                    {
                                        app.cancel_model_test();
                                        app.data.model = model.clone();
                                    }
                                    app.data.models = models;
                                    app.panel.overlay = None;
                                    app.persist();
                                }
                                Err(reason) => app.error = reason,
                            }
                        }
                    }
                    cx.notify();
                    true
                }) else {
                    break;
                };
                if !active || done {
                    break;
                }
            }
        })
        .detach();
        Ok(())
    }
    pub fn download_dialog(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let small = width <= 600.;
        let mut body = col()
            .child(self.popup_title("Add model", small, Some("model setup"), cx))
            .child(
                bold("Model name")
                    .text_size(px(13.))
                    .line_height(px(16.))
                    .mb(px(8.)),
            );
        let mut actions = row()
            .justify_end()
            .mt(px(24.))
            .gap(px(if small { 6. } else { 8. }));
        if let Some(current) = &self.panel.download {
            let p = &current.progress;
            body = body
                .child(
                    row()
                        .h(px(44.))
                        .px(px(13.))
                        .bg(self.control())
                        .text_size(px(if self.panel.mobile { 16. } else { 14. }))
                        .text_color(self.ink())
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.control_line())
                        .child(self.get("ext_name").to_owned()),
                )
                .child(
                    self.label(p.status.clone())
                        .line_height(px(16.))
                        .mt(px(18.)),
                );
            let bar = div().absolute().h_full().bg(self.accent());
            let mut track = div()
                .relative()
                .mt(px(13.))
                .mb(px(1.))
                .h(px(4.))
                .rounded_full()
                .bg(self.line())
                .overflow_hidden()
                .id("model-progress")
                .when(!self.panel.behind_dialog, |d| {
                    d.role(Role::ProgressIndicator).aria_label(p.status.clone())
                });
            if let Some(n) = p.percent {
                track = track
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(100.)
                    .aria_numeric_value(n as f64)
                    .aria_value(format!("{n}%"))
                    .child(bar.left_0().w(relative(n as f32 / 100.)));
            } else {
                track = track.child(
                    bar.w(relative(0.25)).with_animation(
                        "download-wait",
                        Animation::new(std::time::Duration::from_millis(1500))
                            .repeat()
                            .with_max_fps(24.),
                        |el, t| el.left(relative(0.375 * (1. - (t * std::f32::consts::TAU).cos()))),
                    ),
                );
            }
            body = body.child(track);
        } else {
            body = body.child(self.input("ext_name", "Model name", "qwen3.5:4b", 44., cx));
        }
        let padding = px(if small { 12. } else { 16. });
        actions = actions.child(
            self.button("Cancel", Close, cx)
                .h(px(44.))
                .px(padding)
                .text_size(px(13.)),
        );
        if self.panel.download.is_none() {
            actions = actions.child(
                self.primary("Download", op(Commit), cx)
                    .h(px(44.))
                    .px(padding)
                    .text_size(px(13.)),
            );
        } else {
            actions = actions.child(
                row()
                    .id("inactive-download")
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Button)
                            .aria_label("Download")
                            .aria_description("Download in progress")
                    })
                    .h(px(44.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .px(padding + px(1.))
                    .text_size(px(13.))
                    .text_color(self.bg())
                    .bg(rgb(if self.dark { 0x808080 } else { 0x999999 }))
                    .rounded(px(8.))
                    .child("Download"),
            );
        }
        self.popup("Add model", width, height, body.child(actions))
    }
}

#[::core::prelude::v1::test]
fn requires_success_and_preserves_literal_model_selection() {
    let data = br#"{"status":"reading"}
{"status":"downloading","completed":80,"total":120}
{"status":"success"}
"#;
    let mut updates = vec![];
    let stop = AtomicBool::new(false);
    stream(&data[..], &stop, |p| updates.push(p)).unwrap();
    assert_eq!(updates[0].percent, None);
    assert_eq!(updates[1].percent, Some(67));
    for raw in [
        "",
        r#"{"status":"downloading"}"#,
        r#"{"error":"unavailable"}"#,
        "invalid",
    ] {
        assert!(stream(raw.as_bytes(), &stop, |_| {}).is_err());
    }
    assert!(stream(&data[..], &stop, |_| stop.store(true, Ordering::Release)).is_err());
    let models = vec![String::from("tiny:other"), String::from("tiny:latest")];
    assert_eq!(preferred("tiny", &models), Some(&models[1]));
    assert!(preferred("tiny:new", &models).is_none());
}
#[::core::prelude::v1::test]
fn dropping_the_dialog_requests_worker_cancellation() {
    let d = Download {
        progress: Progress::default(),
        stop: engine::Stop::default(),
    };
    let signal = d.stop.clone();
    assert!(!signal.load(Ordering::Acquire));
    drop(d);
    assert!(signal.load(Ordering::Acquire));
}

#[::core::prelude::v1::test]
fn local_model_list_refreshes_only_after_stream_success() {
    use std::{io::Write, net::TcpListener};
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let fixture = std::thread::spawn(move || {
        for (path, reply) in [
            (
                "POST /api/pull",
                "{\"status\":\"pulling\",\"completed\":10,\"total\":20}\n{\"status\":\"success\"}\n",
            ),
            (
                "GET /api/tags",
                "{\"models\":[{\"name\":\"local:latest\"}]}",
            ),
        ] {
            let (mut conn, _) = listener.accept().unwrap();
            let mut input = BufReader::new(&mut conn);
            let mut line = String::new();
            input.read_line(&mut line).unwrap();
            assert!(line.starts_with(path));
            let mut length = 0;
            loop {
                line.clear();
                assert!(input.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse::<usize>().unwrap();
                }
            }
            if path.starts_with("POST") {
                let mut bytes = vec![0; length];
                input.read_exact(&mut bytes).unwrap();
                let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(data, json!({"model":"local","stream":true}));
            }
            write!(
                conn,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    let mut progress = vec![];
    let models = engine::pull(&server, "local", &engine::Stop::default(), |p| {
        progress.push(p.percent)
    })
    .unwrap();
    fixture.join().unwrap();
    assert_eq!(progress, [Some(50)]);
    assert_eq!(models, ["local:latest"]);
}
